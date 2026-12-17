class Glide < Formula
  desc "Local spelling corrections for terminal AI prompts on macOS"
  homepage "https://github.com/distillation-labs/glide"
  # Tag-only git URL: this formula lives in the same repo it installs, so it
  # cannot embed the commit revision or checksum of its own tarball.
  url "https://github.com/distillation-labs/glide.git", tag: "v0.1.1"
  license "MIT"

  depends_on macos: :monterey
  depends_on "rust" => :build

  def install
    system "cargo", "build", "--release", "--locked"
    bin.install "target/release/glide"
  end

  test do
    assert_equal "", shell_output("#{bin}/glide check --text 'path/to/file'")
    assert_match "MESSAGE teh the 0 3", shell_output("#{bin}/glide check --text 'teh word'")
  end
end
