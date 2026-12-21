//! User-tunable retrieval settings, with safe ranges. Stored as JSON under the `rag` setting.

use serde::{Deserialize, Serialize};

use super::chunker::ChunkOptions;

/// Folders that are skipped when indexing a directory, in addition to any hidden folder.
pub const DEFAULT_IGNORED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "venv",
    "env",
    "__pycache__",
    "vendor",
    "coverage",
    "site-packages",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RagSettings {
    pub chunk_size: usize,
    pub chunk_overlap: usize,
    /// Passages added to each prompt.
    pub top_k: usize,
    /// Minimum cosine similarity for meaning-based matches (only used with an embedding model).
    pub min_score: f32,
    pub max_file_mb: u64,
    /// Extra folder names to skip when indexing a directory.
    pub ignored_dirs: Vec<String>,
}

impl Default for RagSettings {
    fn default() -> Self {
        RagSettings {
            chunk_size: 1000,
            chunk_overlap: 150,
            top_k: 6,
            min_score: 0.25,
            max_file_mb: 25,
            ignored_dirs: Vec::new(),
        }
    }
}

impl RagSettings {
    /// Clamps every value into a range that cannot break indexing or flood the prompt.
    pub fn normalized(mut self) -> Self {
        self.chunk_size = self.chunk_size.clamp(200, 4000);
        self.chunk_overlap = self.chunk_overlap.min(self.chunk_size / 2);
        self.top_k = self.top_k.clamp(1, 20);
        self.min_score = if self.min_score.is_finite() {
            self.min_score.clamp(0.0, 0.95)
        } else {
            0.25
        };
        self.max_file_mb = self.max_file_mb.clamp(1, 200);
        self.ignored_dirs = self
            .ignored_dirs
            .iter()
            .map(|d| d.trim().trim_matches(['/', '\\']).to_string())
            .filter(|d| !d.is_empty() && d.len() <= 100 && !d.contains(['/', '\\']))
            .take(50)
            .collect();
        self
    }

    pub fn chunk(&self) -> ChunkOptions {
        ChunkOptions {
            size: self.chunk_size,
            overlap: self.chunk_overlap,
        }
        .normalized()
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_file_mb * 1024 * 1024
    }

    pub fn is_ignored_dir(&self, name: &str) -> bool {
        name.starts_with('.')
            || DEFAULT_IGNORED_DIRS.contains(&name)
            || self.ignored_dirs.iter().any(|d| d == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_range_values_are_clamped() {
        let s = RagSettings {
            chunk_size: 5,
            chunk_overlap: 999,
            top_k: 0,
            min_score: f32::NAN,
            max_file_mb: 0,
            ignored_dirs: vec![" a/ ".into(), "b/c".into(), "".into(), ".".into()],
        }
        .normalized();
        assert_eq!(
            (s.chunk_size, s.chunk_overlap, s.top_k, s.max_file_mb),
            (200, 100, 1, 1)
        );
        assert_eq!(s.min_score, 0.25);
        assert_eq!(s.ignored_dirs, vec!["a".to_string(), ".".to_string()]);
        let big = RagSettings {
            chunk_size: 99_999,
            top_k: 500,
            min_score: 7.0,
            max_file_mb: 9999,
            ..Default::default()
        }
        .normalized();
        assert_eq!(
            (big.chunk_size, big.top_k, big.max_file_mb),
            (4000, 20, 200)
        );
        assert!(big.min_score <= 0.95);
    }

    #[test]
    fn partial_json_fills_defaults_and_dirs_are_matched_exactly() {
        let s: RagSettings =
            serde_json::from_str(r#"{"topK": 3, "ignoredDirs": ["secrets"]}"#).unwrap();
        assert_eq!((s.top_k, s.chunk_size), (3, 1000));
        assert!(
            s.is_ignored_dir("node_modules")
                && s.is_ignored_dir(".git")
                && s.is_ignored_dir("secrets")
        );
        assert!(!s.is_ignored_dir("src") && !s.is_ignored_dir("secrets2"));
    }
}
