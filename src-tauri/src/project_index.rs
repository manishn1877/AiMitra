//! Project Intelligence: a small, local search index over a project folder.
//!
//! It scans a folder (skipping dependency folders, build output, secrets and binary files), splits
//! source files into overlapping chunks and ranks chunks for a question with BM25 plus a bonus for
//! file-name matches. Nothing leaves the computer and no extra dependency is needed.
//! Changed files are re-read by `refresh`, so the index stays current without a full rescan of contents.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_FILES: usize = 3000;
const MAX_FILE_BYTES: u64 = 300_000;
const MAX_TOTAL_BYTES: u64 = 40_000_000;
const MAX_DEPTH: usize = 12;
const CHUNK_LINES: usize = 40;
const CHUNK_OVERLAP: usize = 5;
const MAX_SYMBOLS_PER_FILE: usize = 40;

const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    ".git",
    ".hg",
    ".svn",
    "dist",
    "build",
    "out",
    ".next",
    ".nuxt",
    ".venv",
    "venv",
    "env",
    "__pycache__",
    ".idea",
    ".vscode",
    ".gradle",
    ".cache",
    "coverage",
    "vendor",
    "bower_components",
    ".mypy_cache",
    ".pytest_cache",
];

const SKIP_FILES: &[&str] = &[
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "cargo.lock",
    "poetry.lock",
    "composer.lock",
    "gemfile.lock",
    ".npmrc",
    ".pypirc",
    ".netrc",
    ".ds_store",
];

const TEXT_EXTENSIONS: &[&str] = &[
    "rs", "py", "js", "jsx", "ts", "tsx", "mjs", "cjs", "java", "kt", "go", "c", "h", "cpp", "cc",
    "hpp", "cs", "rb", "php", "swift", "sh", "ps1", "bat", "sql", "html", "css", "scss", "vue",
    "svelte", "json", "toml", "yaml", "yml", "md", "txt", "xml", "gradle", "ini", "cfg",
];

const MANIFESTS: &[&str] = &[
    "package.json",
    "cargo.toml",
    "requirements.txt",
    "pyproject.toml",
    "pom.xml",
    "go.mod",
    "build.gradle",
    "composer.json",
    "gemfile",
];

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "this", "that", "from", "into", "are", "how", "what", "where",
    "does", "find", "show", "me", "is", "in", "of", "to", "a", "an", "it", "on", "or", "my", "our",
    "all", "any", "can", "you", "use", "used", "which", "who", "why", "when", "there", "here",
];

/// File names that may hold credentials are never indexed.
fn is_secret_name(lower: &str) -> bool {
    lower.starts_with(".env")
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.ends_with(".p12")
        || lower.ends_with(".pfx")
        || lower.ends_with(".keystore")
        || lower.contains("secret")
        || lower.contains("credential")
}

fn should_skip_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if is_secret_name(&lower) || SKIP_FILES.contains(&lower.as_str()) || lower.ends_with(".min.js")
    {
        return true;
    }
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    !TEXT_EXTENSIONS.contains(&ext)
}

fn language_of(rel: &str) -> &'static str {
    let ext = rel.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "rs" => "Rust",
        "py" => "Python",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "ts" | "tsx" => "TypeScript",
        "java" => "Java",
        "kt" => "Kotlin",
        "go" => "Go",
        "c" | "h" => "C",
        "cpp" | "cc" | "hpp" => "C++",
        "cs" => "C#",
        "rb" => "Ruby",
        "php" => "PHP",
        "swift" => "Swift",
        "sh" | "ps1" | "bat" => "Shell",
        "sql" => "SQL",
        "html" => "HTML",
        "css" | "scss" => "CSS",
        "vue" => "Vue",
        "svelte" => "Svelte",
        _ => "",
    }
}

