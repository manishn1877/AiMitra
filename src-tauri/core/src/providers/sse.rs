//! Byte-level line splitting for SSE / NDJSON streams.

/// Accumulates raw bytes and yields complete lines. Working on bytes (not text) means a
/// multi-byte character split across two network chunks is never corrupted.
#[derive(Default)]
pub struct LineBuffer {
    buf: Vec<u8>,
}

impl LineBuffer {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(bytes);
        let mut lines = Vec::new();
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let raw: Vec<u8> = self.buf.drain(..=pos).collect();
            lines.push(decode(&raw));
        }
        lines
    }

    /// Whatever is left when the stream ends without a trailing newline.
    pub fn finish(&mut self) -> Option<String> {
        if self.buf.is_empty() {
            return None;
        }
        let raw = std::mem::take(&mut self.buf);
        Some(decode(&raw))
    }
}

fn decode(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw)
        .trim_end_matches(['\n', '\r'])
        .to_string()
}

/// The payload of an SSE `data:` line (`None` for comments, `event:` lines, blanks, empty data).
pub fn sse_data(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("data:")?;
    let rest = rest.strip_prefix(' ').unwrap_or(rest).trim_end();
    if rest.is_empty() {
        None
    } else {
        Some(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines_and_keeps_partial() {
        let mut b = LineBuffer::default();
        assert_eq!(b.push(b"data: a\r\ndata: b"), vec!["data: a"]);
        assert_eq!(b.push(b"\n\n"), vec!["data: b", ""]);
        assert_eq!(b.finish(), None);
        b.push(b"tail");
        assert_eq!(b.finish().as_deref(), Some("tail"));
    }

    #[test]
    fn multibyte_char_split_across_chunks() {
        let text = "data: h\u{e9}llo \u{2713}\n";
        let bytes = text.as_bytes();
        // split in the middle of both multi-byte characters, one byte at a time
        let mut b = LineBuffer::default();
        let mut out = vec![];
        for byte in bytes {
            out.extend(b.push(&[*byte]));
        }
        assert_eq!(out, vec!["data: h\u{e9}llo \u{2713}"]);
    }

    #[test]
    fn sse_data_cases() {
        assert_eq!(sse_data("data: {\"a\":1}"), Some("{\"a\":1}"));
        assert_eq!(sse_data("data:{\"a\":1}"), Some("{\"a\":1}"));
        assert_eq!(sse_data(": keep-alive"), None);
        assert_eq!(sse_data("event: ping"), None);
        assert_eq!(sse_data("data:"), None);
    }
}
