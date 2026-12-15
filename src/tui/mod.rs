use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Gauge, List, ListItem, ListState, Paragraph};
use ratatui::Frame;

use crate::config::{self, Config};
use crate::progress::{self, Store};
use crate::text::{self, Text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Help,
    Goto,
    Search,
    Chapters,
    Changed,
}

struct App {
    cfg: Config,
    text: Text,
    index: usize,
    wpm: u32,
    chunk: usize,
    playing: bool,
    mode: Mode,
    input: String,
    path: PathBuf,
    store: Store,
    last_save: Instant,
    saved_index: usize,
    deadline: Instant,
    accent: Color,
    quit: bool,
    chapter_sel: usize,
}

pub fn run(path: PathBuf, cfg: Config, store: Store) -> Result<()> {
    let text = crate::extract::load(&path, cfg.cleanup)?;
    if text.is_empty() {
        anyhow::bail!("{}: no words to read", path.display());
    }

    let entry = store.get(&path).cloned();
    let meta = progress::file_meta(&path);
    let index = entry
        .as_ref()
        .map(|e| e.index)
        .unwrap_or(0)
        .min(text.len() - 1);
    let changed = entry
        .as_ref()
        .map(|e| (e.mtime, e.size) != meta || e.total != text.len())
        .unwrap_or(false);

    let chapter_sel = entry
        .as_ref()
        .map(|e| e.chapter as usize)
        .unwrap_or(0)
        .min(text.chapters().len().saturating_sub(1));

    let mut app = App {
        wpm: entry.as_ref().map(|e| e.wpm).unwrap_or(cfg.wpm),
        chunk: entry
            .as_ref()
            .map(|e| e.chunk as usize)
            .unwrap_or(cfg.chunk_words)
            .max(1),
        text,
        index,
        playing: !changed,
        mode: if changed { Mode::Changed } else { Mode::Normal },
        input: String::new(),
        path,
        store,
        last_save: Instant::now(),
        saved_index: index,
        deadline: Instant::now() + Duration::from_millis(200),
        accent: config::parse_accent(&cfg.accent),
        quit: false,
        chapter_sel,
        cfg,
    };

    let mut terminal = ratatui::init();
    let _ = terminal.hide_cursor();
    let result = app.run(&mut terminal);
    ratatui::restore();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::cursor::Show);
    result
}

impl App {
    fn run(&mut self, terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
        while !self.quit {
            terminal.draw(|frame| self.draw(frame)).context("draw")?;
            let timeout = if self.playing {
                self.deadline.saturating_duration_since(Instant::now())
            } else {
                Duration::from_millis(250)
            };
            if event::poll(timeout)? {
                if let Event::Key(key) = event::read()? {
                    self.on_key(key);
                    self.deadline = Instant::now() + Duration::from_millis(self.chunk_delay());
                }
            } else if self.playing {
                self.advance();
                self.deadline = Instant::now() + Duration::from_millis(self.chunk_delay());
            }
            self.maybe_autosave();
        }
        self.save();
        Ok(())
    }

    fn chunk_delay(&self) -> u64 {
        self.text
            .delay_ms(self.index, self.chunk, &self.cfg, self.wpm)
    }

    fn advance(&mut self) {
        let end = (self.index + self.chunk).min(self.text.len());
        if end >= self.text.len() {
            self.index = self.text.len() - 1;
            self.playing = false;
        } else {
            self.index = end;
        }
    }

    fn chapter_at(&self, index: usize) -> Option<usize> {
        self.text.chapter_at(index)
    }

    fn jump_chapter(&mut self, forward: bool) {
        if let Some(start) = text::chapter_target(self.text.chapters(), self.index, forward) {
            self.index = start;
        }
    }

    fn seek(&mut self, delta: isize) {
        let max = self.text.len().saturating_sub(1);
        let target = self.index as isize + delta;
        self.index = target.clamp(0, max as isize) as usize;
    }

    fn save(&mut self) {
        self.store.put(progress::entry_for(
            &self.path,
            self.index,
            self.text.len(),
            self.wpm,
            self.chunk as u32,
            self.cfg.orp_position,
            self.text.chapter_at(self.index).unwrap_or(0) as u32,
        ));
        if let Err(err) = progress::save(&self.store) {
            eprintln!("warning: save progress: {err}");
        }
        self.saved_index = self.index;
    }

    fn maybe_autosave(&mut self) {
        if self.last_save.elapsed() >= Duration::from_secs(self.cfg.auto_save_secs.max(1)) {
            if self.index != self.saved_index {
                self.save();
            }
            self.last_save = Instant::now();
        }
    }

