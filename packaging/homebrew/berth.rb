cask "berth" do
  version "0.1.0"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/ridvanaltun/Berth/releases/download/v#{version}/Berth-#{version}.zip"
  name "Berth"
  desc "Browse, search and migrate AI coding sessions"
  homepage "https://github.com/ridvanaltun/Berth"

  depends_on macos: ">= :tahoe"

  app "Berth.app"

  uninstall quit: "app.berth.desktop"

  zap trash: [
    "~/Library/Application Support/Berth",
    "~/Library/Preferences/app.berth.desktop.plist",
    "~/Library/Saved Application State/app.berth.desktop.savedState",
  ]

  caveats <<~EOS
    Berth isn't notarized by Apple, so macOS blocks its first launch.
    Open System Settings > Privacy & Security and click "Open Anyway" for Berth
    (once), or run:
      xattr -dr com.apple.quarantine "#{appdir}/Berth.app"
  EOS
end
