//! File loaders. Pure Rust, defensive: size limits, no symlinks, binary sniffing, zip-bomb limits.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

pub const DEFAULT_MAX_BYTES: u64 = 25 * 1024 * 1024;
/// Maximum decompressed size of `word/document.xml` (zip-bomb guard).
pub const MAX_DOCX_XML_BYTES: u64 = 50 * 1024 * 1024;
const CSV_ROWS_PER_PAGE: usize = 40;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// 1-based page number (PDF only).
    pub number: Option<u32>,
    /// Human label such as "rows 1-40" (CSV).
    pub label: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedDoc {
    pub title: String,
    /// text | markdown | csv | json | code | html | docx | pptx | xlsx | pdf
    pub kind: String,
    pub mime: String,
    pub pages: Vec<Page>,
    pub bytes: u64,
    pub sha256: String,
}

const CODE_EXTS: &[&str] = &[
    "rs",
    "py",
    "js",
    "jsx",
    "ts",
    "tsx",
    "mjs",
    "cjs",
    "go",
    "java",
    "kt",
    "swift",
    "c",
    "h",
    "cc",
    "cpp",
    "hpp",
    "cs",
    "rb",
    "php",
    "sh",
    "bash",
    "zsh",
    "ps1",
    "bat",
    "sql",
    "html",
    "htm",
    "css",
    "scss",
    "less",
    "vue",
    "svelte",
    "toml",
    "yaml",
    "yml",
    "ini",
    "cfg",
    "xml",
    "lua",
    "r",
    "scala",
    "dart",
    "ex",
    "exs",
    "hs",
    "pl",
    "tf",
    "gradle",
    "proto",
    "graphql",
    "dockerfile",
    "makefile",
    "cmake",
    "jsonl",
    "ndjson",
];
const TEXT_EXTS: &[&str] = &["txt", "log", "text", "rst", "adoc", "org", "tex"];
const BINARY_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "exe", "dll", "so", "dylib", "bin", "zip",
    "gz", "tar", "7z", "rar", "mp3", "mp4", "mov", "avi", "mkv", "wav", "flac", "ttf", "otf",
    "woff", "woff2", "class", "jar", "o", "a", "iso", "gguf",
];

/// Whether folder indexing should even try this file (by extension). Single files the user picks
/// themselves are still tried with any extension.
pub fn is_indexable(name: &str) -> bool {
    let lower = name.to_lowercase();
    let Some((_, ext)) = lower.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext,
        "pdf"
            | "docx"
            | "pptx"
            | "xlsx"
            | "csv"
            | "tsv"
            | "json"
            | "md"
            | "markdown"
            | "mdx"
            | "html"
            | "htm"
            | "xhtml"
    ) || TEXT_EXTS.contains(&ext)
        || CODE_EXTS.contains(&ext)
}

pub fn load(path: &Path) -> Result<LoadedDoc> {
    load_with(path, DEFAULT_MAX_BYTES)
}

