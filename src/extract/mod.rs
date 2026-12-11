use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::text;

mod docx;
mod epub;
mod html;
mod odt;
mod pdf;
mod rtf;

pub struct Section {
    pub title: Option<String>,
    pub text: String,
}

pub fn load(path: &Path, cleanup: bool) -> Result<text::Text> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let sections = extract_sections(path)?;
    let total: usize = sections.iter().map(|s| s.text.len() + 2).sum();
    let mut source = String::with_capacity(total);
    let mut words = Vec::new();
    let mut chapters = Vec::new();
    for section in sections {
        let section_text = if cleanup {
            text::cleanup(&section.text)
        } else {
            section.text
        };
        if section_text.trim().is_empty() {
            continue;
        }
        let base = source.len();
        source.push_str(&section_text);
        source.push_str("\n\n");
        let section_words = text::tokenize(&section_text, base);
        if section_words.is_empty() {
            continue;
        }
        if let Some(title) = section.title {
            chapters.push(text::Chapter {
                title,
                start: words.len(),
            });
        }
        words.extend(section_words);
    }
    if words.is_empty() {
        bail!(
            "{}: no extractable text{}",
            path.display(),
            if ext == "pdf" {
                " (PDF may be scanned and need OCR)"
            } else {
                ""
            }
        );
    }
    Ok(text::Text::new(source, words, chapters))
}

fn extract_sections(path: &Path) -> Result<Vec<Section>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "epub" {
        return epub::extract(path);
    }
    let raw = match ext.as_str() {
        "pdf" => pdf::extract(path)?,
        "docx" => docx::extract(path)?,
        "odt" => odt::extract(path)?,
        "rtf" => rtf::extract(path)?,
        "html" | "htm" | "xhtml" => html::extract(path)?,
        _ => plain(path)?,
    };
    Ok(vec![Section {
        title: None,
        text: raw,
    }])
}

fn plain(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let text = decode_text(bytes).with_context(|| {
        format!(
            "{}: not UTF-8 text (binary or unsupported format)",
            path.display()
        )
    })?;
    if text.contains('\0') {
        bail!("{}: binary file, not text", path.display());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "md" || ext == "markdown" {
        return Ok(clean_markdown(&text));
    }
    Ok(text)
}

/// Strip the most common Markdown markers so they are not read aloud.
fn clean_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let body = if trimmed.starts_with('#') {
            trimmed.trim_start_matches('#').trim_start()
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            rest
        } else {
            line
        };
        out.push_str(&strip_inline(body));
        out.push('\n');
    }
    out
}

fn strip_inline(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '`' => {}
            '*' => {
                while chars.peek() == Some(&'*') {
                    chars.next();
                }
            }
            '_' if chars.peek() == Some(&'_') => {
                chars.next();
            }
            '[' => {
                let mut label = String::new();
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == ']' {
                        closed = true;
                        break;
                    }
                    label.push(c);
                }
                if closed && chars.peek() == Some(&'(') {
                    for c in chars.by_ref() {
                        if c == ')' {
                            break;
                        }
                    }
                    out.push_str(&label);
                } else {
                    out.push('[');
                    out.push_str(&label);
                    if closed {
                        out.push(']');
                    }
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// UTF-8, plus UTF-16 when a byte-order mark says so.
fn decode_text(bytes: Vec<u8>) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16(&units).ok();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16(&units).ok();
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_markers_removed() {
        let md = "# Head\n\nSome **bold** and *italic* text with `code`.\n\n- item one\n- item two\n\n[link](https://x.y)\n";
        let text = clean_markdown(md);
        assert!(text.contains("Head"));
        assert!(text.contains("bold and italic text with code."));
        assert!(text.contains("item one"));
        assert!(text.contains("link"));
        assert!(!text.contains('#'));
        assert!(!text.contains('*'));
        assert!(!text.contains('`'));
        assert!(!text.contains("https"));
    }

    #[test]
    fn markdown_keeps_snake_case_and_plain_brackets() {
        let text = clean_markdown("call some_function(x) and [not a link]\n");
        assert!(text.contains("some_function(x)"));
        assert!(text.contains("[not a link]"));
    }

    #[test]
    fn markdown_fenced_code_is_skipped() {
        let text = clean_markdown("Before\n```\ncode here\n```\nAfter\n");
        assert!(text.contains("Before"));
        assert!(text.contains("After"));
        assert!(!text.contains("code here"));
    }

    #[test]
    fn utf16_bom_is_decoded() {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "hi there".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_text(bytes).as_deref(), Some("hi there"));
    }

    #[test]
    fn invalid_utf8_is_rejected() {
        assert!(decode_text(vec![0xFF, 0x00, 0xFE]).is_none());
    }
}
