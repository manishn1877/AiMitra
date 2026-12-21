//! Backend enforcement for risky agent actions (web access, file writes).
//!
//! The UI asks the user, but the decision is only honoured if the command that performs the
//! action also receives a ticket the backend issued for exactly that action (see
//! `aimitra_core::tickets`). Every decision and result is written to the tool activity log.

use std::sync::Arc;
use std::time::{Duration, Instant};

use aimitra_core::mcp::{ApprovalDecision, ApprovalRequest, LogDecision, Risk};
use aimitra_core::netguard;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, State};

use crate::hub::{ask_user, s, Hub};
use crate::workspace::{self, DiffLine};

const APPROVAL_TTL_MS: i64 = 120_000;
const WRITE_TTL_MS: i64 = 15 * 60_000;
const MAX_WRITE_BYTES: usize = 1_000_000;
const SERVER: &str = "built-in";

/// A file change the user has been shown but not yet approved. Held by the backend so the
/// content that is written is exactly the content that was previewed.
pub struct WriteProposal {
    dir: String,
    rel: String,
    content: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalResult {
    pub decision: ApprovalDecision,
    /// Present only when the user allowed it. Pass it to the command that does the work.
    pub ticket: Option<String>,
}

fn log(
    hub: &Hub,
    tool: &str,
    args: &Value,
    d: LogDecision,
    ok: bool,
    started: Instant,
    result: &str,
) {
    hub.mcp.log().record(
        SERVER,
        tool,
        args,
        d,
        ok,
        started.elapsed().as_millis() as u64,
        result,
    );
}

/// Approval card for built-in agent tools. On "allow" it returns a single-use ticket bound to
/// this tool, these arguments and this run.
#[tauri::command]
pub async fn agent_request_approval(
    app: AppHandle,
    hub: State<'_, Arc<Hub>>,
    tool: String,
    description: String,
    args: Value,
    high_risk: bool,
    run_id: Option<String>,
) -> Result<ApprovalResult, String> {
    let started = Instant::now();
    let req = ApprovalRequest {
        server: SERVER.into(),
        qualified_name: tool.clone(),
        tool: tool.clone(),
        description,
        args: aimitra_core::mcp::scrub_secrets(&args),
        risk: if high_risk { Risk::High } else { Risk::Low },
    };
    let decision = ask_user(&app, hub.inner(), req).await;
    let allowed = matches!(
        decision,
        ApprovalDecision::AllowOnce | ApprovalDecision::AllowAlways
    );
    let (logged, ticket) = match decision {
        ApprovalDecision::AllowOnce => (LogDecision::AllowOnce, true),
        ApprovalDecision::AllowAlways => (LogDecision::AllowAlways, true),
        ApprovalDecision::Deny => (LogDecision::Denied, false),
        ApprovalDecision::Timeout => (LogDecision::Timeout, false),
    };
    log(
        &hub,
        &tool,
        &args,
        logged,
        allowed,
        started,
        if allowed { "approved" } else { "not approved" },
    );
    let ticket = ticket.then(|| {
        hub.tickets
            .issue(&tool, &args, run_id.as_deref(), APPROVAL_TTL_MS, ())
    });
    Ok(ApprovalResult { decision, ticket })
}

/// Reads one public web page. Requires a ticket issued for exactly this URL and run.
#[tauri::command]
pub async fn agent_web_fetch(
    hub: State<'_, Arc<Hub>>,
    url: String,
    ticket: String,
    run_id: Option<String>,
) -> Result<Value, String> {
    let started = Instant::now();
    let args = json!({ "url": url });
    if let Err(e) = hub
        .tickets
        .redeem(&ticket, "web_fetch", &args, run_id.as_deref())
    {
        log(
            &hub,
            "web_fetch",
            &args,
            LogDecision::Denied,
            false,
            started,
            &e.to_string(),
        );
        return Err(s(e));
    }
    let res = netguard::safe_fetch(
        &url,
        netguard::FetchPolicy::default(),
        300_000,
        Duration::from_secs(20),
    )
    .await;
    match res {
        Ok(page) => {
            log(
                &hub,
                "web_fetch",
                &args,
                LogDecision::AllowOnce,
                true,
                started,
                &format!("{} {} bytes", page.status, page.text.len()),
            );
            Ok(json!({
                "url": page.url, "status": page.status, "truncated": page.truncated,
                "text": page.text.chars().take(24_000).collect::<String>()
            }))
        }
        Err(e) => {
            log(
                &hub,
                "web_fetch",
                &args,
                LogDecision::AllowOnce,
                false,
                started,
                &e.to_string(),
            );
            Err(s(e))
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WritePreview {
    pub proposal: String,
    pub path: String,
    pub bytes: usize,
    pub diff: Vec<DiffLine>,
}

/// Step 1 of a file change: validates the path, computes the diff and keeps the content. Writes nothing.
#[tauri::command]
pub async fn agent_propose_write(
    hub: State<'_, Arc<Hub>>,
    dir: String,
    rel: String,
    content: String,
    run_id: Option<String>,
) -> Result<WritePreview, String> {
    if content.len() > MAX_WRITE_BYTES {
        return Err(format!(
            "The change is {} KB; the limit for one agent edit is {} KB.",
            content.len() / 1000,
            MAX_WRITE_BYTES / 1000
        ));
    }
    let root = crate::checked_project_dir(&dir)?;
    let (rel2, content2) = (rel.clone(), content.clone());
    let diff = tokio::task::spawn_blocking(move || {
        let old = workspace::read_text(&root, &rel2).unwrap_or_default();
        workspace::diff_lines(&old, &content2, 3)
    })
    .await
    .map_err(s)?;
    let bytes = content.len();
    let proposal = hub.write_tickets.issue(
        "write_file",
        &json!({ "kind": "write" }),
        run_id.as_deref(),
        WRITE_TTL_MS,
        WriteProposal {
            dir,
            rel: rel.clone(),
            content,
        },
    );
    Ok(WritePreview {
        proposal,
        path: rel,
        bytes,
        diff,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteDone {
    pub path: String,
    pub bytes: usize,
    /// The file was read back after saving and matches what was approved.
    pub verified: bool,
}

/// Step 2: the user approved the previewed change. Writes the stored content (never anything the
/// caller sends), after a snapshot, then reads the file back to verify it.
#[tauri::command]
pub async fn agent_apply_write(
    hub: State<'_, Arc<Hub>>,
    proposal: String,
    run_id: Option<String>,
) -> Result<WriteDone, String> {
    let started = Instant::now();
    let p = match hub.write_tickets.redeem(
        &proposal,
        "write_file",
        &json!({ "kind": "write" }),
        run_id.as_deref(),
    ) {
        Ok(p) => p,
        Err(e) => {
            log(
                &hub,
                "write_file",
                &json!({}),
                LogDecision::Denied,
                false,
                started,
                &e.to_string(),
            );
            return Err(s(e));
        }
    };
    let root = crate::checked_project_dir(&p.dir)?;
    let (rel, content) = (p.rel.clone(), p.content.clone());
    let out = tokio::task::spawn_blocking(move || {
        let _ = workspace::snapshot_auto(&root, "before agent edit", 120_000);
        workspace::write_text(&root, &rel, &content)?;
        let back = workspace::read_text(&root, &rel)?;
        Ok::<bool, String>(back == content)
    })
    .await
    .map_err(s)?;
    let args = json!({ "path": p.rel, "bytes": p.content.len() });
    match out {
        Ok(verified) => {
            log(
                &hub,
                "write_file",
                &args,
                LogDecision::AllowOnce,
                true,
                started,
                if verified {
                    "written and verified"
                } else {
                    "written, read-back differs"
                },
            );
            Ok(WriteDone {
                path: p.rel,
                bytes: p.content.len(),
                verified,
            })
        }
        Err(e) => {
            log(
                &hub,
                "write_file",
                &args,
                LogDecision::AllowOnce,
                false,
                started,
                &e,
            );
            Err(e)
        }
    }
}

/// The user rejected (or the run ended): forget the proposal and record it.
#[tauri::command]
pub fn agent_reject_write(
    hub: State<'_, Arc<Hub>>,
    proposal: String,
    path: Option<String>,
) -> bool {
    let gone = hub.write_tickets.revoke(&proposal);
    if gone {
        log(
            &hub,
            "write_file",
            &json!({ "path": path }),
            LogDecision::Denied,
            false,
            Instant::now(),
            "rejected",
        );
    }
    gone
}

/// Ends a run: every approval and proposal that was issued for it stops working.
#[tauri::command]
pub fn agent_end_run(hub: State<'_, Arc<Hub>>, run_id: String) -> usize {
    hub.tickets.revoke_run(Some(&run_id)) + hub.write_tickets.revoke_run(Some(&run_id))
}
