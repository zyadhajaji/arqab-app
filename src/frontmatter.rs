//! The `key: value` block between `---` lines at the top of a Markdown file.
//!
//! Flat `key: value` lines only (no nesting, no lists), which is all skills,
//! briefs and weekly reviews use. Keys this program does not know are kept, so
//! a file written by an agent with extra fields survives a read and a write.

// Used by the web app and the command line once those are wired up.
#![allow(dead_code)]

use std::collections::BTreeMap;

/// Splits a file into its fields and the Markdown after them.
///
/// A file without a complete block (no opening `---` on the first line, or no
/// closing `---`) has no fields and the whole text is the body. Works with
/// Windows line endings and a leading byte-order mark.
pub fn parse(text: &str) -> (BTreeMap<String, String>, &str) {
    let whole = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut meta = BTreeMap::new();
    let mut lines = Lines { rest: whole };
    if lines.line().map(str::trim_end) != Some("---") {
        return (meta, whole);
    }
    while let Some(line) = lines.line() {
        let line = line.trim();
        if line == "---" {
            return (meta, lines.rest);
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim();
            if !key.is_empty() {
                meta.insert(key.to_owned(), unquote(value.trim()).to_owned());
            }
        }
    }
    // Never closed: it was not a field block after all.
    (BTreeMap::new(), whole)
}

/// Writes the fields and the body back as one file. Keys listed in `first`
/// come first, in that order; the rest follow alphabetically.
pub fn render(meta: &BTreeMap<String, String>, first: &[&str], body: &str) -> String {
    let mut out = String::with_capacity(body.len() + 64 * meta.len() + 8);
    out.push_str("---\n");
    let ordered = first.iter().filter_map(|k| meta.get_key_value(*k));
    let others = meta.iter().filter(|(k, _)| !first.contains(&k.as_str()));
    for (key, value) in ordered.chain(others) {
        let key = key.trim();
        if key.is_empty() || key.starts_with('#') || key == "---" || key.contains([':', '\n', '\r']) {
            continue;
        }
        out.push_str(key);
        out.push_str(": ");
        push_value(&mut out, value);
        out.push('\n');
    }
    out.push_str("---\n");
    out.push_str(body.trim_start_matches(['\r', '\n']));
    out
}

/// A value is always one line. One that starts with a quote is wrapped in
/// quotes so reading it back gives the same text.
fn push_value(out: &mut String, value: &str) {
    let value = value.trim();
    let quote = value.starts_with(['"', '\'']);
    if quote {
        out.push('"');
    }
    out.extend(value.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }));
    if quote {
        out.push('"');
    }
}

fn unquote(v: &str) -> &str {
    let b = v.as_bytes();
    if b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0] {
        &v[1..v.len() - 1]
    } else {
        v
    }
}

/// Like `str::lines`, but keeps hold of the untouched remainder.
struct Lines<'a> {
    rest: &'a str,
}

impl<'a> Lines<'a> {
    fn line(&mut self) -> Option<&'a str> {
        if self.rest.is_empty() {
            return None;
        }
        let (line, rest) = match self.rest.find('\n') {
            Some(i) => (&self.rest[..i], &self.rest[i + 1..]),
            None => (self.rest, ""),
        };
        self.rest = rest;
        Some(line.strip_suffix('\r').unwrap_or(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fields_and_body() {
        let (meta, body) = parse("---\nslug: invoice-elf\ntitle: \"Invoice Elf\"\nextra: kept: as is\n---\n## What it is\nA tool.\n");
        assert_eq!(meta["slug"], "invoice-elf");
        assert_eq!(meta["title"], "Invoice Elf");
        assert_eq!(meta["extra"], "kept: as is");
        assert_eq!(meta.len(), 3);
        assert_eq!(body, "## What it is\nA tool.\n");
    }

    #[test]
    fn a_file_without_fields_is_all_body() {
        for text in ["# Title\n\ntext", "", "text\n---\nslug: x\n---\n", "---\nslug: never closed\n# Title"] {
            let (meta, body) = parse(text);
            assert!(meta.is_empty(), "{text:?}");
            assert_eq!(body, text);
        }
    }

    #[test]
    fn windows_line_endings_and_byte_order_mark() {
        let (meta, body) = parse("\u{feff}---\r\nslug: invoice-elf\r\nstatus: now  \r\n\r\n# a note\r\n---\r\n## What it is\r\nA tool.\r\n");
        assert_eq!(meta["slug"], "invoice-elf");
        assert_eq!(meta["status"], "now");
        assert_eq!(meta.len(), 2);
        assert_eq!(body, "## What it is\r\nA tool.\r\n");
    }

    #[test]
    fn skill_files_still_read() {
        let (meta, _) = parse("---\nname: ship-check\ndescription: \"Checks a site\"\n---\n# x");
        assert_eq!(meta.get("name").map(String::as_str), Some("ship-check"));
        assert_eq!(meta.get("description").map(String::as_str), Some("Checks a site"));
    }

    #[test]
    fn writes_what_it_reads() {
        let mut meta = BTreeMap::new();
        for (k, v) in [
            ("title", "Invoice Elf"),
            ("slug", "invoice-elf"),
            ("zeta", "\"quoted\" start"),
            ("alpha", "two\nlines"),
            ("url", "https://example.com/a:b"),
            ("bad: key", "dropped"),
        ] {
            meta.insert(k.to_owned(), v.to_owned());
        }
        let text = render(&meta, &["slug", "title"], "\n## Body\n");
        assert!(text.starts_with("---\nslug: invoice-elf\ntitle: Invoice Elf\nalpha: two lines\n"), "{text}");
        let (back, body) = parse(&text);
        assert_eq!(body, "## Body\n");
        assert_eq!(back["zeta"], "\"quoted\" start");
        assert_eq!(back["url"], "https://example.com/a:b");
        assert_eq!(back["alpha"], "two lines");
        assert_eq!(back.len(), 5);
        // Stable: a second round trip changes nothing.
        assert_eq!(render(&back, &["slug", "title"], body), text);
    }
}
