use crate::config::Config;

/// A word is a byte range into the cleaned text plus one flag.
/// Keeping ranges (not owned strings) is what makes big files readable.
#[derive(Debug, Clone)]
pub(crate) struct Word {
    start: u32,
    /// End offset, with the top bit marking a paragraph end.
    end: u32,
}

const PARAGRAPH_FLAG: u32 = 1 << 31;

impl Word {
    fn new(start: u32, end: u32, paragraph_end: bool) -> Self {
        Self {
            start,
            end: if paragraph_end {
                end | PARAGRAPH_FLAG
            } else {
                end
            },
        }
    }

    fn start(&self) -> usize {
        self.start as usize
    }

    fn end(&self) -> usize {
        (self.end & !PARAGRAPH_FLAG) as usize
    }

    fn paragraph_end(&self) -> bool {
        self.end & PARAGRAPH_FLAG != 0
    }
}

#[derive(Debug, Clone)]
pub struct Chapter {
    pub title: String,
    /// Index of the first word in this chapter.
    pub start: usize,
}

/// Cleaned text, word ranges, and chapter starts.
pub struct Text {
    source: String,
    words: Vec<Word>,
    chapters: Vec<Chapter>,
}

/// Start word index of the chapter after/before the one containing `index`.
pub fn chapter_target(chapters: &[Chapter], index: usize, forward: bool) -> Option<usize> {
    let current = chapters.iter().rposition(|c| c.start <= index)?;
    let target = if forward {
        chapters.get(current + 1)
    } else {
        current.checked_sub(1).and_then(|i| chapters.get(i))
    };
    target.map(|c| c.start)
}

impl Text {
    pub(crate) fn new(source: String, words: Vec<Word>, chapters: Vec<Chapter>) -> Self {
        Self {
            source,
            words,
            chapters,
        }
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn word(&self, index: usize) -> &str {
        match self.words.get(index) {
            Some(w) => &self.source[w.start()..w.end()],
            None => "",
        }
    }

    pub fn paragraph_end(&self, index: usize) -> bool {
        self.words.get(index).is_some_and(Word::paragraph_end)
    }

    pub fn chapters(&self) -> &[Chapter] {
        &self.chapters
    }

    pub fn chapter_at(&self, index: usize) -> Option<usize> {
        self.chapters.iter().rposition(|c| c.start <= index)
    }

    /// First word at or after `from` (wrapping) that contains `query`.
    /// Matches inside a single word; phrases spanning words are not matched.
    pub fn find_from(&self, query: &str, from: usize) -> Option<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() || self.words.is_empty() {
            return None;
        }
        let from = from.min(self.words.len());
        (from..self.words.len())
            .chain(0..from)
            .find(|&i| self.word(i).to_lowercase().contains(&query))
    }

    /// How much longer to hold the chunk starting at `index` on screen.
    fn pause_multiplier(&self, index: usize, chunk: usize, cfg: &Config) -> f64 {
        let end = (index + chunk).min(self.words.len());
        if let Some(last) = self.words[..end].last() {
            if last.paragraph_end() {
                return cfg.pause_paragraph;
            }
            if self
                .word(end - 1)
                .chars()
                .any(|c| matches!(c, '.' | '!' | '?' | ';' | ':'))
            {
                return cfg.pause_punctuation;
            }
        }
        let longest = (index..end)
            .map(|i| self.word(i).chars().count())
            .max()
            .unwrap_or(0);
        if longest > cfg.long_word_chars {
            cfg.pause_long_word
        } else {
            1.0
        }
    }

    /// Delay in milliseconds for the chunk starting at `index`.
    pub fn delay_ms(&self, index: usize, chunk: usize, cfg: &Config, wpm: u32) -> u64 {
        let end = (index + chunk).min(self.words.len());
        let count = end.saturating_sub(index).max(1);
        let base = count as f64 * 60_000.0 / wpm.max(1) as f64;
        (base * self.pause_multiplier(index, chunk, cfg)) as u64
    }
}

/// Normalise extracted text: unify line endings, rejoin hyphenated line
/// breaks, collapse intra-paragraph whitespace, and keep paragraph breaks.
pub fn cleanup(raw: &str) -> String {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut out = String::with_capacity(raw.len());
    let mut paragraph_break = false;

    for raw_line in raw.split(['\n', '\r']) {
        let line = raw_line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            paragraph_break = true;
            continue;
        }
        // Rejoin "inter-\nnational" only when the next line continues a word.
        if !paragraph_break
            && out.ends_with('-')
            && line
                .chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() && !c.is_uppercase())
        {
            out.pop();
            out.push_str(&line);
            continue;
        }
        if !out.is_empty() {
            out.push_str(if paragraph_break { "\n\n" } else { " " });
        }
        paragraph_break = false;
        out.push_str(&line);
    }
    out
}

