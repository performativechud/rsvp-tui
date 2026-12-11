use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use anyhow::{bail, Context, Result};

use super::Section;

struct Item {
    id: String,
    href: String,
    media_type: String,
    properties: String,
}

pub fn extract(path: &Path) -> Result<Vec<Section>> {
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut epub = zip::ZipArchive::new(file)
        .with_context(|| format!("{}: not a zip archive", path.display()))?;

    let container = read_entry(&mut epub, "META-INF/container.xml")
        .context("EPUB missing META-INF/container.xml")?;
    let opf_path = find_rootfile(&container).context("EPUB container lists no rootfile")?;
    let base = opf_path
        .rsplit_once('/')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_default();
    let opf =
        read_entry(&mut epub, &opf_path).with_context(|| format!("EPUB missing {opf_path}"))?;
    let opf_doc = roxmltree::Document::parse(&opf).context("parse EPUB OPF")?;

    let manifest = manifest_items(&opf_doc);
    let by_id: HashMap<&str, &Item> = manifest.iter().map(|i| (i.id.as_str(), i)).collect();
    let spine: Vec<&Item> = opf_doc
        .descendants()
        .filter(|n| n.has_tag_name("itemref"))
        .filter_map(|n| n.attribute("idref"))
        .filter_map(|id| by_id.get(id).copied())
        .collect();
    if spine.is_empty() {
        bail!("EPUB spine has no readable items");
    }

    let book_title = opf_doc
        .descendants()
        .find(|n| n.tag_name().name() == "title")
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
        .unwrap_or_default();
    let labels = toc_labels(&mut epub, &opf_doc, &manifest, &base);

    let mut built: Vec<Built> = Vec::new();
    for (i, item) in spine.iter().enumerate() {
        if item.properties.split_whitespace().any(|p| p == "nav") {
            continue;
        }
        let in_spine = resolve(&base, &item.href);
        if item.media_type != "application/xhtml+xml"
            && !in_spine.ends_with(".xhtml")
            && !in_spine.ends_with(".html")
            && !in_spine.ends_with(".htm")
        {
            continue;
        }
        let Ok(doc) = read_entry(&mut epub, &in_spine) else {
            continue;
        };
        let text = html2text::from_read_with_decorator(
            doc.as_bytes(),
            80,
            html2text::render::TrivialDecorator::new(),
        )
        .unwrap_or_default();
        if text.split_whitespace().count() < 3 {
            continue;
        }
        let label = labels.get(&in_spine).cloned();
        let heading = doc_heading(&doc);
        let marked = label.is_some() || heading.is_some();
        let title = label
            .or(heading)
            .or_else(|| doc_title(&doc))
            .unwrap_or_else(|| format!("Chapter {}", i + 1));
        built.push(Built {
            title,
            text,
            marked,
        });
    }

    // Drop cover/title/contents pages before the first real chapter, but only
    // when the book actually names one.
    let first_real = built.iter().position(|b| {
        b.marked && !is_front_matter(&b.title) && !mentions_book(&b.title, &book_title)
    });
    let start = first_real.unwrap_or(0);
    let sections: Vec<Section> = built
        .into_iter()
        .skip(start)
        .map(|b| Section {
            title: Some(b.title),
            text: b.text,
        })
        .collect();
    if sections.is_empty() {
        bail!("{}: no extractable text", path.display());
    }
    Ok(sections)
}

struct Built {
    title: String,
    text: String,
    marked: bool,
}

fn manifest_items(opf: &roxmltree::Document) -> Vec<Item> {
    opf.descendants()
        .filter(|n| n.has_tag_name("item"))
        .filter_map(|n| {
            Some(Item {
                id: n.attribute("id")?.to_string(),
                href: n.attribute("href")?.to_string(),
                media_type: n.attribute("media-type").unwrap_or("").to_string(),
                properties: n.attribute("properties").unwrap_or("").to_string(),
            })
        })
        .collect()
}

