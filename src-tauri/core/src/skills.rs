//! Reusable instruction packs ("skills"): `<root>/<name>/SKILL.md` with a small frontmatter.
//!
//! ```text
//! ---
//! name: code-review
//! description: Review a diff for bugs and style
//! enabled: true
//! user-invocable: true
//! model-invocable: true
//! ---
//! Instructions in Markdown…
//! ```
//!
//! A skill is text that is added to a prompt. Nothing in a skill folder is ever executed.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const MAX_DESCRIPTION: usize = 300;
/// Most skill text added to one prompt, however many are selected.
pub const PROMPT_BUDGET_CHARS: usize = 8_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub enabled: bool,
    /// The user may start it from the message box (`/name`).
    pub user_invocable: bool,
    /// An agent may load it by name.
    pub model_invocable: bool,
    pub body: String,
}

pub fn valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

fn parse_bool(v: &str, default: bool) -> bool {
    match v.trim().to_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => true,
        "false" | "no" | "off" | "0" => false,
        _ => default,
    }
}

fn unquote(v: &str) -> &str {
    let v = v.trim();
    if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        &v[1..v.len() - 1]
    } else {
        v
    }
}

/// Parses SKILL.md text. `folder` is the directory name; the frontmatter name must match it.
pub fn parse(folder: &str, text: &str) -> Result<Skill> {
    if !valid_name(folder) {
        return Err(Error::Invalid(format!(
            "'{folder}' is not a valid skill name (lowercase letters, digits and dashes)"
        )));
    }
    let text = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n");
    let rest = text
        .strip_prefix("---\n")
        .ok_or_else(|| Error::Invalid("SKILL.md must start with a --- frontmatter block".into()))?;
    let (front, body) = rest
        .split_once("\n---")
        .ok_or_else(|| Error::Invalid("the frontmatter is not closed with ---".into()))?;
    let body = body.strip_prefix('\n').unwrap_or(body).trim();
    let (mut name, mut description) = (None, String::new());
    let (mut enabled, mut user, mut model) = (true, true, true);
    for line in front.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        match k.trim() {
            "name" => name = Some(unquote(v).to_string()),
            "description" => description = unquote(v).chars().take(MAX_DESCRIPTION).collect(),
            "enabled" => enabled = parse_bool(v, true),
            "user-invocable" => user = parse_bool(v, true),
            "model-invocable" => model = parse_bool(v, true),
            _ => {}
        }
    }
    if name.as_deref().is_some_and(|n| n != folder) {
        return Err(Error::Invalid(format!(
            "the name in SKILL.md must match its folder '{folder}'"
        )));
    }
    if body.is_empty() {
        return Err(Error::Invalid("the skill has no instructions".into()));
    }
    if body.len() > MAX_BODY_BYTES {
        return Err(Error::Invalid(format!(
            "the instructions are longer than {} KB",
            MAX_BODY_BYTES / 1024
        )));
    }
    if description.trim().is_empty() {
        return Err(Error::Invalid(
            "a description is required (it tells the model when to use the skill)".into(),
        ));
    }
    Ok(Skill {
        name: folder.into(),
        description: description.trim().into(),
        enabled,
        user_invocable: user,
        model_invocable: model,
        body: body.into(),
    })
}

pub fn render(s: &Skill) -> String {
    let one_line = |t: &str| t.replace(['\n', '\r'], " ");
    format!(
        "---\nname: {}\ndescription: {}\nenabled: {}\nuser-invocable: {}\nmodel-invocable: {}\n---\n{}\n",
        s.name,
        one_line(&s.description),
        s.enabled,
        s.user_invocable,
        s.model_invocable,
        s.body.trim()
    )
}

pub struct SkillStore {
    root: PathBuf,
}

impl SkillStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        SkillStore { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Valid skills, sorted by name. Broken, oversized or symlinked entries are skipped
    /// (see [`SkillStore::problems`]).
    pub fn list(&self) -> Vec<Skill> {
        self.scan().0
    }

    /// Folders that look like skills but could not be loaded, with the reason.
    pub fn problems(&self) -> Vec<(String, String)> {
        self.scan().1
    }

