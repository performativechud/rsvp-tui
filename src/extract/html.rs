use std::path::Path;

use anyhow::{Context, Result};
use html2text::render::TrivialDecorator;

pub fn extract(path: &Path) -> Result<String> {
    let raw = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let text = html2text::from_read_with_decorator(raw.as_slice(), 80, TrivialDecorator::new())
        .with_context(|| format!("convert HTML from {}", path.display()))?;
    Ok(text)
}