/// Loads a file. Symlinks are refused outright (they could point outside what the user chose).
pub fn load_with(path: &Path, max_bytes: u64) -> Result<LoadedDoc> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::NotFound(path.display().to_string())
        } else {
            Error::Io(e.to_string())
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(Error::Invalid("symbolic links are not followed".into()));
    }
    if !meta.is_file() {
        return Err(Error::Invalid("not a regular file".into()));
    }
    if meta.len() > max_bytes {
        return Err(Error::Invalid(format!(
            "file is too large ({} MB, limit {} MB)",
            meta.len() / 1_048_576,
            max_bytes / 1_048_576
        )));
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)?
        .take(max_bytes + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > max_bytes {
        return Err(Error::Invalid(
            "file grew beyond the size limit while reading".into(),
        ));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".into());
    load_bytes(&name, &data)
}

pub fn load_bytes(name: &str, data: &[u8]) -> Result<LoadedDoc> {
    let lower = name.to_lowercase();
    let ext = lower
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or(lower.as_str());
    let (kind, mime, pages) = match ext {
        "pdf" => ("pdf", "application/pdf", pdf_pages(data)?),
        "pptx" => (
            "pptx",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            super::office::pptx_pages(data)?,
        ),
        "xlsx" => (
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            super::office::xlsx_pages(data)?,
        ),
        "html" | "htm" | "xhtml" => (
            "html",
            "text/html",
            vec![page(crate::netguard::html_to_text(&decode_text(data)?))],
        ),
        "doc" | "xls" | "ppt" => {
            return Err(Error::Invalid(format!(
                "old Office files (.{ext}) are not supported; save a copy as .{}x and add that",
                ext
            )));
        }
        "docx" => (
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            docx_pages(data, MAX_DOCX_XML_BYTES)?,
        ),
        "csv" => ("csv", "text/csv", csv_pages(&decode_text(data)?, b',')),
        "tsv" => (
            "csv",
            "text/tab-separated-values",
            csv_pages(&decode_text(data)?, b'\t'),
        ),
        "json" => (
            "json",
            "application/json",
            vec![page(json_text(&decode_text(data)?))],
        ),
        "md" | "markdown" | "mdx" => ("markdown", "text/markdown", vec![page(decode_text(data)?)]),
        e if TEXT_EXTS.contains(&e) => ("text", "text/plain", vec![page(decode_text(data)?)]),
        e if CODE_EXTS.contains(&e) => ("code", "text/plain", vec![page(decode_text(data)?)]),
        e if BINARY_EXTS.contains(&e) => {
            return Err(Error::Invalid(format!("unsupported file type: .{e}")));
        }
        _ => ("text", "text/plain", vec![page(decode_text(data)?)]),
    };
    let pages: Vec<Page> = pages
        .into_iter()
        .filter(|p| !p.text.trim().is_empty())
        .collect();
    if pages.is_empty() {
        return Err(Error::Invalid("the file contains no readable text".into()));
    }
    Ok(LoadedDoc {
        title: name.to_string(),
        kind: kind.into(),
        mime: mime.into(),
        pages,
        bytes: data.len() as u64,
        sha256: hex::encode(Sha256::digest(data)),
    })
}

fn page(text: String) -> Page {
    Page {
        number: None,
        label: None,
        text,
    }
}

/// Decodes text: UTF-8 (BOM stripped), UTF-16 with BOM, else Latin-1. Refuses binary (NUL bytes).
pub fn decode_text(data: &[u8]) -> Result<String> {
    if data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]) {
        let le = data[0] == 0xFF;
        let units: Vec<u16> = data[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes(*c)
                } else {
                    u16::from_be_bytes(*c)
                }
            })
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    if data.iter().take(8192).any(|b| *b == 0) {
        return Err(Error::Invalid(
            "this looks like a binary file, not text".into(),
        ));
    }
    let body = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
    Ok(match std::str::from_utf8(body) {
        Ok(s) => s.to_string(),
        Err(_) => body.iter().map(|&b| b as char).collect(),
    })
}

fn json_text(raw: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_else(|_| raw.to_string()),
        Err(_) => raw.to_string(),
    }
}

// ---------------------------------------------------------------- CSV

