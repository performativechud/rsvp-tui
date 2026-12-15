class RsvpTui < Formula
  desc "Speed-read any book in the terminal (RSVP)"
  homepage "https://github.com/performativechud/rsvp-tui"
  url "https://static.crates.io/crates/rsvp-tui/rsvp-tui-0.1.2.crate"
  sha256 "3c7a41edb76eab0057558fc5d0865bc3b14629ab1633b1956964bc06847d2c37"
  license "MIT"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args
  end

  test do
    assert_match "rsvp-tui", shell_output("#{bin}/rsvp-tui --help")
  end
end
