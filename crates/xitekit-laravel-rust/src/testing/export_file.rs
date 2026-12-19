//! D245: the `export` step of the case runner reads an export file as a spreadsheet would.
//!
//! CSV: the UTF-8 BOM, CRLF after every record, fields split by the delimiter and unquoted as
//! RFC 4180 says. XLSX: a ZIP package (stored or deflated entries) with exactly one worksheet;
//! formulas, formula-string cells, defined names, external links, external hyperlinks, data
//! validations, conditional formats and parts that are not XML fail the read.

use std::io::Read as _;

use regex::Regex;
use serde_json::{Value, json};

/// A file read by [`read_csv`] or [`read_xlsx`]: its rows as the case compares them, and the
/// texts the leak scan reads (the decoded CSV, or every XML part and every cell string).
#[derive(Debug)]
pub(crate) struct ReadFile {
    pub(crate) rows: Vec<Vec<Value>>,
    pub(crate) texts: Vec<String>,
}

/// Reads a CSV export: the BOM, then records ending in CRLF.
pub(crate) fn read_csv(bytes: &[u8], delimiter: char) -> Result<ReadFile, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "the CSV is not UTF-8".to_owned())?;
    let text = text
        .strip_prefix('\u{feff}')
        .ok_or("the CSV does not start with the UTF-8 BOM")?;
    let mut rows = Vec::new();
    let mut row: Vec<Value> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut at_start = true;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            '"' => return Err("a quote inside an unquoted CSV field".to_owned()),
            '\r' => {
                if chars.next() != Some('\n') {
                    return Err("a CR without LF in the CSV".to_owned());
                }
                row.push(Value::String(std::mem::take(&mut field)));
                rows.push(std::mem::take(&mut row));
                at_start = true;
            }
            '\n' => return Err("a record of the CSV ends with LF, not CRLF".to_owned()),
            c if c == delimiter => {
                row.push(Value::String(std::mem::take(&mut field)));
                at_start = true;
            }
            c => {
                field.push(c);
                at_start = false;
            }
        }
    }
    if quoted {
        return Err("an unterminated quoted CSV field".to_owned());
    }
    if !row.is_empty() || !field.is_empty() {
        return Err("the last CSV record does not end with CRLF".to_owned());
    }
    Ok(ReadFile {
        rows,
        texts: vec![text.to_owned()],
    })
}

struct Entry {
    name: String,
    data: Vec<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> Result<usize, String> {
    bytes
        .get(at..at + 2)
        .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
        .ok_or_else(|| "a truncated ZIP".to_owned())
}

fn u32_at(bytes: &[u8], at: usize) -> Result<usize, String> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or_else(|| "a truncated ZIP".to_owned())
}

/// The entries of a ZIP archive through its central directory.
fn unzip(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let end = (0..bytes.len().saturating_sub(21))
        .rev()
        .find(|&at| bytes[at..].starts_with(&[0x50, 0x4b, 0x05, 0x06]))
        .ok_or("the XLSX is not a ZIP archive")?;
    let count = u16_at(bytes, end + 10)?;
    let mut at = u32_at(bytes, end + 16)?;
    let mut entries = Vec::new();
    for _ in 0..count {
        if !bytes
            .get(at..)
            .is_some_and(|rest| rest.starts_with(&[0x50, 0x4b, 0x01, 0x02]))
        {
            return Err("a broken ZIP central directory".to_owned());
        }
        let method = u16_at(bytes, at + 10)?;
        let compressed = u32_at(bytes, at + 20)?;
        let name_len = u16_at(bytes, at + 28)?;
        let extra_len = u16_at(bytes, at + 30)?;
        let comment_len = u16_at(bytes, at + 32)?;
        let local = u32_at(bytes, at + 42)?;
        let name = bytes
            .get(at + 46..at + 46 + name_len)
            .and_then(|name| std::str::from_utf8(name).ok())
            .ok_or("a ZIP entry name that is not UTF-8")?
            .to_owned();
        at += 46 + name_len + extra_len + comment_len;
        let start = local + 30 + u16_at(bytes, local + 26)? + u16_at(bytes, local + 28)?;
        let raw = bytes
            .get(start..start + compressed)
            .ok_or("a truncated ZIP entry")?;
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut out = Vec::new();
                flate2::read::DeflateDecoder::new(raw)
                    .read_to_end(&mut out)
                    .map_err(|_| format!("the ZIP entry {name} does not inflate"))?;
                out
            }
            other => return Err(format!("the ZIP entry {name} uses method {other}")),
        };
        entries.push(Entry { name, data });
    }
    Ok(entries)
}

