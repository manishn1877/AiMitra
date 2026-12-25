//! Workspace file operations for the built-in explorer, editor, Git panel, snapshots and
//! dev-server detection. Standard library only, so it can be unit-tested on its own.
//!
//! Every function takes the project root plus a *relative* path. Paths are validated here so a
//! model or a UI bug can never reach outside the project, follow a symlink out of it, or touch
//! the `.git` / `.aimitra` bookkeeping folders. Nothing in this module deletes user files:
//! "delete" moves the file into `.aimitra/trash`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_EDIT_BYTES: u64 = 1_000_000;
const MAX_DIR_ENTRIES: usize = 2000;
const MAX_SNAPSHOT_FILES: usize = 5000;
const MAX_SNAPSHOT_BYTES: u64 = 50_000_000;
const MAX_DIFF_CELLS: usize = 4_000_000;
const KEEP_AUTO_SNAPSHOTS: usize = 20;
const BOOKKEEPING: &str = ".aimitra";

/// Folders that are never listed, snapshotted or edited.
const HIDDEN_DIRS: &[&str] = &[
    ".git",
    BOOKKEEPING,
    "node_modules",
    "target",
    "dist",
    "build",
    "__pycache__",
    ".venv",
    "venv",
    ".idea",
    ".vscode",
];

fn is_hidden_name(name: &str) -> bool {
    HIDDEN_DIRS.contains(&name)
}

// ---------------------------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------------------------

/// Splits a user-supplied relative path into safe components, or explains why it is refused.
fn clean_relative(raw: &str) -> Result<PathBuf, String> {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.len() > 240 {
        return Err("That path is too long.".to_string());
    }
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err("Only paths inside the project are allowed.".to_string());
    }
    let mut out = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".."
            || part.contains(['<', '>', '"', '|', '?', '*', '\0'])
            || part.ends_with('.')
        {
            return Err(format!("\"{part}\" is not allowed in a path."));
        }
        if is_hidden_name(part) {
            return Err(format!(
                "\"{part}\" is managed by AiMitra and cannot be opened here."
            ));
        }
        out.push(part);
    }
    Ok(out)
}

/// Resolves `rel` inside `root`. The result is guaranteed to stay under the canonical root even
/// when parts of it are symlinks. `rel` may be empty (the root itself).
fn resolve(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let canon_root = root
        .canonicalize()
        .map_err(|_| "The project folder no longer exists.".to_string())?;
    let relative = clean_relative(rel)?;
    let joined = canon_root.join(&relative);
    // Canonicalise the deepest existing ancestor so a symlinked folder cannot lead outside.
    let mut existing = joined.as_path();
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or_else(|| "That path is not valid.".to_string())?;
    }
    let canon_existing = existing
        .canonicalize()
        .map_err(|_| "That path is not valid.".to_string())?;
    if !canon_existing.starts_with(&canon_root) {
        return Err("That path points outside the project.".to_string());
    }
    Ok(joined)
}

