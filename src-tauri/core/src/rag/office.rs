//! PowerPoint (.pptx) and Excel (.xlsx) text extraction. Both are zip archives of XML; only the
//! parts that hold text are read, every entry is size-limited, and nothing is executed.
//! Macros, embedded objects and images are ignored.

use std::io::Read;

use quick_xml::events::Event;

use super::loaders::Page;
use crate::{Error, Result};

/// Most entries an Office archive may contain.
const MAX_ENTRIES: usize = 10_000;
/// Most decompressed bytes read from any single XML part.
pub const MAX_PART_BYTES: u64 = 50 * 1024 * 1024;
/// Most slides / sheets / rows we will read, so a hostile file cannot make indexing run forever.
const MAX_SLIDES: usize = 2_000;
const MAX_SHEETS: usize = 100;
const MAX_ROWS_PER_SHEET: usize = 50_000;
const ROWS_PER_PAGE: usize = 40;

type Archive<'a> = zip::ZipArchive<std::io::Cursor<&'a [u8]>>;

fn open<'a>(data: &'a [u8], what: &str) -> Result<Archive<'a>> {
    let mut a = zip::ZipArchive::new(std::io::Cursor::new(data))
        .map_err(|_| Error::Invalid(format!("not a valid {what} file")))?;
    if a.len() > MAX_ENTRIES {
        return Err(Error::Invalid(format!(
            "{what} archive has too many entries"
        )));
    }
    for i in 0..a.len() {
        let f = a
            .by_index(i)
            .map_err(|e| Error::Invalid(format!("bad {what}: {e}")))?;
        if f.enclosed_name().is_none() {
            return Err(Error::Invalid(format!("{what} contains an unsafe path")));
        }
    }
    Ok(a)
}

fn read_part(a: &mut Archive<'_>, name: &str, max: u64) -> Result<Option<String>> {
    let Ok(entry) = a.by_name(name) else {
        return Ok(None);
    };
    let mut s = String::new();
    entry
        .take(max + 1)
        .read_to_string(&mut s)
        .map_err(|_| Error::Invalid(format!("could not read {name}")))?;
    if s.len() as u64 > max {
        return Err(Error::Invalid(
            "the file is too large after decompression".into(),
        ));
    }
    Ok(Some(s))
}

/// Entries named `<prefix><number>.xml`, ordered by that number.
fn numbered(a: &Archive<'_>, prefix: &str) -> Vec<(u32, String)> {
    let mut v: Vec<(u32, String)> = a
        .file_names()
        .filter_map(|n| {
            let n = n.ok()?;
            let rest = n.strip_prefix(prefix)?.strip_suffix(".xml")?;
            Some((rest.parse::<u32>().ok()?, n.to_string()))
        })
        .collect();
    v.sort();
    v
}

/// The text an event stands for: plain text, or an entity such as `&amp;` or `&#233;`
/// (which the XML parser reports separately).
pub(crate) fn event_text(event: &Event<'_>) -> Result<Option<String>> {
    let bad = |e: &dyn std::fmt::Display| Error::Invalid(format!("bad xml: {e}"));
    Ok(match event {
        Event::Text(t) => Some(t.decode().map_err(|e| bad(&e))?.into_owned()),
        Event::GeneralRef(r) => Some(match r.resolve_char_ref().map_err(|e| bad(&e))? {
            Some(c) => c.to_string(),
            None => match &*r.decode().map_err(|e| bad(&e))? {
                "amp" => "&".into(),
                "lt" => "<".into(),
                "gt" => ">".into(),
                "quot" => "\"".into(),
                "apos" => "'".into(),
                other => format!("&{other};"),
            },
        }),
        _ => None,
    })
}

// ---------------------------------------------------------------- PPTX