/// Find word ranges in `text`, with all offsets shifted by `base`.
pub(crate) fn tokenize(text: &str, base: usize) -> Vec<Word> {
    // Exact count avoids the doubling growth that doubles peak memory.
    let mut words = Vec::with_capacity(text.split_whitespace().count());
    let mut pos = 0;
    while pos < text.len() {
        let end = text[pos..]
            .find("\n\n")
            .map(|i| pos + i)
            .unwrap_or(text.len());
        let paragraph = &text[pos..end];
        let mut cursor = 0;
        let mut found = 0;
        while let Some(offset) = paragraph[cursor..].find(|c: char| !c.is_whitespace()) {
            let start = cursor + offset;
            let len = paragraph[start..]
                .find(char::is_whitespace)
                .unwrap_or(paragraph.len() - start);
            words.push(Word::new(
                (base + pos + start) as u32,
                (base + pos + start + len) as u32,
                false,
            ));
            cursor = start + len;
            found += 1;
        }
        if found > 0 {
            if let Some(last) = words.last_mut() {
                last.end |= PARAGRAPH_FLAG;
            }
        }
        pos = if end < text.len() {
            end + 2
        } else {
            text.len()
        };
    }
    words
}

/// Index of the optimal recognition point letter inside a word.
pub fn orp_index(len: usize, fraction: f64) -> usize {
    if len == 0 {
        return 0;
    }
    let idx = (len as f64 * fraction).floor() as usize;
    idx.min(len - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_from(raw: &str) -> Text {
        let source = cleanup(raw);
        let words = tokenize(&source, 0);
        Text::new(source, words, Vec::new())
    }

    #[test]
    fn rejoins_hyphenated_lines() {
        assert_eq!(cleanup("inter-\nnational"), "international");
    }

    #[test]
    fn single_newline_becomes_space() {
        assert_eq!(cleanup("hello\nworld"), "hello world");
    }

    #[test]
    fn blank_line_is_paragraph() {
        assert_eq!(cleanup("a\n\nb"), "a\n\nb");
    }

    #[test]
    fn tokenize_splits_and_marks_paragraphs() {
        let text = text_from("one two\n\nthree");
        assert_eq!(text.len(), 3);
        assert_eq!(text.word(1), "two");
        assert!(text.words[1].paragraph_end());
        assert!(!text.words[0].paragraph_end());
        assert!(text.words[2].paragraph_end());
    }

    #[test]
    fn tokenize_handles_unicode_offsets() {
        let text = text_from("日本語 words — here");
        assert_eq!(text.word(0), "日本語");
        assert_eq!(text.word(1), "words");
        assert_eq!(text.word(2), "—");
        assert_eq!(text.word(3), "here");
    }

    #[test]
    fn tokenize_with_base_offset() {
        let words = tokenize("alpha beta", 100);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].start(), 100);
        assert_eq!(words[1].start(), 106);
    }

    #[test]
    fn orp_positions() {
        assert_eq!(orp_index(1, 0.35), 0);
        assert_eq!(orp_index(3, 0.35), 1);
        assert_eq!(orp_index(6, 0.35), 2);
        assert_eq!(orp_index(10, 0.35), 3);
    }

    #[test]
    fn punctuation_pauses_longer() {
        let cfg = Config::default();
        let punc = text_from("end. next");
        let plain = text_from("end next");
        assert!(punc.delay_ms(0, 1, &cfg, 300) > plain.delay_ms(0, 1, &cfg, 300));
    }

    #[test]
    fn paragraph_pauses_longest() {
        let cfg = Config::default();
        let para = text_from("one\n\ntwo");
        let plain = text_from("one two");
        assert!(para.delay_ms(0, 1, &cfg, 300) > plain.delay_ms(0, 1, &cfg, 300));
    }

    #[test]
    fn chunk_delay_scales_with_chunk_size() {
        let cfg = Config::default();
        let text = text_from("a b c");
        assert!(text.delay_ms(0, 2, &cfg, 300) > text.delay_ms(0, 1, &cfg, 300));
    }

    #[test]
    fn word_out_of_range_is_empty() {
        let text = text_from("one");
        assert_eq!(text.word(9), "");
    }

    #[test]
    fn find_from_matches_and_wraps() {
        let text = text_from("alpha beta gamma");
        assert_eq!(text.find_from("gamma", 0), Some(2));
        assert_eq!(text.find_from("GAMMA", 0), Some(2));
        assert_eq!(text.find_from("alpha", 1), Some(0));
        assert_eq!(text.find_from("missing", 0), None);
        assert_eq!(text.find_from("", 0), None);
    }
}

#[cfg(test)]
mod chapter_tests {
    use super::*;

    fn chapters() -> Vec<Chapter> {
        vec![
            Chapter {
                title: "One".into(),
                start: 0,
            },
            Chapter {
                title: "Two".into(),
                start: 10,
            },
            Chapter {
                title: "Three".into(),
                start: 20,
            },
        ]
    }

    #[test]
    fn jumps_between_chapters() {
        let c = chapters();
        assert_eq!(chapter_target(&c, 5, true), Some(10));
        assert_eq!(chapter_target(&c, 12, true), Some(20));
        assert_eq!(chapter_target(&c, 12, false), Some(0));
        assert_eq!(chapter_target(&c, 25, false), Some(10));
    }

    #[test]
    fn stops_at_ends() {
        let c = chapters();
        assert_eq!(chapter_target(&c, 25, true), None);
        assert_eq!(chapter_target(&c, 0, false), None);
    }
}