fn to_rel_string(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Explorer
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(local_check), derive(serde::Serialize))]
#[cfg_attr(not(local_check), serde(rename_all = "camelCase"))]
pub struct Entry {
    pub name: String,
    /// Path relative to the project root, with `/` separators.
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Lists one folder level (directories first, then files, both alphabetical).
pub fn list_dir(root: &Path, rel: &str) -> Result<Vec<Entry>, String> {
    let dir = resolve(root, rel)?;
    if !dir.is_dir() {
        return Err("That is not a folder.".to_string());
    }
    let base = clean_relative(rel)?;
    let mut entries = Vec::new();
    let read = fs::read_dir(&dir).map_err(|e| format!("Could not read the folder: {e}"))?;
    for item in read.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if is_hidden_name(&name) || name == ".aimitra-run.bat" {
            continue;
        }
        // symlink_metadata: never describe (or later follow) a link as a normal file.
        let Ok(meta) = fs::symlink_metadata(item.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        entries.push(Entry {
            path: to_rel_string(&base.join(&name)),
            name,
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
        });
        if entries.len() >= MAX_DIR_ENTRIES {
            break;
        }
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

/// Reads a text file for the editor. Binary and oversized files are refused with a clear reason.
pub fn read_text(root: &Path, rel: &str) -> Result<String, String> {
    let path = resolve(root, rel)?;
    let meta = fs::symlink_metadata(&path).map_err(|_| "That file does not exist.".to_string())?;
    if !meta.is_file() {
        return Err("That is not a regular file.".to_string());
    }
    if meta.len() > MAX_EDIT_BYTES {
        return Err("That file is too large to edit here (limit 1 MB).".to_string());
    }
    let bytes = fs::read(&path).map_err(|e| format!("Could not read the file: {e}"))?;
    if bytes.contains(&0) {
        return Err("That looks like a binary file, so it cannot be edited as text.".to_string());
    }
    String::from_utf8(bytes).map_err(|_| "That file is not valid UTF-8 text.".to_string())
}

/// Writes through a temporary file and renames it, so a crash cannot leave half a file.
pub fn write_text(root: &Path, rel: &str, content: &str) -> Result<(), String> {
    if content.len() as u64 > MAX_EDIT_BYTES {
        return Err("That file is too large to save here (limit 1 MB).".to_string());
    }
    let path = resolve(root, rel)?;
    if clean_relative(rel)?.as_os_str().is_empty() {
        return Err("Choose a file, not the project folder.".to_string());
    }
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.is_file() {
            return Err("That is not a regular file.".to_string());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create the folder: {e}"))?;
    }
    let tmp = path.with_extension(format!("aimitra-tmp-{}", now_ms()));
    fs::write(&tmp, content).map_err(|e| format!("Could not save: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Could not save: {e}")
    })
}

pub fn create_file(root: &Path, rel: &str) -> Result<(), String> {
    let path = resolve(root, rel)?;
    if path.exists() {
        return Err("A file or folder with that name already exists.".to_string());
    }
    write_text(root, rel, "")
}

pub fn create_dir(root: &Path, rel: &str) -> Result<(), String> {
    let path = resolve(root, rel)?;
    if path.exists() {
        return Err("A file or folder with that name already exists.".to_string());
    }
    fs::create_dir_all(&path).map_err(|e| format!("Could not create the folder: {e}"))
}

pub fn rename(root: &Path, from: &str, to: &str) -> Result<(), String> {
    let src = resolve(root, from)?;
    let dst = resolve(root, to)?;
    if clean_relative(from)?.as_os_str().is_empty() {
        return Err("The project folder itself cannot be renamed.".to_string());
    }
    if !src.exists() {
        return Err("That file does not exist.".to_string());
    }
    if dst.exists() {
        return Err("The new name is already taken.".to_string());
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create the folder: {e}"))?;
    }
    fs::rename(&src, &dst).map_err(|e| format!("Could not rename: {e}"))
}

/// "Deletes" by moving into `.aimitra/trash/<timestamp>/`, so nothing is ever lost for good.
pub fn trash(root: &Path, rel: &str) -> Result<String, String> {
    let src = resolve(root, rel)?;
    let relative = clean_relative(rel)?;
    if relative.as_os_str().is_empty() {
        return Err("The project folder itself cannot be removed.".to_string());
    }
    if !src.exists() {
        return Err("That file does not exist.".to_string());
    }
    let canon_root = root.canonicalize().map_err(|e| e.to_string())?;
    let dest_dir = canon_root
        .join(BOOKKEEPING)
        .join("trash")
        .join(now_ms().to_string());
    let dest = dest_dir.join(&relative);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not prepare the trash: {e}"))?;
    }
    fs::rename(&src, &dest).map_err(|e| format!("Could not move to the trash: {e}"))?;
    Ok(to_rel_string(&relative))
}

// ---------------------------------------------------------------------------------------------
// Snapshots
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(local_check), derive(serde::Serialize))]
#[cfg_attr(not(local_check), serde(rename_all = "camelCase"))]
pub struct SnapshotInfo {
    pub id: String,
    pub label: String,
    pub created_ms: u64,
    pub files: usize,
}

fn snapshots_dir(root: &Path) -> Result<PathBuf, String> {
    let canon = root.canonicalize().map_err(|e| e.to_string())?;
    Ok(canon.join(BOOKKEEPING).join("snapshots"))
}

fn collect_files(
    base: &Path,
    dir: &Path,
    out: &mut Vec<PathBuf>,
    total: &mut u64,
) -> Result<(), String> {
    let read = fs::read_dir(dir).map_err(|e| format!("Could not read {}: {e}", dir.display()))?;
    for item in read.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if is_hidden_name(&name) || name == ".aimitra-run.bat" {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(item.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_files(base, &item.path(), out, total)?;
        } else if meta.is_file() && meta.len() <= MAX_EDIT_BYTES {
            *total += meta.len();
            if out.len() >= MAX_SNAPSHOT_FILES || *total > MAX_SNAPSHOT_BYTES {
                return Err(
                    "The project is too large to snapshot (5000 files / 50 MB).".to_string()
                );
            }
            if let Ok(rel) = item.path().strip_prefix(base) {
                out.push(rel.to_path_buf());
            }
        }
    }
    Ok(())
}