pub(crate) fn pptx_pages(data: &[u8]) -> Result<Vec<Page>> {
    let mut a = open(data, ".pptx")?;
    let slides = numbered(&a, "ppt/slides/slide");
    if slides.is_empty() {
        return Err(Error::Invalid("the presentation has no slides".into()));
    }
    let notes: std::collections::HashMap<u32, String> = numbered(&a, "ppt/notesSlides/notesSlide")
        .into_iter()
        .collect();
    let mut pages = Vec::new();
    for (n, name) in slides.into_iter().take(MAX_SLIDES) {
        let xml = read_part(&mut a, &name, MAX_PART_BYTES)?.unwrap_or_default();
        let mut text = drawing_text(&xml)?;
        if let Some(note_name) = notes.get(&n) {
            let note =
                drawing_text(&read_part(&mut a, note_name, MAX_PART_BYTES)?.unwrap_or_default())?;
            // Notes pages repeat the slide number as a lone digit line; drop it.
            let note: String = note
                .lines()
                .filter(|l| l.trim() != n.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            if !note.trim().is_empty() {
                text.push_str("\n\nSpeaker notes:\n");
                text.push_str(note.trim());
            }
        }
        pages.push(Page {
            number: None,
            label: Some(format!("slide {n}")),
            text,
        });
    }
    Ok(pages)
}

/// Text of DrawingML (`<a:t>` runs grouped by `<a:p>` paragraphs).
fn drawing_text(xml: &str) -> Result<String> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = String::new();
    let mut in_t = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if e.local_name().as_ref() == b"t" => in_t = true,
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"p" if !out.ends_with('\n') && !out.is_empty() => out.push('\n'),
                _ => {}
            },
            Ok(Event::Empty(e)) if e.local_name().as_ref() == b"br" => out.push('\n'),
            Ok(e @ (Event::Text(_) | Event::GeneralRef(_))) if in_t => {
                out.push_str(&event_text(&e)?.unwrap_or_default())
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::Invalid(format!("bad xml: {e}"))),
            _ => {}
        }
    }
    Ok(out.trim().to_string())
}

// ---------------------------------------------------------------- XLSX

pub(crate) fn xlsx_pages(data: &[u8]) -> Result<Vec<Page>> {
    let mut a = open(data, ".xlsx")?;
    let workbook = read_part(&mut a, "xl/workbook.xml", MAX_PART_BYTES)?
        .ok_or_else(|| Error::Invalid("the workbook has no xl/workbook.xml".into()))?;
    let rels = read_part(&mut a, "xl/_rels/workbook.xml.rels", MAX_PART_BYTES)?.unwrap_or_default();
    let shared = match read_part(&mut a, "xl/sharedStrings.xml", MAX_PART_BYTES)? {
        Some(x) => shared_strings(&x)?,
        None => Vec::new(),
    };
    let targets = relationship_targets(&rels)?;
    let mut pages = Vec::new();
    for (idx, (name, rid)) in sheet_list(&workbook)?
        .into_iter()
        .take(MAX_SHEETS)
        .enumerate()
    {
        let path = match targets.get(&rid) {
            Some(t) => {
                let t = t.trim_start_matches('/');
                if t.starts_with("xl/") {
                    t.to_string()
                } else {
                    format!("xl/{t}")
                }
            }
            None => format!("xl/worksheets/sheet{}.xml", idx + 1),
        };
        // Only worksheet parts are read; chart sheets and anything else are skipped.
        if !path.starts_with("xl/worksheets/") {
            continue;
        }
        let Some(xml) = read_part(&mut a, &path, MAX_PART_BYTES)? else {
            continue;
        };
        let rows = sheet_rows(&xml, &shared)?;
        for (i, chunk) in rows.chunks(ROWS_PER_PAGE).enumerate() {
            let first = i * ROWS_PER_PAGE + 1;
            let last = first + chunk.len() - 1;
            pages.push(Page {
                number: None,
                label: Some(format!("{name} rows {first}-{last}")),
                text: chunk.join("\n"),
            });
        }
    }
    if pages.is_empty() {
        return Err(Error::Invalid("the workbook has no readable cells".into()));
    }
    Ok(pages)
}

fn attr(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == key)
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok())
        .map(|v| v.into_owned())
}

fn sheet_list(workbook: &str) -> Result<Vec<(String, String)>> {
    let mut r = quick_xml::Reader::from_str(workbook);
    let mut v = Vec::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == b"sheet" => {
                let name = attr(&e, b"name").unwrap_or_else(|| format!("Sheet{}", v.len() + 1));
                v.push((name, attr(&e, b"id").unwrap_or_default()));
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::Invalid(format!("bad workbook: {e}"))),
            _ => {}
        }
    }
    Ok(v)
}

