use std::path::Path;

use anyhow::{Context, Result};

pub fn extract(path: &Path) -> Result<String> {
    let raw = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    Ok(rtf_to_text(&raw))
}

/// Flatten RTF to plain text: drop control words, keep text runs, turn
/// paragraph controls into blank lines, skip font/colour/style/info groups.
fn rtf_to_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut skip_until: Option<usize> = None; // depth at which the skipped group closes
    let mut depth = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'{' => {
                depth += 1;
                // Detect groups that only carry metadata.
                let rest = &bytes[i + 1..];
                if skip_until.is_none() && (rest.starts_with(b"\\*") || has_destination(rest)) {
                    skip_until = Some(depth);
                }
                i += 1;
            }
            b'}' => {
                if skip_until == Some(depth) {
                    skip_until = None;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'\\' => {
                let (consumed, piece, skip) = tokenize_control(&bytes[i..], skip_until.is_some());
                if !skip {
                    out.push_str(&piece);
                }
                i += consumed;
            }
            b'\n' | b'\r' => i += 1,
            _ => {
                if skip_until.is_none() {
                    // Raw RTF text is cp1252; latin-1 is close enough for prose.
                    out.push(b as char);
                }
                i += 1;
            }
        }
    }
    out
}

fn has_destination(rest: &[u8]) -> bool {
    const DESTINATIONS: &[&[u8]] = &[
        b"\\fonttbl",
        b"\\colortbl",
        b"\\stylesheet",
        b"\\info",
        b"\\pict",
        b"\\header",
        b"\\footer",
        b"\\object",
        b"\\listtable",
        b"\\listoverridetable",
        b"\\themedata",
        b"\\datastore",
    ];
    DESTINATIONS.iter().any(|d| rest.starts_with(d))
}

fn tokenize_control(bytes: &[u8], skipping: bool) -> (usize, String, bool) {
    debug_assert_eq!(bytes[0], b'\\');
    let next = match bytes.get(1) {
        Some(&b) => b,
        None => return (1, String::new(), true),
    };
    if next == b'\\' || next == b'{' || next == b'}' {
        return (2, (next as char).to_string(), skipping);
    }
    if next == b'\'' {
        if let Some(hex) = bytes.get(2..4) {
            let value =
                u8::from_str_radix(std::str::from_utf8(hex).unwrap_or(""), 16).unwrap_or(b'?');
            return (4, (value as char).to_string(), skipping);
        }
        return (2, String::new(), skipping);
    }
    if next == b'*' {
        let mut i = 2;
        if bytes.get(i) == Some(&b' ') {
            i += 1;
        }
        return (i, String::new(), true);
    }
    if !next.is_ascii_alphabetic() {
        let mut i = 2;
        if next == b'\n' || next == b'\r' {
            while matches!(bytes.get(i), Some(b'\n') | Some(b'\r')) {
                i += 1;
            }
        }
        return (i, String::new(), skipping);
    }

    let mut i = 1;
    let mut word = String::new();
    while let Some(&c) = bytes.get(i) {
        if c.is_ascii_alphabetic() {
            word.push(c as char);
            i += 1;
        } else {
            break;
        }
    }
    let mut negative = false;
    if bytes.get(i) == Some(&b'-') {
        negative = true;
        i += 1;
    }
    let mut param = String::new();
    while let Some(&c) = bytes.get(i) {
        if c.is_ascii_digit() {
            param.push(c as char);
            i += 1;
        } else {
            break;
        }
    }
    if negative {
        param.insert(0, '-');
    }
    if bytes.get(i) == Some(&b' ') {
        i += 1;
    }

    if skipping {
        return (i, String::new(), true);
    }
    let piece = match word.as_str() {
        "par" | "line" | "sect" | "pard" => "\n\n".to_string(),
        "tab" => " ".to_string(),
        "u" => {
            let code: i32 = param.parse().unwrap_or(0);
            let ch = if code < 0 {
                (code + 65536) as u32
            } else {
                code as u32
            };
            // Skip the ANSI fallback: either \'hh or one plain character.
            if bytes.get(i) == Some(&b'\\') && bytes.get(i + 1) == Some(&b'\'') {
                i += 4;
            } else if !matches!(bytes.get(i), None | Some(b'\\') | Some(b'{') | Some(b'}')) {
                i += 1;
            }
            char::from_u32(ch).unwrap_or('?').to_string()
        }
        _ => String::new(),
    };
    (i, piece, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_text_and_paragraphs() {
        let rtf = br"{\rtf1\ansi{\fonttbl\f0 Arial;}Hello \b world\b0.\par Second para.}";
        let text = rtf_to_text(rtf);
        assert!(text.contains("Hello world."));
        assert!(text.contains("Second para."));
        assert!(!text.contains("Arial"));
    }

    #[test]
    fn decodes_hex_escapes() {
        let rtf = br"{\rtf1 caf\'e9}";
        assert!(rtf_to_text(rtf).contains("caf"));
    }
}
#[cfg(test)]
mod regression_tests {
    use super::rtf_to_text;

    #[test]
    fn nested_destinations_do_not_leak_font_names() {
        let rtf = br"{\rtf1{\fonttbl{\f0 Times New Roman;}{\f1 Arial{\*\falt Helvetica};}}Body text.\par}";
        let text = rtf_to_text(rtf);
        assert!(text.contains("Body text."), "{text}");
        assert!(!text.contains("Times"), "{text}");
        assert!(!text.contains("Arial"), "{text}");
        assert!(!text.contains("Helvetica"), "{text}");
    }

    #[test]
    fn unicode_with_hex_fallback() {
        let rtf = br"{\rtf1 caf\u233\'e9 and \u-30050\'3f end}";
        let text = rtf_to_text(rtf);
        assert!(text.contains("café"), "{text}");
        assert!(text.contains('語'), "{text}");
        assert!(!text.contains("??"), "{text}");
    }
}