/// Copies the project's files into `.aimitra/snapshots/<id>/`. Labels starting with `auto:` are
/// pruned automatically (newest 20 are kept); manual snapshots are never pruned.
pub fn snapshot_create(root: &Path, label: &str) -> Result<SnapshotInfo, String> {
    let canon_root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    let mut total = 0;
    collect_files(&canon_root, &canon_root, &mut files, &mut total)?;
    let mut id = now_ms().to_string();
    let snaps = snapshots_dir(root)?;
    while snaps.join(&id).exists() {
        id.push('x');
    }
    let dir = snaps.join(&id);
    let files_dir = dir.join("files");
    fs::create_dir_all(&files_dir).map_err(|e| format!("Could not create the snapshot: {e}"))?;
    for rel in &files {
        let target = files_dir.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(canon_root.join(rel), &target)
            .map_err(|e| format!("Could not copy a file: {e}"))?;
    }
    let label: String = label
        .chars()
        .filter(|c| *c != '\n' && *c != '\r')
        .take(80)
        .collect();
    fs::write(
        dir.join("meta.txt"),
        format!("{label}\n{}\n{}\n", now_ms(), files.len()),
    )
    .map_err(|e| e.to_string())?;
    prune_auto_snapshots(root);
    Ok(SnapshotInfo {
        id,
        label,
        created_ms: now_ms() as u64,
        files: files.len(),
    })
}

fn read_meta(dir: &Path) -> Option<(String, u64, usize)> {
    let text = fs::read_to_string(dir.join("meta.txt")).ok()?;
    let mut lines = text.lines();
    let label = lines.next()?.to_string();
    let created = lines.next()?.parse().ok()?;
    let files = lines.next()?.parse().ok()?;
    Some((label, created, files))
}

pub fn snapshot_list(root: &Path) -> Result<Vec<SnapshotInfo>, String> {
    let snaps = snapshots_dir(root)?;
    let mut out = Vec::new();
    if let Ok(read) = fs::read_dir(&snaps) {
        for item in read.flatten() {
            if let Some((label, created_ms, files)) = read_meta(&item.path()) {
                out.push(SnapshotInfo {
                    id: item.file_name().to_string_lossy().into_owned(),
                    label,
                    created_ms,
                    files,
                });
            }
        }
    }
    out.sort_by(|a, b| {
        b.created_ms
            .cmp(&a.created_ms)
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(out)
}

fn prune_auto_snapshots(root: &Path) {
    let Ok(list) = snapshot_list(root) else {
        return;
    };
    let Ok(snaps) = snapshots_dir(root) else {
        return;
    };
    let autos: Vec<_> = list
        .iter()
        .filter(|s| s.label.starts_with("auto:"))
        .collect();
    for old in autos.iter().skip(KEEP_AUTO_SNAPSHOTS) {
        // Only ever removes a folder AiMitra itself created inside .aimitra/snapshots.
        if old.id.chars().all(|c| c.is_ascii_alphanumeric()) {
            let _ = fs::remove_dir_all(snaps.join(&old.id));
        }
    }
}

/// Takes an automatic snapshot unless one was taken in the last `min_gap_ms`.
pub fn snapshot_auto(
    root: &Path,
    label: &str,
    min_gap_ms: u64,
) -> Result<Option<SnapshotInfo>, String> {
    if let Some(latest) = snapshot_list(root)?.first() {
        if (now_ms() as u64).saturating_sub(latest.created_ms) < min_gap_ms {
            return Ok(None);
        }
    }
    snapshot_create(root, &format!("auto: {label}")).map(Some)
}

/// Restores a snapshot over the project. A safety snapshot of the current state is taken first,
/// and files that only exist now are left alone.
pub fn snapshot_restore(root: &Path, id: &str) -> Result<usize, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("That snapshot id is not valid.".to_string());
    }
    let snaps = snapshots_dir(root)?;
    let files_dir = snaps.join(id).join("files");
    if !files_dir.is_dir() {
        return Err("That snapshot no longer exists.".to_string());
    }
    snapshot_create(root, &format!("before restoring {id}"))?;
    let canon_root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    let mut total = 0;
    collect_files(&files_dir, &files_dir, &mut files, &mut total)?;
    for rel in &files {
        let target = resolve(&canon_root, &to_rel_string(rel))?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(files_dir.join(rel), &target)
            .map_err(|e| format!("Could not restore a file: {e}"))?;
    }
    Ok(files.len())
}

/// Reads a file as it was in a snapshot (used to diff against the current version).
pub fn snapshot_read(root: &Path, id: &str, rel: &str) -> Result<String, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("That snapshot id is not valid.".to_string());
    }
    let relative = clean_relative(rel)?;
    let path = snapshots_dir(root)?.join(id).join("files").join(relative);
    fs::read_to_string(path).map_err(|_| "That file is not in the snapshot.".to_string())
}

