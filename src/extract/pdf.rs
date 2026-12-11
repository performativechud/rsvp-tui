use std::path::Path;

use anyhow::{Context, Result};

pub fn extract(path: &Path) -> Result<String> {
    let data = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let raw = pdf_extract::extract_text_from_mem(&data)
        .with_context(|| format!("extract PDF text from {}", path.display()))?;
    if raw.trim().chars().count() > 32 {
        return Ok(raw);
    }
    // Too little text: the pure-Rust parser may be missing a text layer. Fall
    // back to poppler's pdftotext when it happens to be installed.
    if let Ok(output) = std::process::Command::new("pdftotext")
        .arg("-q")
        .arg(path)
        .arg("-")
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            if text.trim().chars().count() > raw.trim().chars().count() {
                return Ok(text);
            }
        }
    }
    Ok(raw)
}
