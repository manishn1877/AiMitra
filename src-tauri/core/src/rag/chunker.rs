//! Recursive character splitter (separators: paragraph, line, sentence, word, char).
//! All sizes and offsets are in `char`s, so UTF-8 is never cut in the middle.

use super::loaders::Page;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChunkOptions {
    pub size: usize,
    pub overlap: usize,
}

impl Default for ChunkOptions {
    fn default() -> Self {
        ChunkOptions {
            size: 1000,
            overlap: 150,
        }
    }
}

impl ChunkOptions {
    /// size >= 20; overlap is clamped to at most half the size (always < size).
    pub fn normalized(self) -> Self {
        let size = self.size.max(20);
        ChunkOptions {
            size,
            overlap: self.overlap.min(size / 2),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chunk {
    pub text: String,
    pub page: Option<u32>,
    /// Char offset of the chunk inside its page text.
    pub start_offset: usize,
    /// Markdown/docx heading breadcrumb ("A > B") or the page label (e.g. "rows 1-40").
    pub heading: Option<String>,
}

const SEPARATORS: &[&str] = &["\n\n", "\n", ". ", " ", ""];

fn pieces(text: &str, start: usize, seps: &[&str], size: usize, out: &mut Vec<(usize, String)>) {
    let len = text.chars().count();
    if len == 0 {
        return;
    }
    if len <= size {
        out.push((start, text.to_string()));
        return;
    }
    let mut idx = 0;
    while idx < seps.len() && !seps[idx].is_empty() && !text.contains(seps[idx]) {
        idx += 1;
    }
    if idx >= seps.len() || seps[idx].is_empty() {
        let chars: Vec<char> = text.chars().collect();
        for (i, c) in chars.chunks(size).enumerate() {
            out.push((start + i * size, c.iter().collect()));
        }
        return;
    }
    let mut off = start;
    for seg in text.split_inclusive(seps[idx]) {
        let l = seg.chars().count();
        if l <= size {
            out.push((off, seg.to_string()));
        } else {
            pieces(seg, off, &seps[idx + 1..], size, out);
        }
        off += l;
    }
}

fn emit(cur: &[(usize, String, usize)], out: &mut Vec<(usize, String)>) {
    let Some(first) = cur.first() else { return };
    let joined: String = cur.iter().map(|p| p.1.as_str()).collect();
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        return;
    }
    let lead = joined.chars().take_while(|c| c.is_whitespace()).count();
    out.push((first.0 + lead, trimmed.to_string()));
}

/// Splits text into chunks of at most `size` chars with up to `overlap` chars repeated between
/// neighbours. Returns `(char_offset, text)`.
pub fn split_text(text: &str, opts: ChunkOptions) -> Vec<(usize, String)> {
    let ChunkOptions { size, overlap } = opts.normalized();
    let mut ps = Vec::new();
    pieces(text, 0, SEPARATORS, size, &mut ps);
    let mut chunks = Vec::new();
    let mut cur: Vec<(usize, String, usize)> = Vec::new();
    let mut cur_len = 0usize;
    for (off, t) in ps {
        let l = t.chars().count();
        if cur_len + l > size && !cur.is_empty() {
            emit(&cur, &mut chunks);
            let mut keep: Vec<(usize, String, usize)> = Vec::new();
            let mut kl = 0;
            for p in cur.iter().rev() {
                if kl + p.2 > overlap {
                    break;
                }
                kl += p.2;
                keep.push(p.clone());
            }
            keep.reverse();
            while !keep.is_empty() && kl + l > size {
                kl -= keep.remove(0).2;
            }
            cur = keep;
            cur_len = kl;
        }
        cur.push((off, t, l));
        cur_len += l;
    }
    emit(&cur, &mut chunks);
    chunks
}

struct Heading {
    offset: usize,
    level: usize,
    title: String,
}

fn heading_index(text: &str) -> Vec<Heading> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        let l = line.trim_end();
        if l.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            let hashes = l.chars().take_while(|c| *c == '#').count();
            if (1..=6).contains(&hashes) && l.chars().nth(hashes) == Some(' ') {
                let title = l[hashes..].trim().to_string();
                if !title.is_empty() {
                    out.push(Heading {
                        offset,
                        level: hashes,
                        title,
                    });
                }
            }
        }
        offset += line.chars().count();
    }
    out
}

fn breadcrumb(headings: &[Heading], at: usize) -> Option<String> {
    let mut stack: Vec<&Heading> = Vec::new();
    for h in headings.iter().take_while(|h| h.offset <= at) {
        while stack.last().is_some_and(|s| s.level >= h.level) {
            stack.pop();
        }
        stack.push(h);
    }
    if stack.is_empty() {
        None
    } else {
        Some(
            stack
                .iter()
                .map(|h| h.title.as_str())
                .collect::<Vec<_>>()
                .join(" > "),
        )
    }
}