/// Chapter labels from the EPUB3 nav document or the EPUB2 NCX.
fn toc_labels(
    archive: &mut zip::ZipArchive<std::fs::File>,
    opf: &roxmltree::Document,
    manifest: &[Item],
    base: &str,
) -> HashMap<String, String> {
    let mut labels = HashMap::new();

    if let Some(nav) = manifest
        .iter()
        .find(|i| i.properties.split_whitespace().any(|p| p == "nav"))
    {
        if let Ok(doc) = read_entry(archive, &resolve(base, &nav.href)) {
            let dir = resolve(base, &nav.href)
                .rsplit_once('/')
                .map(|(d, _)| d.to_string())
                .unwrap_or_default();
            if let Ok(xml) = roxmltree::Document::parse(&doc) {
                for link in xml.descendants().filter(|n| n.has_tag_name("a")) {
                    let (Some(href), Some(label)) = (link.attribute("href"), link.text()) else {
                        continue;
                    };
                    let label = label.trim();
                    if label.is_empty() {
                        continue;
                    }
                    labels
                        .entry(resolve(&dir, href))
                        .or_insert_with(|| label.to_string());
                }
            }
        }
    }

    let ncx = manifest.iter().find(|i| {
        i.media_type == "application/x-dtbncx+xml"
            || opf
                .descendants()
                .find(|n| n.has_tag_name("spine"))
                .and_then(|s| s.attribute("toc"))
                .is_some_and(|toc| toc == i.id)
    });
    if let Some(ncx) = ncx {
        if let Ok(doc) = read_entry(archive, &resolve(base, &ncx.href)) {
            let dir = resolve(base, &ncx.href)
                .rsplit_once('/')
                .map(|(d, _)| d.to_string())
                .unwrap_or_default();
            if let Ok(xml) = roxmltree::Document::parse(&doc) {
                for point in xml.descendants().filter(|n| n.has_tag_name("navPoint")) {
                    let label = point
                        .children()
                        .find(|n| n.has_tag_name("navLabel"))
                        .and_then(|n| n.descendants().find(|x| x.has_tag_name("text")))
                        .and_then(|n| n.text())
                        .map(str::trim)
                        .filter(|t| !t.is_empty());
                    let src = point
                        .children()
                        .find(|n| n.has_tag_name("content"))
                        .and_then(|n| n.attribute("src"));
                    if let (Some(label), Some(src)) = (label, src) {
                        labels
                            .entry(resolve(&dir, src))
                            .or_insert_with(|| label.to_string());
                    }
                }
            }
        }
    }

    labels
}

/// First heading in the document.
fn doc_heading(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    doc.descendants()
        .find(|n| {
            n.is_element()
                && matches!(n.tag_name().name(), "h1" | "h2" | "h3")
                && n.text().is_some_and(|t| !t.trim().is_empty())
        })
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
}

/// The document `<title>` element.
fn doc_title(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    doc.descendants()
        .find(|n| n.has_tag_name("title"))
        .and_then(|n| n.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// True when a heading is really the book title (a title page, not a chapter).
fn mentions_book(title: &str, book_title: &str) -> bool {
    if book_title.is_empty() {
        return false;
    }
    let title = title.to_lowercase();
    let book_title = book_title.to_lowercase();
    title == book_title || title.contains(&book_title)
}

fn is_front_matter(title: &str) -> bool {
    let title = title.trim().to_ascii_lowercase();
    matches!(
        title.as_str(),
        "cover" | "title page" | "table of contents" | "contents" | "copyright"
    ) || title.starts_with("table of contents")
}

/// Join an href to a base directory, resolving `.` and `..`, dropping any
/// fragment, and decoding `%20`-style escapes.
fn resolve(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let href = percent_decode(href);
    let mut parts: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for segment in href.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn read_entry(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String> {
    let mut entry = archive.by_name(name)?;
    let mut buf = String::new();
    entry.read_to_string(&mut buf)?;
    Ok(buf)
}

fn find_rootfile(container: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(container).ok()?;
    doc.descendants()
        .find(|n| n.has_tag_name("rootfile"))
        .and_then(|n| n.attribute("full-path"))
        .map(str::to_string)
}

/// Decode `%20`-style escapes in OPF hrefs.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_handles_relative_paths_and_fragments() {
        assert_eq!(resolve("OEBPS", "text/ch1.xhtml"), "OEBPS/text/ch1.xhtml");
        assert_eq!(
            resolve("OEBPS/text", "../images/x.png"),
            "OEBPS/images/x.png"
        );
        assert_eq!(
            resolve("OEBPS", "chapter%20one.xhtml#top"),
            "OEBPS/chapter one.xhtml"
        );
        assert_eq!(resolve("", "./a/b.xhtml"), "a/b.xhtml");
    }

    #[test]
    fn front_matter_titles() {
        assert!(is_front_matter("Cover"));
        assert!(is_front_matter("Table of Contents"));
        assert!(is_front_matter("  CONTENTS "));
        assert!(!is_front_matter("Introduction"));
    }

    #[test]
    fn book_title_matches_variants() {
        assert!(mentions_book(
            "Calibre Quick Start Guide",
            "Quick Start Guide"
        ));
        assert!(mentions_book("quick start guide", "Quick Start Guide"));
        assert!(!mentions_book("Introduction", "Quick Start Guide"));
        assert!(!mentions_book("Anything", ""));
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%2G"), "%2G");
    }
}