/// XML text with its entities decoded.
fn xml_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';') else {
            break;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The `_xHHHH_` escapes of OOXML decoded, left to right (`_x005F_` is a literal `_`).
fn ooxml_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        out.push_str(&rest[..at]);
        let code = rest
            .get(at + 2..at + 6)
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .filter(|_| rest.get(at + 6..at + 7) == Some("_"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .and_then(char::from_u32);
        match code {
            Some(c) => {
                out.push(c);
                rest = &rest[at + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[at + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text of a string item (`<si>` or `<is>`): its `<t>` runs, decoded.
fn string_item(xml: &str, t: &Regex) -> String {
    t.captures_iter(xml)
        .map(|caps| ooxml_text(&xml_text(&caps[1])))
        .collect()
}

fn column_index(reference: &str) -> Option<usize> {
    let letters: String = reference
        .chars()
        .take_while(char::is_ascii_uppercase)
        .collect();
    if letters.is_empty() {
        return None;
    }
    letters
        .bytes()
        .try_fold(0usize, |acc, b| Some(acc * 26 + usize::from(b - b'A') + 1))
        .map(|n| n - 1)
}

fn attribute<'x>(tag: &'x str, name: &str) -> Option<&'x str> {
    let needle = format!(" {name}=\"");
    let start = tag.find(&needle)? + needle.len();
    Some(&tag[start..start + tag[start..].find('"')?])
}

/// Reads an XLSX export: the rows of its one worksheet.
pub(crate) fn read_xlsx(bytes: &[u8]) -> Result<ReadFile, String> {
    let entries = unzip(bytes)?;
    let mut texts = Vec::new();
    let mut sheets = Vec::new();
    let mut shared = None;
    for entry in &entries {
        if entry.name.ends_with('/') {
            continue;
        }
        let text = std::str::from_utf8(&entry.data)
            .map_err(|_| format!("the part {} is not XML (not UTF-8)", entry.name))?;
        let trimmed = text.trim_start_matches('\u{feff}').trim_start();
        if !trimmed.starts_with('<') {
            return Err(format!("the part {} is not XML", entry.name));
        }
        let lower = entry.name.to_ascii_lowercase();
        if lower.contains("externallink") {
            return Err(format!(
                "the package holds an external link part {}",
                entry.name
            ));
        }
        if text.contains("TargetMode=\"External\"") || text.contains("TargetMode='External'") {
            return Err(format!(
                "the part {} holds an external relationship",
                entry.name
            ));
        }
        for (marker, what) in [
            ("<definedName", "a defined name"),
            ("<dataValidation", "a data validation"),
            ("<conditionalFormatting", "a conditional format"),
            ("<f>", "a formula"),
            ("<f ", "a formula"),
            ("<f/>", "a formula"),
            ("t=\"str\"", "a formula-string cell"),
        ] {
            if text.contains(marker) {
                return Err(format!("the part {} holds {what}", entry.name));
            }
        }
        if lower.starts_with("xl/worksheets/")
            && lower.ends_with(".xml")
            && !lower.contains("/_rels/")
        {
            sheets.push(text);
        }
        if lower == "xl/sharedstrings.xml" {
            shared = Some(text);
        }
        texts.push(text.to_owned());
    }
    let [sheet] = sheets.as_slice() else {
        return Err(format!(
            "the package holds {} worksheets, not one",
            sheets.len()
        ));
    };
    let t = Regex::new(r"(?s)<t(?:\s[^>]*)?>(.*?)</t>").expect("regex");
    let si = Regex::new(r"(?s)<si>(.*?)</si>").expect("regex");
    let strings: Vec<String> = shared
        .map(|xml| {
            si.captures_iter(xml)
                .map(|caps| string_item(&caps[1], &t))
                .collect()
        })
        .unwrap_or_default();
    texts.extend(strings.iter().cloned());
    let row_re = Regex::new(r"(?s)<row\b[^>]*?(?:/>|>(.*?)</row>)").expect("regex");
    let cell_re = Regex::new(r"(?s)<c\b([^>]*?)(?:/>|>(.*?)</c>)").expect("regex");
    let v_re = Regex::new(r"(?s)<v>(.*?)</v>").expect("regex");
    let is_re = Regex::new(r"(?s)<is>(.*?)</is>").expect("regex");
    let mut rows = Vec::new();
    for row in row_re.captures_iter(sheet) {
        let mut cells: Vec<Value> = Vec::new();
        let body = row.get(1).map_or("", |m| m.as_str());
        for cell in cell_re.captures_iter(body) {
            let tag = format!(" {}", &cell[1]);
            let inner = cell.get(2).map_or("", |m| m.as_str());
            let index = match attribute(&tag, "r") {
                Some(reference) => column_index(reference).ok_or("a cell reference")?,
                None => cells.len(),
            };
            let kind = attribute(&tag, "t");
            let value = match kind {
                Some("inlineStr") => is_re
                    .captures(inner)
                    .map(|caps| json!({ "s": string_item(&caps[1], &t) })),
                Some("s") => {
                    let at: usize = v_re
                        .captures(inner)
                        .and_then(|caps| caps[1].trim().parse().ok())
                        .ok_or("a shared string cell without an index")?;
                    Some(
                        json!({ "s": strings.get(at).ok_or("a shared string index out of range")? }),
                    )
                }
                None | Some("n") => v_re
                    .captures(inner)
                    .map(|caps| json!({ "n": xml_text(caps[1].trim()) })),
                Some(other) => return Err(format!("a cell of type {other}")),
            };
            if let Some(Value::Object(map)) = &value
                && let Some(Value::String(text)) = map.get("s")
            {
                texts.push(text.clone());
            }
            if cells.len() <= index {
                cells.resize(index + 1, Value::Null);
            }
            cells[index] = value.unwrap_or(Value::Null);
        }
        while cells.last().is_some_and(Value::is_null) {
            cells.pop();
        }
        rows.push(cells);
    }
    Ok(ReadFile { rows, texts })
}

/// A plain decimal string in its shortest form (`6.50` and `6.5` alike), or `None`.
fn decimal(text: &str) -> Option<String> {
    let (negative, digits) = text
        .strip_prefix('-')
        .map_or((false, text), |rest| (true, rest));
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || (digits.contains('.') && fraction.is_empty())
    {
        return None;
    }
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.trim_end_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let zero = whole == "0" && fraction.is_empty();
    let sign = if negative && !zero { "-" } else { "" };
    Some(if fraction.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{fraction}")
    })
}

/// Whether a read cell is the expected one: numbers compared as decimals.
fn same_cell(actual: &Value, expected: &Value) -> bool {
    match (actual.get("n"), expected.get("n")) {
        (Some(Value::String(a)), Some(Value::String(e))) => {
            decimal(a).is_some_and(|a| Some(a) == decimal(e))
        }
        _ => actual == expected,
    }
}

/// What differs between the file's rows and the expected ones.
pub(crate) fn row_problems(actual: &[Vec<Value>], expected: &[Value]) -> Vec<String> {
    let mut problems = Vec::new();
    if actual.len() != expected.len() {
        problems.push(format!(
            "the file has {} rows, expected {}",
            actual.len(),
            expected.len()
        ));
    }
    for (index, (row, want)) in actual.iter().zip(expected).enumerate() {
        let want = want.as_array().map(Vec::as_slice).unwrap_or_default();
        if row.len() != want.len() || !row.iter().zip(want).all(|(a, e)| same_cell(a, e)) {
            problems.push(format!(
                "row {index} is {}, expected {}",
                Value::Array(row.clone()),
                Value::Array(want.to_vec())
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_records_are_read_as_rfc_4180() {
        let file = read_csv("\u{feff}a,\"b,\"\"c\"\"\"\r\n,x\r\n".as_bytes(), ',').unwrap();
        assert_eq!(
            file.rows,
            vec![
                vec![json!("a"), json!("b,\"c\"")],
                vec![json!(""), json!("x")]
            ]
        );
        assert!(read_csv(b"a\r\n", ',').is_err(), "no BOM");
        assert!(read_csv("\u{feff}a\n".as_bytes(), ',').is_err(), "LF only");
        assert!(
            read_csv("\u{feff}a".as_bytes(), ',').is_err(),
            "no final CRLF"
        );
        let semi = read_csv("\u{feff}a;b,c\r\n".as_bytes(), ';').unwrap();
        assert_eq!(semi.rows, vec![vec![json!("a"), json!("b,c")]]);
    }

    #[test]
    fn ooxml_escapes_decode_left_to_right() {
        assert_eq!(ooxml_text("a_x000D_b"), "a\rb");
        assert_eq!(ooxml_text("_x005F_x0041_"), "_x0041_");
        assert_eq!(ooxml_text("_x12_"), "_x12_");
    }

    #[test]
    fn decimals_compare_by_value() {
        assert_eq!(decimal("6.50").as_deref(), Some("6.5"));
        assert_eq!(decimal("-0.0").as_deref(), Some("0"));
        assert_eq!(decimal("1E3"), None);
        assert!(same_cell(&json!({"n": "12.50"}), &json!({"n": "12.5"})));
        assert!(!same_cell(&json!({"s": "12.5"}), &json!({"n": "12.5"})));
    }
}