/// Splits text into lowercase search terms. Identifiers are indexed whole and in parts, so a
/// search for "auth service" finds `AuthService` and `auth_service`.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for word in text.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
        if word.is_empty() {
            continue;
        }
        let whole = word.to_lowercase();
        let parts = split_identifier(word);
        if parts.len() > 1 && whole.len() >= 2 {
            tokens.push(whole.clone());
        }
        for part in parts {
            if part.len() >= 2 && !STOP_WORDS.contains(&part.as_str()) {
                tokens.push(part);
            }
        }
    }
    tokens
}

fn split_identifier(word: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = word.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current).to_lowercase());
            }
            continue;
        }
        let prev_lower = i > 0 && chars[i - 1].is_lowercase();
        let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
        let prev_upper = i > 0 && chars[i - 1].is_uppercase();
        let boundary = c.is_uppercase() && (prev_lower || (prev_upper && next_lower));
        if boundary && !current.is_empty() {
            parts.push(std::mem::take(&mut current).to_lowercase());
        }
        current.push(c);
    }
    if !current.is_empty() {
        parts.push(current.to_lowercase());
    }
    parts
}

/// The declared name on a line such as `pub async fn run(` or `class AuthService:`.
fn symbol_of(line: &str) -> Option<String> {
    const PREFIXES: &[(&str, &str)] = &[
        ("pub async fn ", "fn"),
        ("pub(crate) fn ", "fn"),
        ("pub fn ", "fn"),
        ("async fn ", "fn"),
        ("fn ", "fn"),
        ("def ", "def"),
        ("async def ", "def"),
        ("class ", "class"),
        ("export default class ", "class"),
        ("export class ", "class"),
        ("export async function ", "function"),
        ("export function ", "function"),
        ("async function ", "function"),
        ("function ", "function"),
        ("pub struct ", "struct"),
        ("struct ", "struct"),
        ("pub enum ", "enum"),
        ("enum ", "enum"),
        ("pub trait ", "trait"),
        ("trait ", "trait"),
        ("interface ", "interface"),
        ("export interface ", "interface"),
        ("func ", "func"),
    ];
    let trimmed = line.trim_start();
    for (prefix, kind) in PREFIXES {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                return Some(format!("{kind} {name}"));
            }
        }
    }
    None
}

#[derive(Debug, Clone)]
struct Chunk {
    start_line: usize,
    end_line: usize,
    text: String,
    terms: HashMap<String, u16>,
    length: usize,
}

#[derive(Debug, Clone)]
struct IndexedFile {
    size: u64,
    modified: Option<SystemTime>,
    language: &'static str,
    symbols: Vec<(usize, String)>,
    chunks: Vec<Chunk>,
}