pub(crate) fn parse_csv(text: &str, delim: u8) -> Vec<Vec<String>> {
    let delim = delim as char;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
        } else if c == delim {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            if !(row.len() == 1 && row[0].is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
            any = false;
        } else {
            field.push(c);
        }
    }
    if any || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn csv_pages(text: &str, delim: u8) -> Vec<Page> {
    let rows = parse_csv(text, delim);
    let Some((header, body)) = rows.split_first() else {
        return vec![];
    };
    let header: Vec<String> = header.iter().map(|h| h.trim().to_string()).collect();
    if body.is_empty() {
        return vec![Page {
            number: None,
            label: Some("header".into()),
            text: format!("Columns: {}", header.join(", ")),
        }];
    }
    let mut pages = Vec::new();
    for (pi, group) in body.chunks(CSV_ROWS_PER_PAGE).enumerate() {
        let first = pi * CSV_ROWS_PER_PAGE + 1;
        let last = first + group.len() - 1;
        let mut out = String::new();
        if pi == 0 {
            out.push_str(&format!("Columns: {}\n", header.join(", ")));
        }
        for (i, r) in group.iter().enumerate() {
            let cells: Vec<String> = r
                .iter()
                .enumerate()
                .filter(|(_, v)| !v.trim().is_empty())
                .map(|(ci, v)| {
                    let h = header
                        .get(ci)
                        .map(|s| s.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("col");
                    format!("{h}: {}", v.trim())
                })
                .collect();
            out.push_str(&format!("Row {}: {}\n", first + i, cells.join("; ")));
        }
        pages.push(Page {
            number: None,
            label: Some(format!("rows {first}-{last}")),
            text: out,
        });
    }
    pages
}

// ---------------------------------------------------------------- DOCX

pub(crate) fn docx_pages(data: &[u8], max_xml: u64) -> Result<Vec<Page>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(data))
        .map_err(|_| Error::Invalid("not a valid .docx file".into()))?;
    if archive.len() > 10_000 {
        return Err(Error::Invalid("docx archive has too many entries".into()));
    }
    for i in 0..archive.len() {
        let f = archive
            .by_index(i)
            .map_err(|e| Error::Invalid(format!("bad docx: {e}")))?;
        if f.enclosed_name().is_none() {
            return Err(Error::Invalid("docx contains an unsafe path".into()));
        }
    }
    let mut xml = String::new();
    {
        let entry = archive
            .by_name("word/document.xml")
            .map_err(|_| Error::Invalid("docx has no word/document.xml".into()))?;
        let mut limited = entry.take(max_xml + 1);
        limited
            .read_to_string(&mut xml)
            .map_err(|_| Error::Invalid("could not read document.xml".into()))?;
        if xml.len() as u64 > max_xml {
            return Err(Error::Invalid(
                "docx content is too large after decompression".into(),
            ));
        }
    }
    Ok(vec![page(docx_xml_to_text(&xml)?)])
}