fn relationship_targets(rels: &str) -> Result<std::collections::HashMap<String, String>> {
    let mut r = quick_xml::Reader::from_str(rels);
    let mut m = std::collections::HashMap::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == b"Relationship" => {
                if let (Some(id), Some(t)) = (attr(&e, b"Id"), attr(&e, b"Target")) {
                    m.insert(id, t);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::Invalid(format!("bad workbook relationships: {e}"))),
            _ => {}
        }
    }
    Ok(m)
}

fn shared_strings(xml: &str) -> Result<Vec<String>> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut in_si, mut in_t, mut in_phonetic) = (false, false, false);
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"si" => (in_si, cur) = (true, String::new()),
                b"rPh" => in_phonetic = true,
                b"t" if in_si && !in_phonetic => in_t = true,
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = false;
                    out.push(std::mem::take(&mut cur));
                }
                b"rPh" => in_phonetic = false,
                b"t" => in_t = false,
                _ => {}
            },
            Ok(e @ (Event::Text(_) | Event::GeneralRef(_))) if in_t => {
                cur.push_str(&event_text(&e)?.unwrap_or_default())
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::Invalid(format!("bad shared strings: {e}"))),
            _ => {}
        }
    }
    Ok(out)
}

/// One tab-separated line per non-empty row. Numbers are shown as stored (dates are serial numbers).
fn sheet_rows(xml: &str, shared: &[String]) -> Result<Vec<String>> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut rows = Vec::new();
    let mut cells: Vec<String> = Vec::new();
    let (mut ctype, mut col, mut in_v, mut in_t, mut in_is, mut value) =
        (String::new(), 0usize, false, false, false, String::new());
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"row" => cells.clear(),
                b"c" => {
                    ctype = attr(&e, b"t").unwrap_or_default();
                    col = attr(&e, b"r").map(|r| col_index(&r)).unwrap_or(cells.len());
                    value.clear();
                }
                b"v" => in_v = true,
                b"is" => in_is = true,
                b"t" if in_is => in_t = true,
                _ => {}
            },
            Ok(e @ (Event::Text(_) | Event::GeneralRef(_))) if in_v || in_t => {
                value.push_str(&event_text(&e)?.unwrap_or_default())
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"v" => in_v = false,
                b"t" => in_t = false,
                b"is" => in_is = false,
                b"c" => {
                    let text = match ctype.as_str() {
                        "s" => value
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i))
                            .cloned()
                            .unwrap_or_default(),
                        "b" => {
                            if value.trim() == "1" {
                                "TRUE".into()
                            } else {
                                "FALSE".into()
                            }
                        }
                        _ => value.clone(),
                    };
                    if !text.trim().is_empty() {
                        // Keep column positions so a gap does not shift later cells left; bounded to stay sane.
                        let col = col.min(1_000);
                        if cells.len() <= col {
                            cells.resize(col + 1, String::new());
                        }
                        cells[col] = text.replace(['\t', '\n', '\r'], " ");
                    }
                }
                b"row" => {
                    if cells.iter().any(|c| !c.is_empty()) {
                        rows.push(cells.join("\t").trim_end_matches('\t').to_string());
                        if rows.len() >= MAX_ROWS_PER_SHEET {
                            break;
                        }
                    }
                    cells.clear();
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::Invalid(format!("bad worksheet: {e}"))),
            _ => {}
        }
    }
    Ok(rows)
}

/// "AB12" → 27 (zero-based column).
fn col_index(cell_ref: &str) -> usize {
    cell_ref
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .fold(0usize, |n, c| {
            n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1)
        })
        .saturating_sub(1)
}

#[cfg(test)]
pub(crate) mod fixtures {
    use std::io::Write;