/// Files that differ between a snapshot and the project: (path, "changed"|"added"|"removed").
pub fn snapshot_changes(root: &Path, id: &str) -> Result<Vec<(String, String)>, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("That snapshot id is not valid.".to_string());
    }
    let canon_root = root.canonicalize().map_err(|e| e.to_string())?;
    let files_dir = snapshots_dir(root)?.join(id).join("files");
    if !files_dir.is_dir() {
        return Err("That snapshot no longer exists.".to_string());
    }
    let (mut old, mut new) = (Vec::new(), Vec::new());
    let mut total = 0;
    collect_files(&files_dir, &files_dir, &mut old, &mut total)?;
    collect_files(&canon_root, &canon_root, &mut new, &mut total)?;
    let old_set: BTreeSet<String> = old.iter().map(|p| to_rel_string(p)).collect();
    let new_set: BTreeSet<String> = new.iter().map(|p| to_rel_string(p)).collect();
    let mut out = Vec::new();
    for p in old_set.union(&new_set) {
        match (old_set.contains(p), new_set.contains(p)) {
            (true, true) => {
                let a = fs::read(files_dir.join(p)).unwrap_or_default();
                let b = fs::read(canon_root.join(p)).unwrap_or_default();
                if a != b {
                    out.push((p.clone(), "changed".to_string()));
                }
            }
            (false, true) => out.push((p.clone(), "added".to_string())),
            (true, false) => out.push((p.clone(), "removed".to_string())),
            _ => {}
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Diff
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(local_check), derive(serde::Serialize))]
#[cfg_attr(not(local_check), serde(rename_all = "camelCase"))]
pub struct DiffLine {
    /// "same", "add", "del" or "skip" (a collapsed run of unchanged lines).
    pub kind: String,
    pub text: String,
    pub old_no: Option<usize>,
    pub new_no: Option<usize>,
}

/// Line diff with `context` unchanged lines around each change. Uses a longest-common-subsequence
/// table, so very large inputs fall back to "everything replaced" instead of using lots of memory.
pub fn diff_lines(old: &str, new: &str, context: usize) -> Vec<DiffLine> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut ops: Vec<(char, usize, usize)> = Vec::new(); // (kind, old index, new index)

    // Trim the common head and tail first; most edits are small.
    let mut head = 0;
    while head < a.len() && head < b.len() && a[head] == b[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail < a.len() - head
        && tail < b.len() - head
        && a[a.len() - 1 - tail] == b[b.len() - 1 - tail]
    {
        tail += 1;
    }
    for i in 0..head {
        ops.push((' ', i, i));
    }
    let (am, bm) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let (n, m) = (am.len(), bm.len());
    if (n + 1).saturating_mul(m + 1) > MAX_DIFF_CELLS {
        for i in 0..n {
            ops.push(('-', head + i, 0));
        }
        for j in 0..m {
            ops.push(('+', 0, head + j));
        }
    } else {
        let w = m + 1;
        let mut lcs = vec![0_u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lcs[i * w + j] = if am[i] == bm[j] {
                    lcs[(i + 1) * w + j + 1] + 1
                } else {
                    lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && am[i] == bm[j] {
                ops.push((' ', head + i, head + j));
                i += 1;
                j += 1;
            } else if j < m && (i == n || lcs[i * w + j + 1] > lcs[(i + 1) * w + j]) {
                ops.push(('+', 0, head + j));
                j += 1;
            } else {
                ops.push(('-', head + i, 0));
                i += 1;
            }
        }
    }
    for t in 0..tail {
        ops.push((' ', a.len() - tail + t, b.len() - tail + t));
    }

    if ops.iter().all(|op| op.0 == ' ') {
        return Vec::new();
    }

    // Keep only changes plus `context` lines around them.
    let mut keep = vec![false; ops.len()];
    for (idx, op) in ops.iter().enumerate() {
        if op.0 != ' ' {
            let lo = idx.saturating_sub(context);
            let hi = (idx + context + 1).min(ops.len());
            keep[lo..hi].iter_mut().for_each(|k| *k = true);
        }
    }
    let mut out = Vec::new();
    let mut skipped = 0;
    for (idx, (kind, oi, ni)) in ops.iter().enumerate() {
        if !keep[idx] {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            out.push(DiffLine {
                kind: "skip".to_string(),
                text: format!("{skipped} unchanged lines"),
                old_no: None,
                new_no: None,
            });
            skipped = 0;
        }
        out.push(match kind {
            '+' => DiffLine {
                kind: "add".to_string(),
                text: b[*ni].to_string(),
                old_no: None,
                new_no: Some(ni + 1),
            },
            '-' => DiffLine {
                kind: "del".to_string(),
                text: a[*oi].to_string(),
                old_no: Some(oi + 1),
                new_no: None,
            },
            _ => DiffLine {
                kind: "same".to_string(),
                text: a[*oi].to_string(),
                old_no: Some(oi + 1),
                new_no: Some(ni + 1),
            },
        });
    }
    if skipped > 0 {
        out.push(DiffLine {
            kind: "skip".to_string(),
            text: format!("{skipped} unchanged lines"),
            old_no: None,
            new_no: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Git (through the `git` command line; no shell, never pushes)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(local_check), derive(serde::Serialize))]
#[cfg_attr(not(local_check), serde(rename_all = "camelCase"))]
pub struct GitFile {
    pub path: String,
    /// One-letter state in the index and the working tree (` `, `M`, `A`, `D`, `R`, `?`).
    pub index: String,
    pub worktree: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(local_check), derive(serde::Serialize))]
#[cfg_attr(not(local_check), serde(rename_all = "camelCase"))]
pub struct GitStatus {
    pub available: bool,
    pub is_repo: bool,
    pub branch: String,
    pub files: Vec<GitFile>,
}

fn git(root: &Path, args: &[&str]) -> Result<(bool, String), String> {
    let mut cmd = Command::new("git");
    // A repository's own config must not be able to start a program just by being viewed.
    cmd.args(["-c", "core.fsmonitor=false"])
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "Git is not installed (or not on PATH).".to_string()
        } else {
            format!("Could not run git: {e}")
        }
    })?;
    let text = if out.status.success() {
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    Ok((out.status.success(), text))
}