struct FileMeta {
    rel: String,
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub root: String,
    pub name: String,
    pub files: usize,
    pub chunks: usize,
    pub bytes: u64,
    pub languages: Vec<(String, usize)>,
    pub frameworks: Vec<String>,
    pub key_files: Vec<String>,
    pub skipped: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub path: String,
    pub start_line: usize,
    pub end_line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RefreshStats {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

pub struct ProjectIndex {
    root: PathBuf,
    files: HashMap<String, IndexedFile>,
    manifests: Vec<(String, String)>,
    /// Files that were looked at and refused (binary): remembered so refresh does not re-read them.
    rejected: HashMap<String, (u64, Option<SystemTime>)>,
    skipped: usize,
    truncated: bool,
}

fn walk(root: &Path) -> (Vec<FileMeta>, usize, bool) {
    let mut found = Vec::new();
    let mut skipped = 0_usize;
    let mut truncated = false;
    let mut total = 0_u64;
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            // Symbolic links are never followed: they could point outside the project.
            if file_type.is_symlink() {
                skipped += 1;
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if file_type.is_dir() {
                if SKIP_DIRS.contains(&name.to_ascii_lowercase().as_str()) || depth >= MAX_DEPTH {
                    skipped += 1;
                } else {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            if should_skip_file(&name) {
                skipped += 1;
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.len() > MAX_FILE_BYTES {
                skipped += 1;
                continue;
            }
            if found.len() >= MAX_FILES || total + metadata.len() > MAX_TOTAL_BYTES {
                truncated = true;
                continue;
            }
            total += metadata.len();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            found.push(FileMeta {
                rel,
                path,
                size: metadata.len(),
                modified: metadata.modified().ok(),
            });
        }
    }
    found.sort_by(|a, b| a.rel.cmp(&b.rel));
    (found, skipped, truncated)
}

fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return None; // binary
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn build_file(meta: &FileMeta, text: &str) -> IndexedFile {
    let lines: Vec<&str> = text.lines().collect();
    let mut symbols = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if symbols.len() < MAX_SYMBOLS_PER_FILE {
            if let Some(symbol) = symbol_of(line) {
                symbols.push((i + 1, symbol));
            }
        }
    }

    let mut chunks = Vec::new();
    let step = CHUNK_LINES - CHUNK_OVERLAP;
    let mut start = 0;
    while start < lines.len() {
        let end = (start + CHUNK_LINES).min(lines.len());
        let body = lines[start..end].join("\n");
        let mut terms: HashMap<String, u16> = HashMap::new();
        let tokens = tokenize(&body);
        let length = tokens.len().max(1);
        for token in tokens {
            let count = terms.entry(token).or_insert(0);
            *count = count.saturating_add(1);
        }
        chunks.push(Chunk {
            start_line: start + 1,
            end_line: end,
            text: body,
            terms,
            length,
        });
        if end == lines.len() {
            break;
        }
        start += step;
    }

    IndexedFile {
        size: meta.size,
        modified: meta.modified,
        language: language_of(&meta.rel),
        symbols,
        chunks,
    }
}

impl ProjectIndex {
    pub fn build(root: &Path) -> Result<Self, String> {
        if !root.is_dir() {
            return Err("That folder does not exist.".to_string());
        }
        if root.components().count() <= 1 || root.parent().is_none() {
            return Err("Pick a project folder, not a whole drive.".to_string());
        }
        let root = root
            .canonicalize()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
        let (metas, skipped, truncated) = walk(&root);
        let mut index = ProjectIndex {
            root,
            files: HashMap::new(),
            manifests: Vec::new(),
            rejected: HashMap::new(),
            skipped,
            truncated,
        };
        for meta in &metas {
            index.add(meta);
        }
        Ok(index)
    }

    fn add(&mut self, meta: &FileMeta) {
        let Some(text) = read_text(&meta.path) else {
            self.skipped += 1;
            self.rejected
                .insert(meta.rel.clone(), (meta.size, meta.modified));
            return;
        };
        let lower = meta.rel.to_ascii_lowercase();
        let file_name = lower.rsplit('/').next().unwrap_or("");
        if MANIFESTS.contains(&file_name) && meta.rel.matches('/').count() <= 2 {
            self.manifests
                .push((file_name.to_string(), text.to_ascii_lowercase()));
        }
        self.files.insert(meta.rel.clone(), build_file(meta, &text));
    }

    /// Re-reads only files that were added, changed or removed since the last scan.
    pub fn refresh(&mut self) -> RefreshStats {
        let (metas, skipped, truncated) = walk(&self.root);
        self.skipped = skipped;
        self.truncated = truncated;
        let mut stats = RefreshStats::default();
        let current: HashSet<&str> = metas.iter().map(|m| m.rel.as_str()).collect();

        let gone: Vec<String> = self
            .files
            .keys()
            .filter(|k| !current.contains(k.as_str()))
            .cloned()
            .collect();
        for key in gone {
            self.files.remove(&key);
            stats.removed += 1;
        }

        self.rejected.retain(|k, _| current.contains(k.as_str()));
        self.manifests.clear();
        for meta in &metas {
            if self.rejected.get(&meta.rel) == Some(&(meta.size, meta.modified)) {
                self.skipped += 1;
                continue;
            }
            let unchanged = self
                .files
                .get(&meta.rel)
                .is_some_and(|f| f.size == meta.size && f.modified == meta.modified);
            if unchanged {
                // Manifests are tiny; keep the framework detection current.
                let lower = meta.rel.to_ascii_lowercase();
                let name = lower.rsplit('/').next().unwrap_or("");
                if MANIFESTS.contains(&name) && meta.rel.matches('/').count() <= 2 {
                    if let Some(text) = read_text(&meta.path) {
                        self.manifests
                            .push((name.to_string(), text.to_ascii_lowercase()));
                    }
                }
                continue;
            }
            let existed = self.files.contains_key(&meta.rel);
            self.add(meta);
            if existed {
                stats.changed += 1;
            } else {
                stats.added += 1;
            }
        }
        stats
    }

    fn frameworks(&self) -> Vec<String> {
        const HINTS: &[(&str, &str, &str)] = &[
            ("package.json", "\"react\"", "React"),
            ("package.json", "\"vue\"", "Vue"),
            ("package.json", "\"svelte\"", "Svelte"),
            ("package.json", "\"next\"", "Next.js"),
            ("package.json", "\"express\"", "Express"),
            ("package.json", "\"vite\"", "Vite"),
            ("package.json", "\"@tauri-apps", "Tauri"),
            ("cargo.toml", "tauri", "Tauri"),
            ("cargo.toml", "axum", "Axum"),
            ("cargo.toml", "actix", "Actix"),
            ("cargo.toml", "tokio", "Tokio"),
            ("requirements.txt", "django", "Django"),
            ("requirements.txt", "flask", "Flask"),
            ("requirements.txt", "fastapi", "FastAPI"),
            ("pyproject.toml", "django", "Django"),
            ("pyproject.toml", "flask", "Flask"),
            ("pyproject.toml", "fastapi", "FastAPI"),
            ("pom.xml", "spring", "Spring"),
            ("build.gradle", "spring", "Spring"),
            ("composer.json", "laravel", "Laravel"),
        ];
        let mut found: Vec<String> = Vec::new();
        for (file, needle, label) in HINTS {
            let hit = self
                .manifests
                .iter()
                .any(|(name, text)| name == file && text.contains(needle));
            if hit && !found.iter().any(|f| f == label) {
                found.push((*label).to_string());
            }
        }
        found
    }

    pub fn summary(&self) -> Summary {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut bytes = 0;
        let mut chunks = 0;
        for (rel, file) in &self.files {
            bytes += file.size;
            chunks += file.chunks.len();
            let language = if file.language.is_empty() {
                language_of(rel)
            } else {
                file.language
            };
            if !language.is_empty() {
                *counts.entry(language).or_insert(0) += 1;
            }
        }
        let mut languages: Vec<(String, usize)> = counts
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        languages.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

        let key_names = [
            "readme.md",
            "package.json",
            "cargo.toml",
            "pyproject.toml",
            "requirements.txt",
            "pom.xml",
            "go.mod",
            "main.rs",
            "main.py",
            "app.py",
            "index.js",
            "index.ts",
            "main.ts",
            "main.tsx",
            "app.tsx",
            "index.html",
        ];
        let mut key_files: Vec<String> = self
            .files
            .keys()
            .filter(|rel| {
                let lower = rel.to_ascii_lowercase();
                let name = lower.rsplit('/').next().unwrap_or("");
                key_names.contains(&name) && rel.matches('/').count() <= 3
            })
            .cloned()
            .collect();
        key_files.sort();
        key_files.truncate(12);

        Summary {
            name: self
                .root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "project".to_string()),
            root: self.root.display().to_string(),
            files: self.files.len(),
            chunks,
            bytes,
            languages,
            frameworks: self.frameworks(),
            key_files,
            skipped: self.skipped,
            truncated: self.truncated,
        }
    }

    /// Ranks chunks for a question (BM25 plus bonuses for matching file names and symbols).
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let mut terms = tokenize(query);
        terms.sort();
        terms.dedup();
        if terms.is_empty() || limit == 0 {
            return Vec::new();
        }

        let total_chunks: usize = self.files.values().map(|f| f.chunks.len()).sum();
        if total_chunks == 0 {
            return Vec::new();
        }
        let total_len: usize = self
            .files
            .values()
            .flat_map(|f| f.chunks.iter())
            .map(|c| c.length)
            .sum();
        let avg_len = (total_len as f32 / total_chunks as f32).max(1.0);

        let n = total_chunks as f32;
        let idf: Vec<f32> = terms
            .iter()
            .map(|term| {
                let df = self
                    .files
                    .values()
                    .flat_map(|f| f.chunks.iter())
                    .filter(|c| c.terms.contains_key(term))
                    .count() as f32;
                (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
            })
            .collect();

        let (k1, b) = (1.2_f32, 0.75_f32);
        let mut scored: Vec<(f32, &str, &Chunk)> = Vec::new();
        for (rel, file) in &self.files {
            let rel_lower = rel.to_ascii_lowercase();
            let path_bonus: f32 = terms
                .iter()
                .filter(|t| rel_lower.contains(t.as_str()))
                .count() as f32
                * 2.0;
            for chunk in &file.chunks {
                let mut score = 0.0_f32;
                for (term, weight) in terms.iter().zip(&idf) {
                    if let Some(&tf) = chunk.terms.get(term) {
                        let tf = f32::from(tf);
                        let norm = tf * (k1 + 1.0)
                            / (tf + k1 * (1.0 - b + b * chunk.length as f32 / avg_len));
                        score += weight * norm;
                    }
                }
                let symbol_bonus: f32 = file
                    .symbols
                    .iter()
                    .filter(|(line, symbol)| {
                        *line >= chunk.start_line
                            && *line <= chunk.end_line
                            && terms
                                .iter()
                                .any(|t| tokenize(symbol).iter().any(|s| s == t))
                    })
                    .count() as f32
                    * 1.5;
                if score > 0.0 {
                    score += path_bonus + symbol_bonus;
                    scored.push((score, rel.as_str(), chunk));
                }
            }
        }
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(b.1))
                .then(a.2.start_line.cmp(&b.2.start_line))
        });

