#!/usr/bin/env python3
"""Build a demo GIF for rsvp-tui without a GUI.

Runs the real binary inside a detached tmux session, captures the rendered
pane, and paints each capture with Pillow. tmux does the terminal emulation,
so no browser, X server, or asciinema install is needed.
"""
import os
import re
import shlex
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target/release/rsvp-tui"
SOCKET = "rsvp-gif"
SESSION = "demo"
COLS, ROWS = 96, 26

DEMO_TEXT = """Alice was beginning to get very tired of sitting by her sister on the bank, and of having nothing to do: once or twice she had peeped into the book her sister was reading, but it had no pictures or conversations in it, "and what is the use of a book," thought Alice "without pictures or conversations?"

So she was considering in her own mind (as well as she could, for the hot day made her feel very sleepy and stupid), whether the pleasure of making a daisy-chain would be worth the trouble of getting up and picking the daisies, when suddenly a White Rabbit with pink eyes ran close by her.
"""

DEFAULT_FG = (205, 214, 244)
DEFAULT_BG = (17, 17, 27)
ANSI = [
    (0, 0, 0), (205, 0, 0), (0, 205, 0), (205, 205, 0),
    (0, 0, 238), (205, 0, 205), (0, 205, 205), (229, 229, 229),
    (127, 127, 127), (255, 0, 0), (0, 255, 0), (255, 255, 0),
    (92, 92, 255), (255, 0, 255), (0, 255, 255), (255, 255, 255),
]
SGR = re.compile(r"\x1b\[([0-9;]*)m")


def pane():
    return subprocess.run(
        ["tmux", "-L", SOCKET, "capture-pane", "-p", "-e", "-t", SESSION],
        capture_output=True, text=True, check=False,
    ).stdout


def send(*keys):
    subprocess.run(["tmux", "-L", SOCKET, "send-keys", "-t", SESSION, *keys], check=True)


def parse_lines(raw):
    """Turn tmux ANSI output into cells: (char, fg, bg, bold)."""
    fg, bg, bold = DEFAULT_FG, DEFAULT_BG, False
    out = []
    for line in raw.splitlines():
        cells = []
        pos = 0
        for match in SGR.finditer(line):
            for char in line[pos:match.start()]:
                cells.append((char, fg, bg, bold))
            params = [int(p) for p in match.group(1).split(";") if p != ""] or [0]
            i = 0
            while i < len(params):
                p = params[i]
                if p == 0:
                    fg, bg, bold = DEFAULT_FG, DEFAULT_BG, False
                elif p == 1:
                    bold = True
                elif p == 22:
                    bold = False
                elif 30 <= p <= 37:
                    fg = ANSI[p - 30]
                elif p == 39:
                    fg = DEFAULT_FG
                elif 40 <= p <= 47:
                    bg = ANSI[p - 40]
                elif p == 49:
                    bg = DEFAULT_BG
                elif 90 <= p <= 97:
                    fg = ANSI[8 + p - 90]
                elif 100 <= p <= 107:
                    bg = ANSI[8 + p - 100]
                elif p in (38, 48) and i + 1 < len(params):
                    target = fg if p == 38 else bg
                    if params[i + 1] == 5 and i + 2 < len(params):
                        n = params[i + 2]
                        target = ANSI[n] if n < 16 else (
                            (n - 16) // 36 * 51, (n - 16) // 6 % 6 * 51, (n - 16) % 6 * 51
                        ) if n < 232 else (8 + (n - 232) * 10,) * 3
                        i += 2
                    elif params[i + 1] == 2 and i + 4 < len(params):
                        target = tuple(params[i + 2:i + 5])
                        i += 4
                    if p == 38:
                        fg = target
                    else:
                        bg = target
                i += 1
            pos = match.end()
        for char in line[pos:]:
            cells.append((char, fg, bg, bold))
        if len(cells) < COLS:
            cells.extend((" ", fg, bg, False) for _ in range(COLS - len(cells)))
        out.append(cells[:COLS])
    while len(out) < ROWS:
        out.append([(" ", DEFAULT_FG, DEFAULT_BG, False)] * COLS)
    return out[:ROWS]