    fn scan(&self) -> (Vec<Skill>, Vec<(String, String)>) {
        let (mut ok, mut bad) = (Vec::new(), Vec::new());
        let Ok(rd) = std::fs::read_dir(&self.root) else {
            return (ok, bad);
        };
        for e in rd.flatten() {
            let folder = e.file_name().to_string_lossy().to_string();
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                continue;
            }
            let file = e.path().join("SKILL.md");
            match std::fs::symlink_metadata(&file) {
                Ok(m)
                    if m.is_file()
                        && !m.file_type().is_symlink()
                        && m.len() <= (MAX_BODY_BYTES * 2) as u64 =>
                {
                    match std::fs::read_to_string(&file) {
                        Ok(t) => match parse(&folder, &t) {
                            Ok(s) => ok.push(s),
                            Err(err) => bad.push((folder, err.to_string())),
                        },
                        Err(err) => bad.push((folder, err.to_string())),
                    }
                }
                Ok(_) => bad.push((
                    folder,
                    "SKILL.md is not a regular file or is too large".into(),
                )),
                Err(_) => {}
            }
        }
        ok.sort_by(|a, b| a.name.cmp(&b.name));
        bad.sort();
        (ok, bad)
    }

    pub fn get(&self, name: &str) -> Result<Skill> {
        if !valid_name(name) {
            return Err(Error::Invalid("invalid skill name".into()));
        }
        self.list()
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| Error::NotFound(format!("skill {name}")))
    }

    /// Creates or replaces a skill. Only `SKILL.md` is written; other files in the folder are untouched.
    pub fn save(&self, skill: &Skill) -> Result<()> {
        // Validate by round-tripping through the parser.
        let text = render(skill);
        parse(&skill.name, &text)?;
        let dir = self.root.join(&skill.name);
        if let Ok(m) = std::fs::symlink_metadata(&dir) {
            if m.file_type().is_symlink() {
                return Err(Error::Invalid("the skill folder is a symbolic link".into()));
            }
        }
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join(".SKILL.md.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, dir.join("SKILL.md"))?;
        Ok(())
    }

    pub fn set_enabled(&self, name: &str, enabled: bool) -> Result<()> {
        let mut s = self.get(name)?;
        s.enabled = enabled;
        self.save(&s)
    }

    /// Removes `SKILL.md` and then the folder if nothing else is in it.
    pub fn delete(&self, name: &str) -> Result<()> {
        if !valid_name(name) {
            return Err(Error::Invalid("invalid skill name".into()));
        }
        let dir = self.root.join(name);
        match std::fs::remove_file(dir.join("SKILL.md")) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::NotFound(format!("skill {name}")))
            }
            Err(e) => return Err(e.into()),
        }
        let _ = std::fs::remove_dir(&dir);
        Ok(())
    }
}