        // At most two chunks per file, so one big file cannot fill the whole answer.
        let mut per_file: HashMap<&str, usize> = HashMap::new();
        let mut hits = Vec::new();
        for (_, rel, chunk) in scored {
            let used = per_file.entry(rel).or_insert(0);
            if *used >= 2 {
                continue;
            }
            *used += 1;
            hits.push(Hit {
                path: rel.to_string(),
                start_line: chunk.start_line,
                end_line: chunk.end_line,
                text: chunk.text.clone(),
            });
            if hits.len() >= limit {
                break;
            }
        }
        hits
    }

    /// Text added to a question: a short overview plus the most relevant code with line numbers.
    /// Returns the text and the "path:start-end" references that were included.
    pub fn context_for(&self, query: &str, max_chars: usize) -> (String, Vec<String>) {
        let summary = self.summary();
        let mut out = format!(
            "Project \"{}\" ({} files). Languages: {}.{}\n",
            summary.name,
            summary.files,
            summary
                .languages
                .iter()
                .take(5)
                .map(|(l, n)| format!("{l} ({n})"))
                .collect::<Vec<_>>()
                .join(", "),
            if summary.frameworks.is_empty() {
                String::new()
            } else {
                format!(" Frameworks: {}.", summary.frameworks.join(", "))
            }
        );
        if wants_overview(query) {
            out.push_str("File overview:\n");
            let mut names: Vec<&String> = self.files.keys().collect();
            names.sort();
            for rel in names.into_iter().take(60) {
                let file = &self.files[rel];
                let symbols: Vec<&str> = file
                    .symbols
                    .iter()
                    .take(4)
                    .map(|(_, s)| s.as_str())
                    .collect();
                if symbols.is_empty() {
                    out.push_str(&format!("- {rel}\n"));
                } else {
                    out.push_str(&format!("- {rel}: {}\n", symbols.join(", ")));
                }
                if out.len() > max_chars / 3 {
                    break;
                }
            }
        }

        out.push_str("Relevant code (line numbers are real):\n");
        let mut refs = Vec::new();
        for hit in self.search(query, 8) {
            let ext = hit.path.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
            let numbered: String = hit
                .text
                .lines()
                .enumerate()
                .map(|(i, line)| format!("{}: {}\n", hit.start_line + i, line))
                .collect();
            let block = format!(
                "### {}:{}-{}\n```{ext}\n{numbered}```\n",
                hit.path, hit.start_line, hit.end_line
            );
            if out.len() + block.len() > max_chars {
                break;
            }
            out.push_str(&block);
            refs.push(format!("{}:{}-{}", hit.path, hit.start_line, hit.end_line));
        }
        if refs.is_empty() {
            out.push_str("(no matching code was found for this question)\n");
        }
        (out, refs)
    }
}

