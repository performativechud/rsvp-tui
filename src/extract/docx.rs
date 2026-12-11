use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};

pub fn extract(path: &Path) -> Result<String> {
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).with_context(|| format!("{}: not a docx", path.display()))?;
    let mut xml = String::new();
    archive
        .by_name("word/document.xml")
        .context("DOCX missing word/document.xml")?
        .read_to_string(&mut xml)
        .context("read word/document.xml")?;
    Ok(document_text(&xml))
}

fn document_text(xml: &str) -> String {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return String::new();
    };
    let mut out = String::new();
    for para in doc.descendants().filter(|n| n.has_tag_name("p")) {
        for node in para.descendants() {
            if node.has_tag_name("t") {
                if let Some(text) = node.text() {
                    out.push_str(text);
                }
            } else if node.has_tag_name("tab") {
                out.push(' ');
            } else if node.has_tag_name("br") || node.has_tag_name("cr") {
                out.push('\n');
            }
        }
        out.push('\n');
        out.push('\n');
    }
    out
}