    fn zip(files: &[(&str, String)]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (n, c) in files {
                z.start_file(*n, o).unwrap();
                z.write_all(c.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    pub fn pptx(slides: &[&str], notes: &[(u32, &str)]) -> Vec<u8> {
        let ns = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
        let mut files: Vec<(String, String)> = Vec::new();
        for (i, s) in slides.iter().enumerate() {
            let paras: String = s
                .split('|')
                .map(|p| format!("<a:p><a:r><a:t>{p}</a:t></a:r></a:p>"))
                .collect();
            files.push((format!("ppt/slides/slide{}.xml", i + 1), format!(r#"<p:sld {ns}><p:cSld><p:spTree><p:sp><p:txBody>{paras}</p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#)));
        }
        for (n, t) in notes {
            files.push((format!("ppt/notesSlides/notesSlide{n}.xml"), format!(r#"<p:notes {ns}><p:txBody><a:p><a:r><a:t>{t}</a:t></a:r></a:p><a:p><a:r><a:t>{n}</a:t></a:r></a:p></p:txBody></p:notes>"#)));
        }
        let refs: Vec<(&str, String)> =
            files.iter().map(|(n, c)| (n.as_str(), c.clone())).collect();
        zip(&refs)
    }

    /// Two sheets; the first uses shared strings, an inline string, a boolean, a number and a gap column.
    pub fn xlsx() -> Vec<u8> {
        zip(&[
            ("xl/workbook.xml", r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sales" sheetId="1" r:id="rId1"/><sheet name="Notes" sheetId="2" r:id="rId2"/></sheets></workbook>"#.into()),
            ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Target="worksheets/sheet2.xml"/></Relationships>"#.into()),
            ("xl/sharedStrings.xml", r#"<sst><si><t>Region</t></si><si><r><t>Nor</t></r><r><t>th</t></r></si><si><t>Total</t></si></sst>"#.into()),
            ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>2</v></c></row><row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2"><v>12.5</v></c><c r="C2" t="b"><v>1</v></c></row><row r="3"></row></sheetData></worksheet>"#.into()),
            ("xl/worksheets/sheet2.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>remember me</t></is></c></row></sheetData></worksheet>"#.into()),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_survive_in_slide_text() {
        let xml = "<a:p><a:r><a:t>R&amp;D &lt;b&gt; caf&#233; &#x41;</a:t></a:r></a:p>";
        assert_eq!(drawing_text(xml).unwrap(), "R&D <b> caf\u{e9} A");
    }

    #[test]
    fn pptx_slides_in_numeric_order_with_notes() {
        let mut slides = vec!["x"; 11];
        slides[0] = "Title|Subtitle";
        slides[9] = "Tenth";
        let pages = pptx_pages(&fixtures::pptx(&slides, &[(1, "say hello")])).unwrap();
        assert_eq!(pages.len(), 11);
        assert_eq!(pages[0].label.as_deref(), Some("slide 1"));
        assert_eq!(
            pages[0].text,
            "Title\nSubtitle\n\nSpeaker notes:\nsay hello"
        );
        assert_eq!(pages[9].label.as_deref(), Some("slide 10"));
        assert_eq!(pages[9].text, "Tenth");
    }

    #[test]
    fn xlsx_sheets_shared_strings_gaps_and_types() {
        let pages = xlsx_pages(&fixtures::xlsx()).unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].label.as_deref(), Some("Sales rows 1-2"));
        assert_eq!(pages[0].text, "Region\t\tTotal\nNorth\t12.5\tTRUE");
        assert_eq!(pages[1].label.as_deref(), Some("Notes rows 1-1"));
        assert_eq!(pages[1].text, "remember me");
    }

    #[test]
    fn column_letters() {
        assert_eq!(
            (
                col_index("A1"),
                col_index("Z9"),
                col_index("AA3"),
                col_index("AB12")
            ),
            (0, 25, 26, 27)
        );
    }

    #[test]
    fn garbage_and_empty_archives_fail_cleanly() {
        assert!(pptx_pages(b"not a zip").is_err());
        assert!(xlsx_pages(b"not a zip").is_err());
        assert!(
            pptx_pages(&fixtures::xlsx()).is_err(),
            "an xlsx is not a presentation"
        );
        assert!(
            xlsx_pages(&fixtures::pptx(&["a"], &[])).is_err(),
            "a pptx is not a workbook"
        );
    }

    #[test]
    fn oversized_parts_are_rejected() {
        let mut slides = String::from(r#"<p:sld xmlns:a="x" xmlns:p="y"><a:p><a:r><a:t>"#);
        slides.push_str(&"a".repeat(1_000));
        slides.push_str("</a:t></a:r></a:p></p:sld>");
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(&mut buf);
            z.start_file(
                "ppt/slides/slide1.xml",
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
            z.write_all(slides.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        let data = buf.into_inner();
        let mut a = open(&data, ".pptx").unwrap();
        assert!(read_part(&mut a, "ppt/slides/slide1.xml", 100).is_err());
        assert!(read_part(&mut a, "ppt/slides/slide1.xml", 10_000)
            .unwrap()
            .is_some());
        assert!(read_part(&mut a, "missing.xml", 100).unwrap().is_none());
    }
}
