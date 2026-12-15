use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use clap::{CommandFactory, Parser, Subcommand};

mod config;
mod extract;
mod player;
mod progress;
mod text;
mod tui;

#[derive(Parser)]
#[command(
    name = "rsvp-tui",
    version,
    about = "Read text fast with RSVP: one word (or a few) at a time.",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// File to read (txt, md, html, epub, pdf, docx, odt, rtf, ...)
    file: Option<PathBuf>,

    /// Continue the most recently read file from where you stopped
    #[arg(short = 'c', long = "continue", conflicts_with = "file")]
    continue_last: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Read headlessly in the terminal
    Read {
        file: PathBuf,
        /// Start at a word number or percentage, e.g. 250 or 40%
        #[arg(long)]
        from: Option<String>,
        /// Stop at a word number or percentage
        #[arg(long)]
        to: Option<String>,
        /// Words per minute (30-2000)
        #[arg(long, value_parser = clap::value_parser!(u32).range(30..=2000))]
        wpm: Option<u32>,
        /// Print every word immediately (no delays, no colour)
        #[arg(long)]
        no_pause: bool,
        /// Ignore the saved position and start from the beginning
        #[arg(long)]
        start: bool,
    },
    /// Show saved reading positions
    Progress { file: Option<PathBuf> },
    /// Forget the saved position for a file
    Reset { file: PathBuf },
    /// Manage the configuration file
    Config {
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the config file path
    Path,
    /// Open the config file in $EDITOR
    Edit,
    /// Create the default config file
    Init,
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    let mut cfg = config::load();
    let mut store = progress::load();

    match cli.command {
        Some(Command::Read {
            file,
            from,
            to,
            wpm,
            no_pause,
            start,
        }) => {
            let text = extract::load(&file, cfg.cleanup)?;
            if text.is_empty() {
                bail!("{}: no words to read", file.display());
            }
            if let Some(wpm) = wpm {
                cfg.wpm = wpm;
            } else if !start {
                if let Some(entry) = store.get(&file) {
                    cfg.wpm = entry.wpm;
                }
            }
            let saved = if start {
                0
            } else {
                store.get(&file).map(|e| e.index).unwrap_or(0)
            };
            let from = match from {
                Some(raw) => player::parse_position(&raw, text.len())
                    .ok_or_else(|| anyhow::anyhow!("invalid --from position `{raw}`"))?,
                None => saved.min(text.len() - 1),
            };
            let to = match to {
                Some(raw) => Some(
                    player::parse_position(&raw, text.len())
                        .ok_or_else(|| anyhow::anyhow!("invalid --to position `{raw}`"))?
                        + 1,
                ),
                None => None,
            };
            let opts = player::ReadOptions {
                from,
                to,
                wpm: cfg.wpm,
                no_pause,
                save: true,
            };
            let index = player::read_headless(&file, &text, &cfg, opts, &mut store)?;
            let chapter = text.chapter_at(index).unwrap_or(0) as u32;
            store.put(progress::entry_for(
                &file,
                index,
                text.len(),
                cfg.wpm,
                cfg.chunk_words.max(1) as u32,
                cfg.orp_position,
                chapter,
            ));
            if let Err(err) = progress::save(&store) {
                eprintln!("warning: save progress: {err:#}");
            }
        }
        Some(Command::Progress { file }) => match file {
            Some(file) => match store.get(&file) {
                Some(entry) => print_entry(entry),
                None => println!("no saved position for {}", file.display()),
            },
            None => {
                let entries = store.recents(usize::MAX);
                if entries.is_empty() {
                    println!("no reading history yet");
                }
                for entry in &entries {
                    print_entry(entry);
                }
                if !entries.is_empty() {
                    print_summary(&entries);
                }
            }
        },
        Some(Command::Reset { file }) => {
            let key = progress::Store::key(&file);
            if store.files.remove(&key).is_some() {
                progress::save(&store)?;
                println!("forgot position for {}", file.display());
            } else {
                println!("no saved position for {}", file.display());
            }
        }
        Some(Command::Config { command }) => match command.unwrap_or(ConfigCommand::Path) {
            ConfigCommand::Path => println!("{}", config::config_path().display()),
            ConfigCommand::Edit => config::edit()?,
            ConfigCommand::Init => println!("{}", config::init()?.display()),
        },
        None => match cli.file {
            Some(file) => tui::run(file, cfg, store)?,
            None => {
                if cli.continue_last {
                    let Some(entry) = progress::most_recent(&store) else {
                        bail!("no reading history yet; usage: rsvp-tui <file>");
                    };
                    let saved = Path::new(&entry.path);
                    if saved.is_relative() {
                        bail!(
                            "saved path `{}` is relative; open the file once with `rsvp-tui <file>` to refresh it",
                            saved.display()
                        );
                    }
                    let path = progress::absolute(saved);
                    if !std::io::stdout().is_terminal() {
                        bail!(
                            "--continue needs a terminal; use `rsvp-tui read {}`",
                            path.display()
                        );
                    }
                    tui::run(path, cfg, store)?;
                } else if std::io::stdout().is_terminal() {
                    if let Some(file) = tui::launcher(&store)? {
                        tui::run(file, cfg, store)?;
                    }
                } else {
                    let _ = Cli::command().print_help();
                    let _ = writeln!(std::io::stdout());
                }
            }
        },
    }
    Ok(())
}

fn print_entry(entry: &progress::Entry) {
    let percent = if entry.total > 0 {
        (entry.index + 1) as f64 / entry.total as f64 * 100.0
    } else {
        0.0
    };
    println!(
        "{:>3.0}%  {:>6}/{:<6}  {:>4} wpm  {}",
        percent,
        entry.index + 1,
        entry.total,
        entry.wpm,
        entry.path
    );
}

/// One-line summary: total words finished across all files.
fn print_summary(entries: &[&progress::Entry]) {
    let done: usize = entries.iter().map(|e| (e.index + 1).min(e.total)).sum();
    let total: usize = entries.iter().map(|e| e.total).sum();
    // Weighted average: sum of word-time over sum of words, ignoring entries
    // with no wpm so a single unset value cannot dominate.
    let timed: Vec<&&progress::Entry> = entries.iter().filter(|e| e.wpm > 0).collect();
    let seconds: f64 = timed
        .iter()
        .map(|e| (e.index + 1).min(e.total) as f64 / e.wpm as f64 * 60.0)
        .sum();
    let words: usize = timed.iter().map(|e| (e.index + 1).min(e.total)).sum();
    println!();
    if words > 0 && seconds > 0.0 {
        let avg_wpm = words as f64 / (seconds / 60.0);
        let spent = if seconds < 60.0 {
            "<1 min".to_string()
        } else {
            format!("{:.0} min", seconds / 60.0)
        };
        println!(
            "{} files · {done} of {total} words read · avg {avg_wpm:.0} wpm · {spent}",
            entries.len()
        );
    } else {
        println!("{} files · {done} of {total} words read", entries.len());
    }
}