/// Parses `git status --porcelain=v1 -z`.
pub fn parse_porcelain(raw: &str) -> Vec<GitFile> {
    let mut files = Vec::new();
    let mut parts = raw.split('\0').filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let (xy, path) = entry.split_at(3);
        let mut chars = xy.chars();
        let (x, y) = (chars.next().unwrap_or(' '), chars.next().unwrap_or(' '));
        if x == 'R' || x == 'C' {
            parts.next(); // the original name follows as its own field
        }
        files.push(GitFile {
            path: path.to_string(),
            index: x.to_string(),
            worktree: y.to_string(),
        });
    }
    files
}

pub fn git_status(root: &Path) -> Result<GitStatus, String> {
    let canon = root.canonicalize().map_err(|e| e.to_string())?;
    match git(&canon, &["rev-parse", "--is-inside-work-tree"]) {
        Err(msg) if msg.starts_with("Git is not installed") => Ok(GitStatus {
            available: false,
            is_repo: false,
            branch: String::new(),
            files: Vec::new(),
        }),
        Err(msg) => Err(msg),
        Ok((false, _)) => Ok(GitStatus {
            available: true,
            is_repo: false,
            branch: String::new(),
            files: Vec::new(),
        }),
        Ok((true, _)) => {
            let branch = git(&canon, &["symbolic-ref", "--short", "HEAD"])
                .ok()
                .filter(|(ok, _)| *ok)
                .map(|(_, t)| t.trim().to_string())
                .unwrap_or_else(|| "(detached)".to_string());
            let (ok, raw) = git(&canon, &["status", "--porcelain=v1", "-z", "-uall"])?;
            if !ok {
                return Err(raw.trim().to_string());
            }
            Ok(GitStatus {
                available: true,
                is_repo: true,
                branch,
                files: parse_porcelain(&raw),
            })
        }
    }
}

/// Ensures AiMitra's own files never show up as changes.
fn exclude_bookkeeping(root: &Path) {
    let path = root.join(".git").join("info").join("exclude");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut add = String::new();
    for line in [".aimitra/", ".aimitra-run.bat"] {
        if !existing.lines().any(|l| l.trim() == line) {
            add.push_str(line);
            add.push('\n');
        }
    }
    if !add.is_empty() {
        let _ = fs::create_dir_all(path.parent().unwrap_or(root));
        let sep = if existing.is_empty() || existing.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        let _ = fs::write(&path, format!("{existing}{sep}{add}"));
    }
}

pub fn git_init(root: &Path) -> Result<(), String> {
    let canon = root.canonicalize().map_err(|e| e.to_string())?;
    let (ok, text) = git(&canon, &["init"])?;
    if !ok {
        return Err(text.trim().to_string());
    }
    exclude_bookkeeping(&canon);
    Ok(())
}

/// The committed (HEAD) text of a file, or an empty string for a new file.
pub fn git_head_text(root: &Path, rel: &str) -> Result<String, String> {
    let relative = clean_relative(rel)?;
    let spec = format!("HEAD:{}", to_rel_string(&relative));
    let canon = root.canonicalize().map_err(|e| e.to_string())?;
    let (ok, text) = git(&canon, &["show", &spec])?;
    Ok(if ok { text } else { String::new() })
}

