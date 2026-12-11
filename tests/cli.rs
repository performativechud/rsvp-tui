use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn state_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rsvp-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rsvp(state: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rsvp-tui"));
    cmd.env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", state.join("config"))
        .env_remove("EDITOR");
    cmd
}

fn run(mut cmd: Command) -> Output {
    cmd.output().expect("run rsvp")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn reads_plain_text_headlessly() {
    let state = state_dir("plain");
    let out = run({
        let mut c = rsvp(&state);
        c.args([
            "read",
            fixture("sample.txt").to_str().unwrap(),
            "--no-pause",
            "--start",
        ]);
        c
    });
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("Hello reader."), "{text}");
    assert!(text.contains("Second paragraph here."), "{text}");
}

#[test]
fn extracts_every_supported_format() {
    let cases = [
        ("sample.md", "bold"),
        ("utf16.txt", "UTF sixteen text works."),
        ("sample.html", "First paragraph of html."),
        ("sample.rtf", "Second rtf paragraph."),
        ("sample.docx", "Second docx paragraph."),
        ("sample.odt", "First odt paragraph."),
        ("sample.epub", "Second epub paragraph."),
        ("encoded.epub", "Encoded href chapter text."),
    ];
    let state = state_dir("formats");
    for (name, needle) in cases {
        let mut c = rsvp(&state);
        c.args([
            "read",
            fixture(name).to_str().unwrap(),
            "--no-pause",
            "--start",
        ]);
        let out = run(c);
        assert!(
            out.status.success(),
            "{name} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = stdout(&out);
        assert!(text.contains(needle), "{name} missing `{needle}`: {text}");
    }
}

#[test]
fn broken_pdf_exits_nonzero_with_reason() {
    let state = state_dir("pdf");
    let mut c = rsvp(&state);
    c.args([
        "read",
        fixture("broken.pdf").to_str().unwrap(),
        "--no-pause",
        "--start",
    ]);
    let out = run(c);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("error:"), "{err}");
}

#[test]
fn resume_round_trip() {
    let state = state_dir("resume");
    let file = fixture("sample.txt");
    let path = file.to_str().unwrap();

    let first = run({
        let mut c = rsvp(&state);
        c.args(["read", path, "--no-pause", "--start"]);
        c
    });
    assert!(first.status.success());

    let second = run({
        let mut c = rsvp(&state);
        c.args(["read", path, "--no-pause"]);
        c
    });
    assert!(second.status.success());
    let text = stdout(&second);
    assert!(
        !text.contains("Hello"),
        "should resume past the start: {text}"
    );

    let progress = run({
        let mut c = rsvp(&state);
        c.args(["progress"]);
        c
    });
    let table = stdout(&progress);
    assert!(table.contains("100%"), "{table}");
    assert!(table.contains("sample.txt"), "{table}");
}

#[test]
fn from_percentage_starts_midway() {
    let state = state_dir("percent");
    let mut c = rsvp(&state);
    c.args([
        "read",
        fixture("sample.txt").to_str().unwrap(),
        "--no-pause",
        "--start",
        "--from",
        "50%",
    ]);
    let out = run(c);
    let text = stdout(&out);
    assert!(!text.contains("Hello"), "{text}");
    assert!(!text.trim().is_empty(), "{text}");
}

#[test]
fn reset_forgets_position() {
    let state = state_dir("reset");
    let file = fixture("sample.txt");
    let path = file.to_str().unwrap();
    run({
        let mut c = rsvp(&state);
        c.args(["read", path, "--no-pause", "--start"]);
        c
    });
    let out = run({
        let mut c = rsvp(&state);
        c.args(["reset", path]);
        c
    });
    assert!(stdout(&out).contains("forgot"));
    let progress = run({
        let mut c = rsvp(&state);
        c.args(["progress"]);
        c
    });
    assert!(stdout(&progress).contains("no reading history"));
}

#[test]
fn continue_without_history_explains() {
    let state = state_dir("continue-empty");
    let out = run({
        let mut c = rsvp(&state);
        c.arg("--continue");
        c
    });
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("no reading history"), "{err}");
}

#[test]
fn continue_refuses_legacy_relative_entry() {
    let state = state_dir("continue-relative");
    let dir = state.join("rsvp-tui");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("progress.toml"),
        r#"
[files.legacy]
path = "book.txt"
index = 0
total = 1
wpm = 300
mtime = 0
size = 0
last_opened = 1
"#,
    )
    .unwrap();
    let out = run({
        let mut c = rsvp(&state);
        c.arg("-c");
        c
    });
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("is relative"), "{err}");
}

#[test]
fn continue_refuses_without_terminal() {
    let state = state_dir("continue-tty");
    let file = fixture("sample.txt");
    run({
        let mut c = rsvp(&state);
        c.args(["read", file.to_str().unwrap(), "--no-pause", "--start"]);
        c
    });
    let out = run({
        let mut c = rsvp(&state);
        c.arg("-c");
        c
    });
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--continue needs a terminal"), "{err}");
    assert!(err.contains("sample.txt"), "{err}");
}

#[test]
fn help_works_without_subcommand() {
    let state = state_dir("help");
    let out = run({
        let mut c = rsvp(&state);
        c.arg("--help");
        c
    });
    assert!(out.status.success());
    assert!(stdout(&out).contains("rsvp"));
}
#[test]
fn to_before_from_does_not_panic() {
    let state = state_dir("range");
    let mut c = rsvp(&state);
    c.args([
        "read",
        fixture("sample.txt").to_str().unwrap(),
        "--no-pause",
        "--start",
        "--from",
        "8",
        "--to",
        "3",
    ]);
    let out = run(c);
    assert!(out.status.success());
    assert!(stdout(&out).trim().is_empty());
}

#[test]
fn epub_chapters_extract_in_spine_order() {
    let state = state_dir("chapters");
    let mut c = rsvp(&state);
    c.args([
        "read",
        fixture("chapters.epub").to_str().unwrap(),
        "--no-pause",
        "--start",
    ]);
    let out = run(c);
    assert!(out.status.success());
    let text = stdout(&out);
    let first = text.find("Alpha one").expect("first chapter");
    let second = text.find("Beta two").expect("second chapter");
    let third = text.find("Gamma three").expect("third chapter");
    assert!(first < second && second < third, "{text}");
    assert!(text.contains("First Chapter"), "{text}");
}
