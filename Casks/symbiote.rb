cask "symbiote" do
  arch arm: "aarch64", intel: "x86_64"

  version "0.3.0"
  sha256 arm:   "cd7c0a2c3f904982b11787fdf8fc24684c5cd98f25f521bdeb1102676fc67867",
         intel: "63896ad5d2b63858ba1ee159642bc20350887767f84fed85091df319416ab9fe"

  url "https://github.com/AnuragAmbuj/Symbiote/releases/download/v#{version}/symbiote-#{version}-macos-#{arch}-apple-darwin.zip"
  name "Symbiote"
  desc "Agentic terminal and multiplexer for macOS and Linux"
  homepage "https://anuragambuj.github.io/Symbiote/"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: :big_sur

  app "Symbiote.app"
  binary "#{appdir}/Symbiote.app/Contents/MacOS/sym"
  binary "#{appdir}/Symbiote.app/Contents/MacOS/symd"

  caveats <<~EOS
    Symbiote is ad-hoc signed and not notarised by Apple.
    On first launch, approve it in System Settings -> Privacy & Security -> Open Anyway.
  EOS

  zap trash: [
    "~/.symbiote",
    "~/Library/Application Support/dev.symbiote.terminal",
    "~/Library/Caches/dev.symbiote.terminal",
    "~/Library/Preferences/dev.symbiote.terminal.plist",
  ]
end