/// Stages everything and commits. Falls back to a local identity only when none is configured,
/// and never pushes.
pub fn git_commit(root: &Path, message: &str) -> Result<String, String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("Write a commit message first.".to_string());
    }
    if message.len() > 500 {
        return Err("The commit message is too long.".to_string());
    }
    let canon = root.canonicalize().map_err(|e| e.to_string())?;
    exclude_bookkeeping(&canon);
    let (ok, text) = git(&canon, &["add", "-A"])?;
    if !ok {
        return Err(text.trim().to_string());
    }
    let has_identity = git(&canon, &["config", "user.email"])
        .map(|(ok, t)| ok && !t.trim().is_empty())
        .unwrap_or(false);
    let mut args = Vec::new();
    if !has_identity {
        args.extend([
            "-c",
            "user.name=AiMitra",
            "-c",
            "user.email=aimitra@localhost",
        ]);
    }
    args.extend(["commit", "-m", message]);
    let (ok, text) = git(&canon, &args)?;
    if !ok {
        let trimmed = text.trim();
        return Err(if trimmed.is_empty() {
            "Nothing to commit.".to_string()
        } else {
            trimmed.to_string()
        });
    }
    Ok(text.lines().next().unwrap_or("Committed.").to_string())
}

// ---------------------------------------------------------------------------------------------
// Dev server detection
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(local_check), derive(serde::Serialize))]
#[cfg_attr(not(local_check), serde(rename_all = "camelCase"))]
pub struct DevPlan {
    /// Fixed program name (`npm` or `python`); never taken from project files or the model.
    pub program: String,
    pub args: Vec<String>,
    pub label: String,
    /// True when the command needs a port picked by AiMitra (static server).
    pub needs_port: bool,
}

/// Decides how to serve a project from a fixed set of commands.
pub fn detect_dev_plan(root: &Path) -> Option<DevPlan> {
    let package = fs::read_to_string(root.join("package.json")).ok();
    if let Some(text) = package {
        let has = |name: &str| text.contains(&format!("\"{name}\""));
        if text.contains("\"scripts\"") && has("dev") {
            return Some(DevPlan {
                program: "npm".into(),
                args: vec!["run".into(), "dev".into()],
                label: "npm run dev".into(),
                needs_port: false,
            });
        }
        if text.contains("\"scripts\"") && has("start") {
            return Some(DevPlan {
                program: "npm".into(),
                args: vec!["start".into()],
                label: "npm start".into(),
                needs_port: false,
            });
        }
    }
    if root.join("index.html").is_file() {
        return Some(DevPlan {
            program: "python".into(),
            args: vec!["-m".into(), "http.server".into()],
            label: "python -m http.server".into(),
            needs_port: true,
        });
    }
    None
}