fn docx_xml_to_text(xml: &str) -> Result<String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut out = String::new();
    let mut para = String::new();
    let mut heading: Option<usize> = None;
    let mut in_t = false;
    let mut tbl_depth = 0usize;
    let mut cell = String::new();
    let mut row: Vec<String> = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"p" => {
                    para.clear();
                    heading = None;
                }
                b"t" => in_t = true,
                b"tbl" => tbl_depth += 1,
                b"tr" => row.clear(),
                b"tc" => cell.clear(),
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"tab" => para.push('\t'),
                b"br" | b"cr" => para.push('\n'),
                b"pStyle" => {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"val" {
                            let v = String::from_utf8_lossy(&a.value).to_string();
                            if let Some(n) = v.strip_prefix("Heading") {
                                heading = n
                                    .trim()
                                    .parse::<usize>()
                                    .ok()
                                    .map(|n| n.clamp(1, 6))
                                    .or(Some(1));
                            } else if v == "Title" {
                                heading = Some(1);
                            }
                        }
                    }
                }
                _ => {}
            },
            Ok(e @ (Event::Text(_) | Event::GeneralRef(_))) => {
                if in_t {
                    para.push_str(&crate::rag::office::event_text(&e)?.unwrap_or_default());
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"p" => {
                    let text = para.trim_end().to_string();
                    if tbl_depth > 0 {
                        if !cell.is_empty() && !text.is_empty() {
                            cell.push(' ');
                        }
                        cell.push_str(&text);
                    } else {
                        if let Some(h) = heading {
                            if !text.is_empty() {
                                out.push_str(&"#".repeat(h));
                                out.push(' ');
                            }
                        }
                        out.push_str(&text);
                        out.push_str("\n\n");
                    }
                    para.clear();
                }
                b"tc" => row.push(std::mem::take(&mut cell)),
                b"tr" => {
                    out.push_str(&row.join(" | "));
                    out.push('\n');
                    row.clear();
                }
                b"tbl" => {
                    tbl_depth = tbl_depth.saturating_sub(1);
                    if tbl_depth == 0 {
                        out.push('\n');
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::Invalid(format!("could not parse docx XML: {e}"))),
            _ => {}
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- PDF

fn pdf_pages(data: &[u8]) -> Result<Vec<Page>> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pdf_extract::extract_text_from_mem_by_pages(data)
    }));
    match result {
        Err(_) => Err(Error::Invalid(
            "could not parse this PDF (the parser crashed on it)".into(),
        )),
        Ok(Err(e)) => {
            let m = e.to_string();
            let l = m.to_lowercase();
            if l.contains("encrypt") || l.contains("password") {
                Err(Error::Invalid(
                    "this PDF is encrypted or password protected".into(),
                ))
            } else {
                Err(Error::Invalid(format!("could not read this PDF: {m}")))
            }
        }
        Ok(Ok(pages)) => {
            let pages: Vec<Page> = pages
                .into_iter()
                .enumerate()
                .map(|(i, t)| Page {
                    number: Some(i as u32 + 1),
                    label: None,
                    text: t,
                })
                .filter(|p| !p.text.trim().is_empty())
                .collect();
            if pages.is_empty() {
                Err(Error::Invalid(
                    "no text found in this PDF; it may be a scan (image-only). OCR is not supported".into(),
                ))
            } else {
                Ok(pages)
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use std::io::Write;

    pub fn docx(body_xml: &str) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            z.start_file("[Content_Types].xml", o).unwrap();
            z.write_all(b"<Types/>").unwrap();
            z.start_file("word/document.xml", o).unwrap();
            let xml = format!(
                r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body_xml}</w:body></w:document>"#
            );
            z.write_all(xml.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    /// Minimal one-page-per-string PDF using the built-in Helvetica font.
    pub fn pdf(pages: &[&str]) -> Vec<u8> {
        let mut objs: Vec<String> = Vec::new();
        let n = pages.len();
        objs.push("<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
        objs.push(format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            n
        ));
        objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
        for (i, text) in pages.iter().enumerate() {
            let content_id = 5 + i * 2;
            objs.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content_id} 0 R /Resources << /Font << /F1 3 0 R >> >> >>"
            ));
            let stream = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
            objs.push(format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                stream.len(),
                stream
            ));
        }
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes(),
        );
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                objs.len() + 1,
                xref
            )
            .as_bytes(),
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_md_code_and_unknown_ext() {
        assert_eq!(load_bytes("a.txt", b"hello").unwrap().kind, "text");
        assert_eq!(load_bytes("a.md", b"# T\nx").unwrap().kind, "markdown");
        assert_eq!(load_bytes("main.rs", b"fn main(){}").unwrap().kind, "code");
        assert_eq!(
            load_bytes("weird.xyz", b"plain words").unwrap().kind,
            "text"
        );
    }

    #[test]
    fn decoding_bom_utf16_latin1_and_binary() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFhi").unwrap(), "hi");
        assert_eq!(decode_text(b"caf\xE9").unwrap(), "café");
        let utf16: Vec<u8> = [0xFFu8, 0xFE]
            .iter()
            .copied()
            .chain("hé".encode_utf16().flat_map(|u| u.to_le_bytes()))
            .collect();
        assert_eq!(decode_text(&utf16).unwrap(), "hé");
        assert!(decode_text(b"ab\0cd").is_err());
        assert!(load_bytes("pic.png", b"x").is_err());
        assert!(load_bytes("empty.txt", b"  \n").is_err());
    }

    #[test]
    fn csv_quotes_and_row_ranges() {
        let rows = parse_csv("a,b\n\"x,1\",\"say \"\"hi\"\"\"\r\n\n3,4", b',');
        assert_eq!(
            rows,
            vec![vec!["a", "b"], vec!["x,1", "say \"hi\""], vec!["3", "4"]]
        );
        let mut big = String::from("name,age\n");
        for i in 0..100 {
            big.push_str(&format!("p{i},{i}\n"));
        }
        let d = load_bytes("people.csv", big.as_bytes()).unwrap();
        assert_eq!(d.pages.len(), 3);
        assert_eq!(d.pages[0].label.as_deref(), Some("rows 1-40"));
        assert_eq!(d.pages[2].label.as_deref(), Some("rows 81-100"));
        assert!(d.pages[0].text.contains("Row 1: name: p0; age: 0"));
    }

    #[test]
    fn json_is_pretty_printed_and_invalid_json_kept() {
        let d = load_bytes("a.json", br#"{"a":[1,2]}"#).unwrap();
        assert!(d.pages[0].text.contains("\n  \"a\""));
        assert!(load_bytes("bad.json", b"{not json").is_ok());
    }

    #[test]
    fn docx_paragraphs_headings_tables() {
        let body = r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Intro</w:t></w:r></w:p>
            <w:p><w:r><w:t>Fish &amp; chips</w:t></w:r><w:r><w:tab/><w:t>tabbed</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let d = load_bytes("x.docx", &fixtures::docx(body)).unwrap();
        let t = &d.pages[0].text;
        assert!(t.contains("# Intro"), "{t}");
        assert!(t.contains("Fish & chips\ttabbed"), "{t}");
        assert!(t.contains("A1 | B1"), "{t}");
        assert_eq!(d.kind, "docx");
    }

    #[test]
    fn docx_rejects_garbage_missing_entry_and_bombs() {
        assert!(load_bytes("x.docx", b"not a zip").is_err());
        let d = fixtures::docx("<w:p><w:r><w:t>hello</w:t></w:r></w:p>");
        assert!(
            docx_pages(&d, 10).is_err(),
            "decompression limit must trigger"
        );
        assert!(docx_pages(&d, 10_000).is_ok());
    }

    #[test]
    fn pdf_text_extraction_by_page() {
        let pdf = fixtures::pdf(&["First page about alpaca", "Second page about zebra"]);
        match load_bytes("t.pdf", &pdf) {
            Ok(d) => {
                assert_eq!(d.kind, "pdf");
                assert!(
                    d.pages
                        .iter()
                        .any(|p| p.number == Some(1) && p.text.contains("alpaca")),
                    "{:?}",
                    d.pages
                );
                assert!(d
                    .pages
                    .iter()
                    .any(|p| p.number == Some(2) && p.text.contains("zebra")));
            }
            Err(e) => panic!("hand-built PDF should be readable: {e}"),
        }
    }

    #[test]
    fn pdf_garbage_and_blank_fail_cleanly() {
        assert!(load_bytes("bad.pdf", b"%PDF-1.4 garbage").is_err());
        assert!(load_bytes("bad.pdf", b"").is_err());
        let blank = fixtures::pdf(&[""]);
        assert!(load_bytes("blank.pdf", &blank).is_err());
    }

    #[test]
    fn office_and_html_files_load_with_kinds_and_metadata() {
        let d = load_bytes(
            "deck.pptx",
            &super::super::office::fixtures::pptx(&["Hello|World"], &[]),
        )
        .unwrap();
        assert_eq!(
            (d.kind.as_str(), d.pages[0].label.as_deref()),
            ("pptx", Some("slide 1"))
        );
        let x = load_bytes("book.XLSX", &super::super::office::fixtures::xlsx()).unwrap();
        assert_eq!((x.kind.as_str(), x.pages.len()), ("xlsx", 2));
        let h = load_bytes("page.html", b"<html><head><style>p{}</style><script>alert(1)</script></head><body><h1>Title</h1><p>Body text</p></body></html>").unwrap();
        assert_eq!(h.kind, "html");
        let t = &h.pages[0].text;
        assert!(
            t.contains("Title")
                && t.contains("Body text")
                && !t.contains("alert")
                && !t.contains("<p>"),
            "{t}"
        );
    }

    #[test]
    fn old_office_formats_explain_what_to_do() {
        for n in ["a.doc", "a.xls", "a.ppt"] {
            let e = load_bytes(n, b"\xD0\xCF\x11\xE0").unwrap_err().to_string();
            assert!(
                e.contains("not supported") && e.contains("save a copy"),
                "{e}"
            );
        }
    }

    #[test]
    fn file_limits_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.txt");
        std::fs::write(&p, vec![b'a'; 2000]).unwrap();
        assert!(load_with(&p, 1000).is_err());
        assert!(load_with(&p, 5000).is_ok());
        assert!(matches!(
            load(&dir.path().join("nope.txt")),
            Err(Error::NotFound(_))
        ));
        assert!(load(dir.path()).is_err());
        #[cfg(unix)]
        {
            let link = dir.path().join("link.txt");
            std::os::unix::fs::symlink(&p, &link).unwrap();
            assert!(load(&link).is_err());
        }
    }
}