    fn on_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit = true;
            return;
        }
        match self.mode {
            Mode::Help => self.mode = Mode::Normal,
            Mode::Goto => match key.code {
                KeyCode::Enter => {
                    if let Some(index) = crate::player::parse_position(&self.input, self.text.len())
                    {
                        self.index = index;
                    }
                    self.input.clear();
                    self.mode = Mode::Normal;
                }
                KeyCode::Esc => {
                    self.input.clear();
                    self.mode = Mode::Normal;
                }
                KeyCode::Backspace => {
                    self.input.pop();
                }
                KeyCode::Char(c) if c.is_ascii_digit() || c == '%' => self.input.push(c),
                _ => {}
            },
            Mode::Search => match key.code {
                KeyCode::Enter => {
                    if let Some(index) = self.text.find_from(&self.input, self.index + 1) {
                        self.index = index;
                    }
                    self.input.clear();
                    self.mode = Mode::Normal;
                }
                KeyCode::Esc => {
                    self.input.clear();
                    self.mode = Mode::Normal;
                }
                KeyCode::Backspace => {
                    self.input.pop();
                }
                KeyCode::Char(c) => self.input.push(c),
                _ => {}
            },
            Mode::Chapters => {
                let count = self.text.chapters().len();
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.chapter_sel = self.chapter_sel.saturating_sub(1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.chapter_sel = (self.chapter_sel + 1).min(count.saturating_sub(1));
                    }
                    KeyCode::Enter => {
                        if let Some(c) = self.text.chapters().get(self.chapter_sel) {
                            self.index = c.start;
                        }
                        self.mode = Mode::Normal;
                    }
                    _ => {}
                }
            }
            Mode::Changed => match key.code {
                KeyCode::Char('r') => {
                    self.index = 0;
                    self.playing = true;
                    self.mode = Mode::Normal;
                    self.save();
                }
                KeyCode::Char('c') => {
                    self.playing = true;
                    self.mode = Mode::Normal;
                }
                KeyCode::Char('q') => self.quit = true,
                _ => {}
            },
            Mode::Normal => self.on_normal_key(key),
        }
    }

    fn on_normal_key(&mut self, key: KeyEvent) {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Char(' ') => self.playing = !self.playing,
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('s') => {
                self.save();
                self.quit = true;
            }
            KeyCode::Char('r') => self.index = 0,
            KeyCode::Char('n') => self.jump_chapter(true),
            KeyCode::Char('p') => self.jump_chapter(false),
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('/') => {
                self.input.clear();
                self.mode = Mode::Search;
            }
            KeyCode::Char('g') => {
                self.input.clear();
                self.mode = Mode::Goto;
            }
            KeyCode::Char('c') => {
                if !self.text.chapters().is_empty() {
                    self.chapter_sel = self.text.chapter_at(self.index).unwrap_or(0);
                    self.mode = Mode::Chapters;
                }
            }
            KeyCode::Char('-') => self.wpm = self.wpm.saturating_sub(10).max(30),
            KeyCode::Char('+') | KeyCode::Char('=') => self.wpm = (self.wpm + 10).min(2000),
            KeyCode::Char('[') => self.chunk = self.chunk.saturating_sub(1).max(1),
            KeyCode::Char(']') => self.chunk = (self.chunk + 1).min(5),
            KeyCode::Left => self.seek(if shift { -10 } else { -1 }),
            KeyCode::Right => self.seek(if shift { 10 } else { 1 }),
            _ => {}
        }
    }

    fn draw(&self, frame: &mut Frame) {
        let area = frame.area();
        if area.width < 24 || area.height < 5 {
            frame.render_widget(
                Paragraph::new("terminal too small")
                    .style(Style::default().fg(Color::DarkGray))
                    .alignment(Alignment::Center),
                area,
            );
            return;
        }
        let chapter_rows = usize::from(!self.text.chapters().is_empty());
        let mut constraints = vec![Constraint::Fill(1), Constraint::Length(1)];
        constraints.resize(2 + chapter_rows, Constraint::Length(1));
        constraints.push(Constraint::Length(1));
        constraints.push(Constraint::Length(1));
        let rows = Layout::vertical(constraints).split(area);

        self.draw_word(frame, rows[0]);
        self.draw_status(frame, rows[1]);
        if chapter_rows == 1 {
            self.draw_chapter(frame, rows[2]);
        }
        let gauge_row = rows[rows.len() - 2];
        let footer_row = rows[rows.len() - 1];
        let ratio = (self.index + 1) as f64 / self.text.len() as f64;
        frame.render_widget(
            Gauge::default()
                .ratio(ratio.min(1.0))
                .gauge_style(Style::default().fg(Color::DarkGray))
                .label(""),
            gauge_row,
        );
        frame.render_widget(
            Paragraph::new("space pause · ←/→ seek · -/+ wpm · n/p chapter · ? help")
                .style(Style::default().fg(Color::DarkGray))
                .alignment(Alignment::Center),
            footer_row,
        );

        match self.mode {
            Mode::Help => self.draw_help(frame, area),
            Mode::Goto => self.draw_input(frame, area, "goto % or word"),
            Mode::Search => self.draw_input(frame, area, "find (/ next)"),
            Mode::Chapters => self.draw_chapters(frame, area),
            Mode::Changed => self.draw_changed(frame, area),
            Mode::Normal => {}
        }
    }

    fn draw_word(&self, frame: &mut Frame, area: Rect) {
        let end = (self.index + self.chunk).min(self.text.len());
        let mut spans: Vec<Span> = Vec::new();
        for i in self.index..end {
            if i > self.index {
                spans.push(Span::raw(" "));
            }
            if i == self.index {
                spans.extend(self.orp_spans(self.text.word(i)));
            } else {
                spans.push(Span::raw(self.text.word(i)));
            }
        }
        let y = area.y + area.height / 2;
        let line_area = Rect {
            y,
            height: 1,
            ..area
        };
        frame.render_widget(
            Paragraph::new(Line::from(spans))
                .alignment(Alignment::Center)
                .style(Style::default().add_modifier(Modifier::BOLD)),
            line_area,
        );
    }

    fn orp_spans<'a>(&self, word: &'a str) -> Vec<Span<'a>> {
        let len = word.chars().count();
        let idx = text::orp_index(len, self.cfg.orp_position);
        let mut bounds = word.char_indices().map(|(i, _)| i).chain([word.len()]);
        let before_end = bounds.nth(idx).unwrap_or(0);
        let focus_end = bounds.next().unwrap_or(word.len());
        vec![
            Span::raw(&word[..before_end]),
            Span::styled(
                &word[before_end..focus_end],
                Style::default().fg(self.accent),
            ),
            Span::raw(&word[focus_end..]),
        ]
    }

    fn draw_status(&self, frame: &mut Frame, area: Rect) {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let percent = (self.index + 1) as f64 / self.text.len() as f64 * 100.0;
        let left = format!("{name}  {}%", percent as u32);
        let right = format!(
            "{}/{}  ·  {} wpm  ·  chunk {}{}",
            self.index + 1,
            self.text.len(),
            self.wpm,
            self.chunk,
            if self.playing { "" } else { "  ·  paused" }
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(left, Style::default().fg(Color::Gray)),
                Span::raw(" "),
                Span::styled(right, Style::default().fg(Color::DarkGray)),
            ])),
            area,
        );
    }

    fn draw_chapter(&self, frame: &mut Frame, area: Rect) {
        let Some(current) = self.chapter_at(self.index) else {
            return;
        };
        let chapters = self.text.chapters();
        let chapter = &chapters[current];
        let text = format!(
            "{}  ·  chapter {}/{}",
            chapter.title,
            current + 1,
            chapters.len()
        );
        frame.render_widget(
            Paragraph::new(text)
                .style(Style::default().fg(Color::DarkGray))
                .alignment(Alignment::Center),
            area,
        );
    }

    fn draw_help(&self, frame: &mut Frame, area: Rect) {
        let popup = centered(area, 62, 14);
        frame.render_widget(Clear, popup);
        let lines = vec![
            Line::from("Keybinds"),
            Line::from(""),
            Line::from("space    pause / resume"),
            Line::from("← / →    ±1 word    shift: ±10 words"),
            Line::from("- / +    words per minute"),
            Line::from("[ / ]    chunk size (words on screen)"),
            Line::from("g        goto percentage or word number"),
            Line::from("/        find text"),
            Line::from("c        chapter list"),
            Line::from("n / p    next / previous chapter"),
            Line::from("r        restart from the beginning"),
            Line::from("s        save and quit"),
            Line::from("q        quit (progress is kept)"),
            Line::from("?        this help"),
        ];
        frame.render_widget(
            Paragraph::new(lines).block(Block::bordered().title("help")),
            popup,
        );
    }

    fn draw_input(&self, frame: &mut Frame, area: Rect, title: &str) {
        let popup = centered(area, 40, 3);
        frame.render_widget(Clear, popup);
        let text = format!("> {}_", self.input);
        frame.render_widget(
            Paragraph::new(text).block(Block::bordered().title(title)),
            popup,
        );
    }

    fn draw_chapters(&self, frame: &mut Frame, area: Rect) {
        let chapters = self.text.chapters();
        let popup = centered(area, 60, (chapters.len() as u16 + 3).min(area.height));
        frame.render_widget(Clear, popup);
        let items: Vec<ListItem> = chapters
            .iter()
            .map(|c| ListItem::new(c.title.clone()))
            .collect();
        let mut state = ListState::default();
        state.select(Some(self.chapter_sel));
        let list = List::new(items).highlight_style(
            Style::default()
                .fg(self.accent)
                .add_modifier(Modifier::BOLD),
        );
        frame.render_stateful_widget(
            list.block(Block::bordered().title("chapters · enter jump · esc")),
            popup,
            &mut state,
        );
    }

    fn draw_changed(&self, frame: &mut Frame, area: Rect) {
        let popup = centered(area, 50, 6);
        frame.render_widget(Clear, popup);
        let lines = vec![
            Line::from("This file changed since you last read it."),
            Line::from(""),
            Line::from("r  restart from the beginning"),
            Line::from("c  continue at the saved position"),
            Line::from("q  quit"),
        ];
        frame.render_widget(
            Paragraph::new(lines).block(Block::bordered().title("file changed")),
            popup,
        );
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

/// Minimal recents launcher. Returns the chosen path.
pub fn launcher(store: &Store) -> Result<Option<PathBuf>> {
    let recents = store.recents(20);
    let items: Vec<ListItem> = recents
        .iter()
        .map(|e| {
            let name = std::path::Path::new(&e.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| e.path.clone());
            let percent = if e.total > 0 {
                (e.index + 1) as f64 / e.total as f64 * 100.0
            } else {
                0.0
            };
            ListItem::new(format!("{name:<32} {:>3.0}%", percent))
        })
        .collect();

    let mut state = ListState::default();
    state.select(Some(0));
    let mut input: Option<String> = None;
    let mut choice: Option<PathBuf> = None;

    {
        let mut terminal = ratatui::init();
        let _ = terminal.hide_cursor();
        let result = (|| -> Result<()> {
            loop {
                terminal.draw(|frame| {
                    let area = frame.area();
                    if area.width < 24 || area.height < 4 {
                        frame.render_widget(
                            Paragraph::new("terminal too small")
                                .style(Style::default().fg(Color::DarkGray))
                                .alignment(Alignment::Center),
                            area,
                        );
                        return;
                    }
                    let rows = Layout::vertical([
                        Constraint::Length(1),
                        Constraint::Fill(1),
                        Constraint::Length(1),
                    ])
                    .split(area);
                    let header = if recents.is_empty() {
                        "no recent files — press / to open a path · q quit".to_string()
                    } else {
                        "recents — enter open · / type a path · q quit".to_string()
                    };
                    frame.render_widget(
                        Paragraph::new(header).style(Style::default().fg(Color::DarkGray)),
                        rows[0],
                    );
                    let mut list = List::new(items.clone());
                    list = list.highlight_style(
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                    );
                    frame.render_stateful_widget(list, rows[1], &mut state);
                    frame.render_widget(
                        Paragraph::new("↑/↓ select · enter open · / open a path")
                            .style(Style::default().fg(Color::DarkGray))
                            .alignment(Alignment::Center),
                        rows[2],
                    );
                    if let Some(buf) = &input {
                        frame.render_widget(
                            Paragraph::new(format!("path: {buf}_"))
                                .block(Block::bordered().title("open")),
                            centered(area, area.width.saturating_sub(4), 3),
                        );
                    }
                })?;
                if !event::poll(Duration::from_millis(250))? {
                    continue;
                }
                let Event::Key(key) = event::read()? else {
                    continue;
                };
                if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    return Ok(());
                }
                if let Some(buf) = input.as_mut() {
                    match key.code {
                        KeyCode::Enter => {
                            if buf.trim().is_empty() {
                                continue;
                            }
                            choice = Some(expand_path(buf));
                            return Ok(());
                        }
                        KeyCode::Esc => input = None,
                        KeyCode::Backspace => {
                            buf.pop();
                        }
                        KeyCode::Char(c) => buf.push(c),
                        _ => {}
                    }
                    continue;
                }
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                    KeyCode::Char('/') => input = Some(String::new()),
                    KeyCode::Up => {
                        let sel = state.selected().unwrap_or(0);
                        state.select(Some(sel.saturating_sub(1)));
                    }
                    KeyCode::Down => {
                        let sel = state.selected().unwrap_or(0);
                        let max = recents.len().saturating_sub(1);
                        state.select(Some((sel + 1).min(max)));
                    }
                    KeyCode::Enter => {
                        if recents.is_empty() {
                            input = Some(String::new());
                            continue;
                        }
                        if let Some(sel) = state.selected() {
                            if let Some(entry) = recents.get(sel) {
                                choice = Some(PathBuf::from(&entry.path));
                            }
                            return Ok(());
                        }
                    }
                    _ => {}
                }
            }
        })();
        ratatui::restore();
        let _ = crossterm::execute!(std::io::stdout(), crossterm::cursor::Show);
        result?;
    }
    Ok(choice)
}

fn expand_path(raw: &str) -> PathBuf {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(raw)
}