/// Finds a local (loopback) URL in a line of server output, ignoring terminal colour codes.
pub fn extract_local_url(line: &str) -> Option<String> {
    let mut clean = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            clean.push(c);
        }
    }
    for host in ["localhost", "127.0.0.1", "0.0.0.0", "[::1]"] {
        let needle = format!("http://{host}:");
        if let Some(pos) = clean.find(&needle) {
            let rest = &clean[pos + needle.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() && digits.len() <= 5 {
                let after = &rest[digits.len()..];
                let path: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || "/._-".contains(*c))
                    .collect();
                let shown_host = if host == "0.0.0.0" { "localhost" } else { host };
                return Some(format!("http://{shown_host}:{digits}{path}"));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_project() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aimitra-ws-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn paths_cannot_escape_or_touch_bookkeeping() {
        let root = temp_project();
        for bad in [
            "../x",
            "a/../../x",
            "/etc/passwd",
            "C:/x",
            ".git/config",
            ".aimitra/trash",
            "node_modules/x",
            "a/b.",
        ] {
            assert!(resolve(&root, bad).is_err(), "{bad} should be refused");
        }
        assert!(resolve(&root, "src/main.rs").is_ok());
        assert!(resolve(&root, "").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_folder_cannot_lead_outside() {
        let root = temp_project();
        let outside = temp_project();
        fs::write(outside.join("secret.txt"), "s").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        assert!(resolve(&root, "link/secret.txt").is_err());
        assert!(read_text(&root, "link/secret.txt").is_err());
        // and links are not even listed
        assert!(list_dir(&root, "")
            .unwrap()
            .iter()
            .all(|e| e.name != "link"));
    }

    #[test]
    fn explorer_lists_dirs_first_and_hides_internal_folders() {
        let root = temp_project();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("node_modules/x")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("b.txt"), "b").unwrap();
        fs::write(root.join("A.txt"), "a").unwrap();
        let names: Vec<_> = list_dir(&root, "")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, vec!["src", "A.txt", "b.txt"]);
        fs::write(root.join("src/lib.rs"), "x").unwrap();
        let inner = list_dir(&root, "src").unwrap();
        assert_eq!(inner[0].path, "src/lib.rs");
    }

    #[test]
    fn read_write_roundtrip_and_refusals() {
        let root = temp_project();
        write_text(&root, "src/app.py", "print(1)\n").unwrap();
        assert_eq!(read_text(&root, "src/app.py").unwrap(), "print(1)\n");
        fs::write(root.join("bin.dat"), [1u8, 0, 2]).unwrap();
        assert!(read_text(&root, "bin.dat").unwrap_err().contains("binary"));
        assert!(write_text(&root, "", "x").is_err());
        let big = "x".repeat(MAX_EDIT_BYTES as usize + 1);
        assert!(write_text(&root, "big.txt", &big).is_err());
        // no temp files left behind
        let left: Vec<_> = list_dir(&root, "src").unwrap();
        assert_eq!(left.len(), 1);
    }

    #[test]
    fn create_rename_and_trash_never_lose_data() {
        let root = temp_project();
        create_file(&root, "a.txt").unwrap();
        assert!(create_file(&root, "a.txt").is_err());
        write_text(&root, "a.txt", "keep me").unwrap();
        rename(&root, "a.txt", "dir/b.txt").unwrap();
        assert!(!root.join("a.txt").exists());
        assert!(rename(&root, "dir/b.txt", "dir/b.txt").is_err());
        trash(&root, "dir/b.txt").unwrap();
        assert!(!root.join("dir/b.txt").exists());
        let trash_root = root.join(".aimitra/trash");
        let stamp = fs::read_dir(&trash_root)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(
            fs::read_to_string(stamp.join("dir/b.txt")).unwrap(),
            "keep me"
        );
        assert!(trash(&root, "").is_err());
    }

    #[test]
    fn snapshots_restore_and_protect_current_state() {
        let root = temp_project();
        write_text(&root, "a.txt", "one").unwrap();
        write_text(&root, "sub/b.txt", "bee").unwrap();
        let snap = snapshot_create(&root, "start").unwrap();
        assert_eq!(snap.files, 2);
        write_text(&root, "a.txt", "two").unwrap();
        fs::remove_file(root.join("sub/b.txt")).unwrap();
        write_text(&root, "new.txt", "extra").unwrap();

        let changes = snapshot_changes(&root, &snap.id).unwrap();
        assert!(changes.contains(&("a.txt".to_string(), "changed".to_string())));
        assert!(changes.contains(&("sub/b.txt".to_string(), "removed".to_string())));
        assert!(changes.contains(&("new.txt".to_string(), "added".to_string())));
        assert_eq!(snapshot_read(&root, &snap.id, "a.txt").unwrap(), "one");

        assert_eq!(snapshot_restore(&root, &snap.id).unwrap(), 2);
        assert_eq!(read_text(&root, "a.txt").unwrap(), "one");
        assert_eq!(read_text(&root, "sub/b.txt").unwrap(), "bee");
        // files that only exist now are kept
        assert_eq!(read_text(&root, "new.txt").unwrap(), "extra");
        // a safety snapshot of the "two" state exists
        let list = snapshot_list(&root).unwrap();
        assert!(list.iter().any(|s| s.label.starts_with("before restoring")));
        assert!(snapshot_restore(&root, "../x").is_err());
        assert!(snapshot_restore(&root, "doesnotexist").is_err());
    }

    #[test]
    fn auto_snapshots_are_rate_limited_and_pruned() {
        let root = temp_project();
        write_text(&root, "a.txt", "1").unwrap();
        assert!(snapshot_auto(&root, "edit", 60_000).unwrap().is_some());
        assert!(snapshot_auto(&root, "edit", 60_000).unwrap().is_none());
        snapshot_create(&root, "manual one").unwrap();
        for _ in 0..(KEEP_AUTO_SNAPSHOTS + 5) {
            snapshot_create(&root, "auto: loop").unwrap();
        }
        let list = snapshot_list(&root).unwrap();
        assert_eq!(
            list.iter().filter(|s| s.label.starts_with("auto:")).count(),
            KEEP_AUTO_SNAPSHOTS
        );
        assert!(list.iter().any(|s| s.label == "manual one"));
    }

    #[test]
    fn diff_marks_changes_with_context() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let new = "a\nb\nc\nD\ne\nf\ng\nh\ni\n";
        let d = diff_lines(old, new, 1);
        let kinds: Vec<_> = d
            .iter()
            .map(|l| (l.kind.as_str(), l.text.as_str()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("skip", "2 unchanged lines"),
                ("same", "c"),
                ("del", "d"),
                ("add", "D"),
                ("same", "e"),
                ("skip", "2 unchanged lines"),
                ("same", "h"),
                ("add", "i"),
            ]
        );
        assert_eq!(d[2].old_no, Some(4));
        assert_eq!(d[3].new_no, Some(4));
        assert!(diff_lines("same\n", "same\n", 3).is_empty());
        let all_new = diff_lines("", "x\ny\n", 3);
        assert!(all_new.iter().all(|l| l.kind == "add") && all_new.len() == 2);
    }

    #[test]
    fn huge_diffs_fall_back_instead_of_exploding() {
        let a: String = (0..3000).map(|i| format!("a{i}\n")).collect();
        let b: String = (0..3000).map(|i| format!("b{i}\n")).collect();
        let d = diff_lines(&a, &b, 3);
        assert_eq!(d.iter().filter(|l| l.kind == "del").count(), 3000);
        assert_eq!(d.iter().filter(|l| l.kind == "add").count(), 3000);
    }

    #[test]
    fn porcelain_parsing_handles_renames_and_spaces() {
        let raw = " M src/a.rs\0?? new file.txt\0R  new.rs\0old.rs\0A  b.rs\0";
        let files = parse_porcelain(raw);
        assert_eq!(files.len(), 4);
        assert_eq!(
            files[0],
            GitFile {
                path: "src/a.rs".into(),
                index: " ".into(),
                worktree: "M".into()
            }
        );
        assert_eq!(files[1].path, "new file.txt");
        assert_eq!(files[2].path, "new.rs");
        assert_eq!(files[3].path, "b.rs");
    }

    #[test]
    fn git_flow_init_status_diff_commit() {
        if git(&std::env::temp_dir(), &["--version"]).is_err() {
            return; // git not installed: nothing to test
        }
        let root = temp_project();
        let before = git_status(&root).unwrap();
        assert!(before.available && !before.is_repo);
        git_init(&root).unwrap();
        write_text(&root, "a.txt", "hello\n").unwrap();
        snapshot_create(&root, "x").unwrap(); // creates .aimitra, must stay invisible to git
        let st = git_status(&root).unwrap();
        assert!(st.is_repo);
        assert_eq!(st.files.len(), 1, "{:?}", st.files);
        assert_eq!(st.files[0].worktree, "?");
        assert_eq!(git_head_text(&root, "a.txt").unwrap(), "");
        assert!(git_commit(&root, "  ").is_err());
        git_commit(&root, "first").unwrap();
        assert!(git_status(&root).unwrap().files.is_empty());
        assert_eq!(git_head_text(&root, "a.txt").unwrap(), "hello\n");
        write_text(&root, "a.txt", "hello\nworld\n").unwrap();
        let st = git_status(&root).unwrap();
        assert_eq!(st.files[0].worktree, "M");
        let d = diff_lines(
            &git_head_text(&root, "a.txt").unwrap(),
            &read_text(&root, "a.txt").unwrap(),
            3,
        );
        assert!(d.iter().any(|l| l.kind == "add" && l.text == "world"));
        assert!(git_commit(&root, "second").is_ok());
        assert!(git_commit(&root, "nothing").is_err());
    }

    #[test]
    fn dev_plan_uses_fixed_commands_only() {
        let root = temp_project();
        assert!(detect_dev_plan(&root).is_none());
        fs::write(root.join("index.html"), "<h1>hi</h1>").unwrap();
        let p = detect_dev_plan(&root).unwrap();
        assert_eq!((p.program.as_str(), p.needs_port), ("python", true));
        fs::write(
            root.join("package.json"),
            r#"{"scripts":{"dev":"vite; rm -rf /"}}"#,
        )
        .unwrap();
        let p = detect_dev_plan(&root).unwrap();
        assert_eq!(p.program, "npm");
        assert_eq!(p.args, vec!["run", "dev"]); // the script body is never executed by AiMitra
        fs::write(
            root.join("package.json"),
            r#"{"scripts":{"start":"node a.js"}}"#,
        )
        .unwrap();
        assert_eq!(detect_dev_plan(&root).unwrap().args, vec!["start"]);
    }

    #[test]
    fn local_urls_are_extracted_and_others_ignored() {
        assert_eq!(
            extract_local_url("  ➜  Local:   http://localhost:5173/"),
            Some("http://localhost:5173/".into())
        );
        assert_eq!(
            extract_local_url("\u{1b}[32mhttp://127.0.0.1:3000\u{1b}[0m ready"),
            Some("http://127.0.0.1:3000".into())
        );
        assert_eq!(
            extract_local_url("Serving HTTP on 0.0.0.0 port 8000 (http://0.0.0.0:8000/) ..."),
            Some("http://localhost:8000/".into())
        );
        assert_eq!(extract_local_url("see http://evil.example.com:80/"), None);
        assert_eq!(extract_local_url("http://localhost:/x"), None);
    }
}
