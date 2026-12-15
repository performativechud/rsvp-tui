class RsvpTui < Formula
  desc "Speed-read any book in the terminal (RSVP)"
  homepage "https://github.com/performativechud/rsvp-tui"
  url "https://static.crates.io/crates/rsvp-tui/rsvp-tui-0.1.3.crate"
  sha256 "9a887db2e30fd2e48a36353b075c6ae2008bc570c5606efdbf905d12e2e73e1c"
  license "MIT"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args
  end

  test do
    assert_match "rsvp-tui", shell_output("#{bin}/rsvp-tui --help")
  end
end