/// The text added to a prompt for the skills the user picked: enabled ones only, in the given
/// order, cut to [`PROMPT_BUDGET_CHARS`].
pub fn prompt_block(skills: &[Skill]) -> String {
    let mut out = String::new();
    for s in skills.iter().filter(|s| s.enabled) {
        let head = format!("Skill \"{}\":\n", s.name);
        let room =
            PROMPT_BUDGET_CHARS.saturating_sub(out.chars().count() + head.chars().count() + 2);
        if room < 100 {
            break;
        }
        out.push_str(&head);
        out.push_str(&s.body.chars().take(room).collect::<String>());
        out.push_str("\n\n");
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> Skill {
        Skill {
            name: name.into(),
            description: "Reviews code".into(),
            enabled: true,
            user_invocable: true,
            model_invocable: false,
            body: "Check for bugs.\n\n- be brief".into(),
        }
    }

    #[test]
    fn names_are_restricted_to_safe_folder_names() {
        for ok in ["a", "code-review", "x1", "9lives"] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in [
            "",
            "-x",
            "A",
            "a b",
            "a/b",
            "..",
            "a.b",
            "a_b",
            &"a".repeat(65),
            "é",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn starter_skills_in_the_repository_load() {
        let st = SkillStore::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills"));
        assert!(st.problems().is_empty(), "{:?}", st.problems());
        assert!(st.list().len() >= 5);
    }

    #[test]
    fn round_trips_and_defaults() {
        let s = sample("review");
        assert_eq!(parse("review", &render(&s)).unwrap(), s);
        let minimal = parse("m", "---\ndescription: Hi\n---\nDo it").unwrap();
        assert!(minimal.enabled && minimal.user_invocable && minimal.model_invocable);
        let crlf = parse(
            "m",
            "\u{feff}---\r\nname: m\r\ndescription: \"Quoted: yes\"\r\n---\r\nBody\r\n",
        )
        .unwrap();
        assert_eq!(
            (crlf.description.as_str(), crlf.body.as_str()),
            ("Quoted: yes", "Body")
        );
    }

    #[test]
    fn bad_files_are_rejected_with_reasons() {
        for (text, why) in [
            ("no frontmatter", "frontmatter"),
            ("---\ndescription: x\nbody", "not closed"),
            ("---\ndescription: x\n---\n   ", "no instructions"),
            ("---\nname: other\ndescription: x\n---\nb", "must match"),
            ("---\nname: m\n---\nb", "description is required"),
        ] {
            let e = parse("m", text).unwrap_err().to_string();
            assert!(e.contains(why), "{text:?} -> {e}");
        }
        assert!(parse("../x", "---\ndescription: d\n---\nb").is_err());
        let huge = format!(
            "---\ndescription: d\n---\n{}",
            "a".repeat(MAX_BODY_BYTES + 1)
        );
        assert!(parse("m", &huge)
            .unwrap_err()
            .to_string()
            .contains("longer"));
    }

    #[test]
    fn store_saves_lists_toggles_and_deletes_without_touching_other_files() {
        let d = tempfile::tempdir().unwrap();
        let st = SkillStore::new(d.path());
        assert!(st.list().is_empty());
        st.save(&sample("b-skill")).unwrap();
        st.save(&sample("a-skill")).unwrap();
        std::fs::write(d.path().join("a-skill/helper.py"), "print('never run')").unwrap();
        assert_eq!(
            st.list()
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            ["a-skill", "b-skill"]
        );
        st.set_enabled("a-skill", false).unwrap();
        assert!(!st.get("a-skill").unwrap().enabled);
        st.delete("a-skill").unwrap();
        assert!(
            d.path().join("a-skill/helper.py").exists(),
            "foreign files are left alone"
        );
        assert!(st.get("a-skill").is_err());
        st.delete("b-skill").unwrap();
        assert!(!d.path().join("b-skill").exists());
        assert!(matches!(st.delete("b-skill"), Err(Error::NotFound(_))));
        assert!(st.delete("../etc").is_err());
    }

    #[test]
    fn broken_and_symlinked_entries_are_reported_or_skipped() {
        let d = tempfile::tempdir().unwrap();
        let st = SkillStore::new(d.path());
        st.save(&sample("good")).unwrap();
        std::fs::create_dir(d.path().join("broken")).unwrap();
        std::fs::write(d.path().join("broken/SKILL.md"), "garbage").unwrap();
        std::fs::create_dir(d.path().join("empty-folder")).unwrap();
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            std::fs::write(
                outside.path().join("SKILL.md"),
                "---\ndescription: x\n---\nstolen",
            )
            .unwrap();
            std::os::unix::fs::symlink(outside.path(), d.path().join("linked")).unwrap();
        }
        assert_eq!(st.list().len(), 1);
        let p = st.problems();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].0, "broken");
    }

    #[test]
    fn prompt_block_uses_only_enabled_skills_and_respects_the_budget() {
        let mut a = sample("a");
        let mut b = sample("b");
        b.enabled = false;
        assert_eq!(
            prompt_block(&[a.clone(), b]),
            "Skill \"a\":\nCheck for bugs.\n\n- be brief"
        );
        a.body = "x".repeat(PROMPT_BUDGET_CHARS * 2);
        let mut c = sample("c");
        c.body = "second".into();
        let out = prompt_block(&[a, c]);
        assert!(
            out.chars().count() <= PROMPT_BUDGET_CHARS + 5,
            "{}",
            out.chars().count()
        );
        assert!(!out.contains("second"));
    }
}