fn wants_overview(query: &str) -> bool {
    let lower = query.to_ascii_lowercase();
    [
        "architecture",
        "overview",
        "structure",
        "explain the project",
        "explain this project",
        "how does this project",
        "how is this project",
        "what does this project",
        "entire project",
        "whole project",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aimitra-idx-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn sample(name: &str) -> PathBuf {
        let dir = temp_project(name);
        write(
            &dir,
            "package.json",
            r#"{"dependencies": {"react": "18", "vite": "5"}}"#,
        );
        write(
            &dir,
            "src/auth/AuthService.ts",
            "export class AuthService {\n  login(user: string, password: string) {\n    return checkPassword(user, password)\n  }\n}\n",
        );
        write(
            &dir,
            "src/db/connection.py",
            "import sqlite3\n\ndef connect_database(path):\n    return sqlite3.connect(path)\n",
        );
        write(
            &dir,
            "src/ui/Button.tsx",
            "export function Button() { return null }\n",
        );
        write(&dir, "README.md", "# Demo\nA small demo project.\n");
        // Things that must never be indexed:
        write(&dir, ".env", "API_KEY=super-secret-value\n");
        write(&dir, "config/credentials.json", "{\"token\": \"abc\"}");
        write(&dir, "node_modules/lib/index.js", "function hidden() {}\n");
        write(&dir, "target/debug/out.rs", "fn built() {}\n");
        write(&dir, ".git/config", "[core]\n");
        std::fs::write(dir.join("logo.png"), [0_u8, 159, 146, 150]).unwrap();
        std::fs::write(dir.join("data.json"), b"{\"a\":\0 1}").unwrap();
        dir
    }

    #[test]
    fn identifiers_are_split_into_searchable_parts() {
        let tokens = tokenize("AuthService connect_database HTTPServer");
        for expected in [
            "authservice",
            "auth",
            "service",
            "connect",
            "database",
            "http",
            "server",
        ] {
            assert!(
                tokens.contains(&expected.to_string()),
                "missing {expected}: {tokens:?}"
            );
        }
        assert!(!tokenize("the and how").contains(&"the".to_string()));
    }

    #[test]
    fn secrets_dependencies_and_binaries_are_not_indexed() {
        let dir = sample("secrets");
        let index = ProjectIndex::build(&dir).unwrap();
        let files: Vec<&String> = index.files.keys().collect();
        for bad in [
            ".env",
            "credentials",
            "node_modules",
            "target",
            ".git",
            "logo.png",
            "data.json",
        ] {
            assert!(
                !files.iter().any(|f| f.contains(bad)),
                "{bad} must not be indexed: {files:?}"
            );
        }
        assert!(index.files.contains_key("src/auth/AuthService.ts"));
        let hits = index.search("super secret API_KEY", 5);
        assert!(hits.iter().all(|h| !h.text.contains("super-secret-value")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_summary_names_languages_and_frameworks() {
        let dir = sample("summary");
        let summary = ProjectIndex::build(&dir).unwrap().summary();
        assert!(summary.languages.iter().any(|(l, _)| l == "TypeScript"));
        assert!(summary.languages.iter().any(|(l, _)| l == "Python"));
        assert!(summary.frameworks.contains(&"React".to_string()));
        assert!(summary.frameworks.contains(&"Vite".to_string()));
        assert!(summary.key_files.iter().any(|f| f == "README.md"));
        assert!(summary.skipped > 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn questions_find_the_right_file_and_lines() {
        let dir = sample("questions");
        let index = ProjectIndex::build(&dir).unwrap();

        let auth = index.search("where is authentication login implemented", 3);
        assert_eq!(auth[0].path, "src/auth/AuthService.ts", "{auth:?}");
        assert!(auth[0].start_line == 1 && auth[0].end_line >= 4);

        let db = index.search("find the database connection", 3);
        assert_eq!(db[0].path, "src/db/connection.py", "{db:?}");

        assert!(index.search("zzzz qqqq", 3).is_empty());
        assert!(index.search("", 3).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_context_has_real_line_numbers_and_respects_the_size_limit() {
        let dir = sample("context");
        let index = ProjectIndex::build(&dir).unwrap();
        let (context, refs) = index.context_for("how does login work", 4000);
        assert!(context.contains("### src/auth/AuthService.ts:1-"));
        assert!(context.contains("2:   login(user: string"));
        assert!(refs
            .iter()
            .any(|r| r.starts_with("src/auth/AuthService.ts:1-")));
        assert!(context.len() <= 4000 + 200);

        let (overview, _) = index.context_for("explain the architecture of this project", 6000);
        assert!(overview.contains("File overview:"));
        assert!(overview.contains("- src/auth/AuthService.ts: class AuthService"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refresh_picks_up_added_changed_and_removed_files() {
        let dir = sample("refresh");
        let mut index = ProjectIndex::build(&dir).unwrap();
        assert!(index.search("payment checkout", 3).is_empty());

        write(
            &dir,
            "src/pay/checkout.py",
            "def process_payment(card):\n    return card\n",
        );
        std::fs::remove_file(dir.join("src/ui/Button.tsx")).unwrap();
        write(
            &dir,
            "README.md",
            "# Demo\nNow with payments and a longer description here.\n",
        );
        let stats = index.refresh();
        assert_eq!(
            stats,
            RefreshStats {
                added: 1,
                changed: 1,
                removed: 1
            }
        );
        assert_eq!(
            index.search("payment checkout", 3)[0].path,
            "src/pay/checkout.py"
        );
        assert!(!index.files.contains_key("src/ui/Button.tsx"));

        assert_eq!(index.refresh(), RefreshStats::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_drive_root_or_missing_folder_is_refused() {
        assert!(ProjectIndex::build(Path::new("/")).is_err());
        assert!(ProjectIndex::build(Path::new("/definitely/not/here")).is_err());
    }

    #[test]
    fn long_files_are_split_into_overlapping_chunks() {
        let dir = temp_project("chunks");
        let body: String = (1..=100).map(|i| format!("line number {i}\n")).collect();
        write(&dir, "big.txt", &body);
        let index = ProjectIndex::build(&dir).unwrap();
        let chunks = &index.files["big.txt"].chunks;
        assert_eq!(chunks[0].start_line, 1);
        assert_eq!(chunks[0].end_line, 40);
        assert_eq!(chunks[1].start_line, 36); // 5 lines of overlap
        assert_eq!(chunks.last().unwrap().end_line, 100);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_not_followed() {
        let dir = temp_project("symlink");
        let outside = temp_project("symlink-outside");
        write(&outside, "secret.txt", "outside the project\n");
        write(&dir, "a.txt", "inside\n");
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        let index = ProjectIndex::build(&dir).unwrap();
        assert!(index.files.keys().all(|k| !k.contains("secret")));
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(outside);
    }
}