/// Chunks every page. With `headings` (markdown/docx) each chunk gets a heading breadcrumb;
/// otherwise the page label (for example CSV "rows 1-40") is used.
pub fn chunk_pages(pages: &[Page], opts: ChunkOptions, headings: bool) -> Vec<Chunk> {
    let mut out = Vec::new();
    for p in pages {
        let idx = if headings {
            heading_index(&p.text)
        } else {
            Vec::new()
        };
        for (off, text) in split_text(&p.text, opts) {
            let heading = if headings {
                breadcrumb(&idx, off)
            } else {
                p.label.clone()
            };
            out.push(Chunk {
                text,
                page: p.number,
                start_offset: off,
                heading,
            });
        }
    }
    out
}

/// Text given to an embedding model: the title header makes chunks self-describing.
pub fn embed_text(title: &str, chunk_text: &str) -> String {
    format!("<document_metadata>\nsourceDocument: {title}\n</document_metadata>\n\n{chunk_text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(size: usize, overlap: usize) -> ChunkOptions {
        ChunkOptions { size, overlap }
    }

    #[test]
    fn short_text_is_one_chunk() {
        assert_eq!(
            split_text("hello world", opts(100, 10)),
            vec![(0, "hello world".to_string())]
        );
        assert!(split_text("   \n ", opts(100, 10)).is_empty());
    }

    #[test]
    fn chunks_respect_size_and_cover_text() {
        let text: String = (0..200).map(|i| format!("word{i} ")).collect();
        let chunks = split_text(&text, opts(100, 20));
        assert!(chunks.len() > 5);
        for (off, c) in &chunks {
            assert!(
                c.chars().count() <= 100,
                "chunk too long: {}",
                c.chars().count()
            );
            let src: String = text.chars().skip(*off).take(c.chars().count()).collect();
            assert_eq!(&src, c, "offset must point at the chunk text");
        }
        let all: String = chunks
            .iter()
            .map(|c| c.1.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(all.contains("word0") && all.contains("word199"));
    }

    #[test]
    fn neighbours_overlap() {
        let text: String = (0..120).map(|i| format!("w{i} ")).collect();
        let chunks = split_text(&text, opts(80, 30));
        let a = &chunks[0].1;
        let b = &chunks[1].1;
        let last_word = a.split_whitespace().last().unwrap();
        assert!(
            b.contains(last_word),
            "second chunk should repeat the end of the first"
        );
        assert!(chunks[1].0 < chunks[0].0 + a.chars().count());
    }

    #[test]
    fn paragraphs_are_kept_together_when_possible() {
        let text = format!("{}\n\n{}", "a".repeat(60), "b".repeat(60));
        let chunks = split_text(&text, opts(80, 0));
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].1.chars().all(|c| c == 'a'));
    }

    #[test]
    fn long_unbroken_text_hard_splits_on_char_boundaries() {
        let text = "é".repeat(250) + &"日本語".repeat(40);
        let chunks = split_text(&text, opts(100, 10));
        assert!(chunks.iter().all(|c| c.1.chars().count() <= 100));
        assert!(chunks.len() >= 3);
    }

    #[test]
    fn options_are_normalized() {
        let n = opts(10, 500).normalized();
        assert_eq!(n.size, 20);
        assert!(n.overlap < n.size);
        // degenerate options still terminate
        let chunks = split_text(&"x ".repeat(500), opts(5, 5));
        assert!(!chunks.is_empty());
    }

    #[test]
    fn markdown_breadcrumbs_and_code_fences() {
        let md = "# Guide\n\nintro text\n\n## Install\n\nrun the installer here\n\n```\n# not a heading\n```\n\n## Usage\n\nuse it well";
        let page = Page {
            number: None,
            label: None,
            text: md.into(),
        };
        let chunks = chunk_pages(&[page], opts(40, 0), true);
        let find = |needle: &str| chunks.iter().find(|c| c.text.contains(needle)).unwrap();
        assert_eq!(find("intro text").heading.as_deref(), Some("Guide"));
        assert_eq!(
            find("installer").heading.as_deref(),
            Some("Guide > Install")
        );
        assert_eq!(
            find("use it well").heading.as_deref(),
            Some("Guide > Usage")
        );
        assert!(!chunks.iter().any(|c| c
            .heading
            .as_deref()
            .is_some_and(|h| h.contains("not a heading"))));
    }

    #[test]
    fn page_numbers_and_labels_survive() {
        let pages = vec![
            Page {
                number: Some(3),
                label: None,
                text: "page three text".into(),
            },
            Page {
                number: None,
                label: Some("rows 1-40".into()),
                text: "row text".into(),
            },
        ];
        let c = chunk_pages(&pages, opts(100, 0), false);
        assert_eq!(c[0].page, Some(3));
        assert_eq!(c[1].heading.as_deref(), Some("rows 1-40"));
        assert!(embed_text("Doc", "body").starts_with("<document_metadata>\nsourceDocument: Doc"));
    }
}
