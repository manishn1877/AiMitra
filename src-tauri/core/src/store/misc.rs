//! Personas, provider records and generic settings.

use std::collections::BTreeMap;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{new_id, now_ms, Store};
use crate::providers::{ProviderConfig, ProviderKind};
use crate::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Persona {
    pub id: String,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    /// Generation params (temperature, topP, maxTokens, ...) as JSON.
    pub params: Value,
    /// Preferred model ("providerId::modelId"), optional.
    pub model_ref: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PersonaInput {
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub params: Value,
    pub model_ref: Option<String>,
}
impl Default for PersonaInput {
    fn default() -> Self {
        Self {
            id: None,
            name: String::new(),
            description: String::new(),
            system_prompt: String::new(),
            params: Value::Object(Default::default()),
            model_ref: None,
        }
    }
}

fn kind_str(k: ProviderKind) -> &'static str {
    match k {
        ProviderKind::OpenAiCompat => "openai_compat",
        ProviderKind::Ollama => "ollama",
        ProviderKind::Anthropic => "anthropic",
        ProviderKind::Gemini => "gemini",
    }
}
fn kind_parse(s: &str) -> Result<ProviderKind> {
    serde_json::from_value(Value::String(s.to_string()))
        .map_err(|_| Error::Invalid(format!("unknown provider kind '{s}'")))
}

impl Store {
    // ------------------------------------------------------------ personas
    pub fn save_persona(&self, p: &PersonaInput) -> Result<Persona> {
        let name = p.name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(Error::Invalid(
                "persona name must be 1-80 characters".into(),
            ));
        }
        if p.system_prompt.chars().count() > 20_000 {
            return Err(Error::Invalid("system prompt is too long".into()));
        }
        let id = p.id.clone().unwrap_or_else(new_id);
        let now = now_ms();
        self.conn.lock().execute(
            "INSERT INTO personas(id,name,description,system_prompt,params,model_ref,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?7)
             ON CONFLICT(id) DO UPDATE SET name=?2, description=?3, system_prompt=?4, params=?5, model_ref=?6, updated_at=?7",
            params![id, name, p.description, p.system_prompt, p.params.to_string(), p.model_ref, now],
        )?;
        self.get_persona(&id)
    }

    pub fn get_persona(&self, id: &str) -> Result<Persona> {
        self.list_personas()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| Error::NotFound(format!("persona {id}")))
    }

    pub fn list_personas(&self) -> Result<Vec<Persona>> {
        let c = self.conn.lock();
        let mut s = c.prepare("SELECT id,name,description,system_prompt,params,model_ref,created_at,updated_at FROM personas ORDER BY name COLLATE NOCASE")?;
        let rows = s.query_map([], |r| {
            let params: String = r.get(4)?;
            Ok(Persona {
                id: r.get(0)?,
                name: r.get(1)?,
                description: r.get(2)?,
                system_prompt: r.get(3)?,
                params: serde_json::from_str(&params).unwrap_or(Value::Null),
                model_ref: r.get(5)?,
                created_at: r.get(6)?,
                updated_at: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_persona(&self, id: &str) -> Result<()> {
        let c = self.conn.lock();
        c.execute(
            "UPDATE conversations SET persona_id=NULL WHERE persona_id=?1",
            [id],
        )?;
        if c.execute("DELETE FROM personas WHERE id=?1", [id])? == 0 {
            return Err(Error::NotFound(format!("persona {id}")));
        }
        Ok(())
    }

    // ----------------------------------------------------------- providers
    /// Saves a provider connection. The API key is NOT stored here (see `secrets`).
    pub fn save_provider(&self, p: &ProviderConfig) -> Result<()> {
        if p.id.trim().is_empty() || p.name.trim().is_empty() {
            return Err(Error::Invalid("provider needs an id and a name".into()));
        }
        let url = url::Url::parse(p.base_url.trim())
            .map_err(|_| Error::Invalid("base URL is not a valid URL".into()))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(Error::Invalid(
                "base URL must start with http:// or https://".into(),
            ));
        }
        let c = self.conn.lock();
        let sort: i64 = c.query_row("SELECT COALESCE(max(sort),0)+1 FROM providers", [], |r| {
            r.get(0)
        })?;
        c.execute(
            "INSERT INTO providers(id,name,kind,base_url,enabled,extra_headers,sort) VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET name=?2, kind=?3, base_url=?4, enabled=?5, extra_headers=?6",
            params![p.id, p.name.trim(), kind_str(p.kind), p.base_url.trim().trim_end_matches('/'), p.enabled as i64, serde_json::to_string(&p.extra_headers)?, sort],
        )?;
        Ok(())
    }

    /// Providers without API keys (callers add keys from the secret store).
    pub fn list_providers(&self) -> Result<Vec<ProviderConfig>> {
        let c = self.conn.lock();
        let mut s = c.prepare(
            "SELECT id,name,kind,base_url,enabled,extra_headers FROM providers ORDER BY sort",
        )?;
        let rows = s.query_map([], |r| {
            let (kind, headers): (String, String) = (r.get(2)?, r.get(5)?);
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                kind,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)? != 0,
                headers,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, kind, base_url, enabled, headers) = row?;
            let extra_headers: BTreeMap<String, String> =
                serde_json::from_str(&headers).unwrap_or_default();
            out.push(ProviderConfig {
                id,
                name,
                kind: kind_parse(&kind)?,
                base_url,
                api_key: None,
                enabled,
                extra_headers,
            });
        }
        Ok(out)
    }

    pub fn delete_provider(&self, id: &str) -> Result<()> {
        self.conn
            .lock()
            .execute("DELETE FROM providers WHERE id=?1", [id])?;
        Ok(())
    }

    // ------------------------------------------------------------ settings
    pub fn get_setting(&self, key: &str) -> Result<Option<Value>> {
        let s: Option<String> = self
            .conn
            .lock()
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn set_setting(&self, key: &str, value: &Value) -> Result<()> {
        if key.is_empty() || key.len() > 100 {
            return Err(Error::Invalid("bad setting key".into()));
        }
        self.conn.lock().execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
            params![key, value.to_string()],
        )?;
        Ok(())
    }

    pub fn tool_log_recent(&self, limit: usize) -> Result<Vec<Value>> {
        let c = self.conn.lock();
        let mut s = c.prepare("SELECT ts,server,tool,args_preview,decision,ok,duration_ms,result_preview FROM tool_log ORDER BY id DESC LIMIT ?1")?;
        let rows = s.query_map([limit.min(500) as i64], |r| {
            Ok(serde_json::json!({"ts": r.get::<_, i64>(0)?, "server": r.get::<_, String>(1)?, "tool": r.get::<_, String>(2)?, "argsPreview": r.get::<_, String>(3)?,
              "decision": r.get::<_, String>(4)?, "ok": r.get::<_, i64>(5)? != 0, "durationMs": r.get::<_, i64>(6)?, "resultPreview": r.get::<_, String>(7)?}))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
