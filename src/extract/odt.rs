use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};

pub fn extract(path: &Path) -> Result<String> {
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).with_context(|| format!("{}: not an odt", path.display()))?;
    let mut xml = String::new();
    archive
        .by_name("content.xml")
        .context("ODT missing content.xml")?
        .read_to_string(&mut xml)
        .context("read content.xml")?;
    Ok(document_text(&xml))
}

fn document_text(xml: &str) -> String {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return String::new();
    };
    let mut out = String::new();
    for para in doc.descendants().filter(|n| {
        n.is_element()
            && (n.tag_name().name() == "p" || n.tag_name().name() == "h")
            && n.tag_name().namespace() == Some("urn:oasis:names:tc:opendocument:xmlns:text:1.0")
    }) {
        for text in para
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
        {
            out.push_str(text);
        }
        out.push('\n');
        out.push('\n');
    }
    out
}