def font_paths():
    candidates = [
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFontMono-Regular.ttf",
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFontMono-Medium.ttf",
        "/usr/share/fonts/TTF/JetBrainsMonoNLNerdFontMono-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    ]
    regular = next((p for p in candidates if os.path.exists(p)), None)
    if not regular:
        raise SystemExit("no monospace font found")
    bold = regular.replace("Regular", "Bold").replace("Medium", "Bold")
    if not os.path.exists(bold):
        bold = regular
    return regular, bold


def render(raw, font, bold_font):
    lines = parse_lines(raw)
    cw = font.getlength("M")
    ch = int(font.size * 1.32)
    margin, title = 22, 38
    width = int(margin * 2 + cw * COLS)
    height = int(margin * 2 + title + ch * ROWS)
    img = Image.new("RGB", (width, height), (10, 10, 14))
    draw = ImageDraw.Draw(img)
    draw.rounded_rectangle(
        (2, 2, width - 3, height - 3), radius=12, fill=DEFAULT_BG, outline=(45, 45, 58)
    )
    draw.ellipse((16, 14, 24, 22), fill=(243, 139, 168))
    draw.ellipse((30, 14, 38, 22), fill=(249, 226, 175))
    draw.ellipse((44, 14, 52, 22), fill=(166, 227, 161))
    small = ImageFont.truetype(font.path, 12)
    draw.text((64, 12), "rsvp-tui", font=small, fill=(140, 140, 155))
    y0 = margin + title
    for row, cells in enumerate(lines):
        y = int(y0 + row * ch)
        for col, (char, fg, bg, is_bold) in enumerate(cells):
            x = int(margin + col * cw)
            if bg != DEFAULT_BG:
                draw.rectangle((x, y, x + cw + 1, y + ch), fill=bg)
            if char != " ":
                draw.text((x, y), char, font=bold_font if is_bold else font, fill=fg)
    return img


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "demo.gif"
    state = tempfile.mkdtemp(prefix="rsvp-gif-")
    text = Path(state) / "demo.txt"
    text.write_text(DEMO_TEXT)
    env = dict(
        os.environ,
        XDG_STATE_HOME=state,
        XDG_CONFIG_HOME=os.path.join(state, "config"),
        TERM="xterm-256color",
    )
    config_dir = Path(state) / "config" / "rsvp-tui"
    config_dir.mkdir(parents=True)
    (config_dir / "config.toml").write_text("wpm = 240\n")
    subprocess.run(["tmux", "-L", SOCKET, "kill-server"], capture_output=True)
    cmd = f"cd {shlex.quote(str(ROOT))} && exec {shlex.quote(str(BIN))} {shlex.quote(str(text))}"
    subprocess.run(
        ["tmux", "-L", SOCKET, "new-session", "-d", "-s", SESSION, "-x", str(COLS), "-y", str(ROWS), cmd],
        env=env, check=True,
    )
    subprocess.run(["tmux", "-L", SOCKET, "set-option", "-t", SESSION, "status", "off"], check=True)

    # Wait for the first frame.
    start = time.time()
    while time.time() - start < 8:
        if "demo.txt" in pane():
            break
        time.sleep(0.05)
    time.sleep(0.4)

    regular, bold = font_paths()
    font = ImageFont.truetype(regular, 16)
    bold_font = ImageFont.truetype(bold, 16)

    events = [
        (3.2, ("Space",)),
        (0.6, ("?",)),
        (2.0, ("?",)),
        (0.4, ("g",)),
        (0.2, ("4",)),
        (0.2, ("5",)),
        (0.2, ("Enter",)),
        (1.0, ("+",)),
        (0.2, ("+",)),
        (0.8, ("Space",)),
        (1.2, ("q",)),
    ]
    frames, durations, frame_times = [], [], []
    last_raw = None
    t0 = time.time()
    event_index = 0
    next_event = t0 + events[0][0]
    quit_at = None
    while time.time() - t0 < 12:
        now = time.time()
        while event_index < len(events) and now >= next_event:
            ev = events[event_index]
            keys = ev[1]
            send(*keys)
            event_index += 1
            if event_index < len(events):
                next_event = now + events[event_index][0]
            if keys == ("q",):
                quit_at = now + 0.4
        raw = pane()
        if raw != last_raw:
            if frames:
                durations[-1] = int((now - frame_times[-1]) * 1000)
            frames.append(render(raw, font, bold_font))
            durations.append(0)
            frame_times.append(now)
            last_raw = raw
        if quit_at and now >= quit_at:
            break
        time.sleep(0.06)

    if frames:
        durations[-1] = 600
        durations = [max(40, d) for d in durations]
        pal = [f.convert("P", palette=Image.ADAPTIVE, colors=128) for f in frames]
        pal[0].save(
            out, save_all=True, append_images=pal[1:], duration=durations,
            loop=0, optimize=True, disposal=2,
        )
    subprocess.run(["tmux", "-L", SOCKET, "kill-server"], capture_output=True)
    print(f"{out} {out.stat().st_size // 1024} KiB, {len(frames)} frames" if out.exists() else "no frames")


if __name__ == "__main__":
    main()
