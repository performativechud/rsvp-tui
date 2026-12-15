use std::io::{IsTerminal, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::config::Config;
use crate::progress::{self, Store};
use crate::text::Text;

pub struct ReadOptions {
    pub from: usize,
    pub to: Option<usize>,
    pub wpm: u32,
    pub no_pause: bool,
    pub save: bool,
}

/// Advance through the text on the terminal, one chunk per tick.
/// Returns the index the reader stopped on.
pub fn read_headless(
    path: &Path,
    text: &Text,
    cfg: &Config,
    opts: ReadOptions,
    store: &mut Store,
) -> Result<usize> {
    let chunk_size = cfg.chunk_words.max(1);
    let tty = std::io::stdout().is_terminal();
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let mut index = opts.from.min(text.len().saturating_sub(1));
    let stop = opts.to.unwrap_or(text.len()).min(text.len());
    if index >= stop {
        return Ok(index);
    }

    if opts.no_pause {
        // Dump mode: no timing, just the text. Useful for piping and for
        // checking what was extracted. Streamed, not buffered in one string.
        for i in index..stop {
            if i > index {
                if text.paragraph_end(i - 1) {
                    out.write_all(b"\n\n")?;
                } else {
                    out.write_all(b" ")?;
                }
            }
            out.write_all(text.word(i).as_bytes())?;
        }
        out.write_all(b"\n")?;
        out.flush()?;
        return Ok(stop);
    }

    let mut last_save = Instant::now();
    let mut next = Instant::now();

    while index < stop {
        let end = (index + chunk_size).min(text.len());
        let delay = Duration::from_millis(text.delay_ms(index, chunk_size, cfg, opts.wpm));
        if tty {
            out.write_all(b"\r")?;
        }
        for i in index..end {
            if i > index {
                out.write_all(b" ")?;
            }
            out.write_all(text.word(i).as_bytes())?;
        }

        if tty {
            out.write_all(b"\x1b[K")?;
            out.flush()?;
        } else {
            out.write_all(b"\n")?;
            out.flush()?;
        }

        index = end;
        next += delay;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now.duration_since(next) > Duration::from_secs(1) {
            // Fell far behind (debugger, suspend): resync instead of bursting.
            next = now;
        }

        if opts.save && last_save.elapsed() >= Duration::from_secs(cfg.auto_save_secs.max(1)) {
            store.put(progress::entry_for(
                path,
                index,
                text.len(),
                opts.wpm,
                chunk_size as u32,
                cfg.orp_position,
                0,
            ));
            let _ = progress::save(store);
            last_save = Instant::now();
        }
    }

    if tty {
        writeln!(out)?;
    }
    Ok(index)
}

/// Parse a position that is either a word number (1-based) or a percentage.
pub fn parse_position(raw: &str, total: usize) -> Option<usize> {
    let raw = raw.trim();
    if let Some(pct) = raw.strip_suffix('%') {
        let value: f64 = pct.parse().ok()?;
        let idx = (value / 100.0 * total as f64) as usize;
        return Some(idx.min(total.saturating_sub(1)));
    }
    let number: usize = raw.parse().ok()?;
    Some(number.saturating_sub(1).min(total.saturating_sub(1)))
}
