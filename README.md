# rsvp-tui

[![CI](https://github.com/performativechud/rsvp-tui/actions/workflows/ci.yml/badge.svg)](https://github.com/performativechud/rsvp-tui/actions/workflows/ci.yml)

Speed reading in the terminal: one word (or a few) at a time, RSVP style.
Reads plain text, Markdown, HTML, EPUB, PDF, DOCX, ODT, and RTF. Remembers
where you stopped in every file.

![rsvp-tui demo](demo.gif)

## Install

```sh
cargo install --git https://github.com/performativechud/rsvp-tui
# or from a local clone
cargo install --path .
# or
make install
```

## Use

```sh
rsvp-tui book.epub      # TUI, resumes where you left off
rsvp-tui --continue     # resume the most recently read file
rsvp-tui read book.pdf  # headless, same speed, no TUI
rsvp-tui progress       # saved positions for every file, plus a totals line
rsvp-tui reset book.epub # forget the saved position
rsvp-tui config init    # write the default config
```

`rsvp-tui` with no arguments opens a recents list when stdout is a terminal.
Press `/` to open any file by path, or `enter` on an empty list to type a path.

### Headless flags

```
--from <word|40%>   start position
--to <word|40%>     stop position
--wpm <n>           words per minute for this run
--no-pause          dump the text immediately (useful for piping)
--start             ignore the saved position
```

## Keys

| Key | Action |
| --- | --- |
| `space` | pause / resume |
| `←` / `→` | ±1 word (`shift`: ±10) |
| `-` / `+` | change WPM |
| `[` / `]` | chunk size |
| `g` | goto percentage or word |
| `/` | find text (wraps from current position) |
| `c` | chapter list (EPUB / Markdown) |
| `n` / `p` | next / previous chapter (EPUB) |
| `r` | restart |
| `s` | save and quit |
| `q` | quit |
| `?` | help |

## Config

`~/.config/rsvp-tui/config.toml` (or `$XDG_CONFIG_HOME/rsvp-tui/config.toml`):

```toml
wpm = 300
chunk_words = 1
pause_punctuation = 1.6
pause_long_word = 1.4
pause_paragraph = 2.0
long_word_chars = 8
orp_position = 0.35
accent = "cyan"
auto_save_secs = 5
cleanup = true
```

CLI flags override the config. Progress lives in the platform state directory
(`~/.local/state/rsvp-tui/progress.toml` on Linux), or under
`$XDG_STATE_HOME` when it is set. Progress writes are atomic.

## Notes

- Markdown files are read with heading, emphasis, code and list markers
  stripped, so only prose is shown.
- PDF extraction uses a pure-Rust parser, then falls back to `pdftotext` when
  installed. Scanned PDFs have no text layer and need OCR; they fail with a
  clear message.
- EPUB extraction is done directly from the zip container, keeps paragraph
  breaks, and exposes chapter titles from the book's TOC (falling back to
  headings): `n` / `p` jump between chapters. Cover and contents pages are
  skipped when the book names a first real chapter.
- The cleaned text is held in memory alongside compact word ranges: about
  5× the file size, and extraction is linear. A 45 MB log peaks around
  250 MB and finishes in under a second. Books (a few MB) are trivial.
- Regenerate the demo GIF with `python3 scripts/demo-gif.py` (needs `tmux`,
  Pillow, and a monospace font). It drives the real binary in a detached tmux
  session, so no browser or display server is required.

## License

MIT