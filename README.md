# AltTab Rust (`Krishpotanwar/alt-tab-rust`)

Official **GPL-3.0** fork and complete **pure-Rust** rewrite of [`lwouis/alt-tab-macos`](https://github.com/lwouis/alt-tab-macos) for macOS (`macOS 12.0+`, Universal Apple Silicon + Intel).

## Highlights

- **Pure Rust + Direct Apple Frameworks (`objc2`)**: No Swift/Xcode project runtime, no CocoaPods, no proprietary binary frameworks (`Sparkle` / `AppCenter` removed). Uses direct Cocoa/AppKit (`NSWindow`, `NSPanel`, `NSStatusItem`, `NSSearchField`), QuartzCore (`CALayer`), ScreenCaptureKit / `CGWindowListCreateImage` / Private SkyLight CGS SPI, Accessibility (`AXUIElement`), Carbon hotkeys, CGEventTap keyboard/mouse hooks, and `MultitouchSupport` trackpad gestures.
- **100% of Features Unlocked**: Every pro/power feature (up to 8 independent keyboard shortcut slots + gesture slot, live fuzzy/grapheme search mode with highlights, full-resolution window Preview panel, Liquid Glass on macOS 26+ & frosted HUD styles, per-app exception rules, hovered traffic-light actions, URL drag-and-drop onto tiles, CLI IPC server, 22 localizations + RTL) is enabled out of the box with zero license checks or telemetry.
- **Safe Coexistence with Upstream AltTab**: Uses distinct bundle identifier `io.github.krishpotanwar.alttab-rust` (`AltTab Rust.app`) so you can run it alongside `com.lwouis.alt-tab-macos` without collisions, and includes a one-click **Import settings from AltTab (Swift)** button in **Settings → General**.
- **Continuous Upstream Sync**: Keeps an unmodified `master` mirror of `lwouis/alt-tab-macos` alongside `.upstream-sync-commit`, [`scripts/sync-upstream.sh`](scripts/sync-upstream.sh), and automated GitHub Actions tracking (`.github/workflows/sync-upstream.yml`).

## Workspace Layout

| Crate | Responsibility |
| --- | --- |
| `crates/alttab-core` | Pure-Rust, zero-FFI domain engine: 9-slot preferences, window admission/phantom/filter/ordering/tab-group state machine, `WindowEventReducer`, 6-tier grapheme search, 21-device responsive grid/appearance geometry, hotkey/gesture/drag resolvers, onboarding flow |
| `crates/alttab-macos` | Safe wrappers over SkyLight/HIServices/Carbon/IOKit/AXUIElement/MultitouchSupport/ScreenCaptureKit, CFMessagePort CLI IPC (`--list`, `--detailed-list`, `--show`, `--hide`, `--focus`), TCC live listener, LaunchAgent login item, `NSURLSession` GitHub update checker |
| `crates/alttab-ui` | Native Cocoa/AppKit UI via `objc2`: HUD `TilesPanel` + `PanelBackdrop` (`NSGlassEffectView` & `NSVisualEffectView`) + pooled `TileView` + `PreviewPanel` + `NSDraggingDestination`, `MenubarController` + Screen Recording callout, `PermissionsWindow`, `DebugLogsWindow` (`LogBuffer`), 5-tab `SettingsWindow`, 22 `.lproj` localizations |
| `crates/alttab-app` | Application binary (`AltTab`), fast pre-AppKit CLI client, App Nap prevention, POSIX signal waiter restoring native Command+Tab & draining captures on exit, single-instance guard |
| `xtask` | macOS `.app` bundle builder (`cargo run -p xtask -- bundle [--release] [--universal]`) |

## Build & Run from Source

Requirements: Rust toolchain (`rustc` + `cargo`), Xcode Command Line Tools (`codesign`, `sips`, `iconutil`, `lipo`).

```bash
# Run unit tests & lint workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Build dist/AltTab Rust.app (native arch, debug)
cargo run -p xtask -- bundle

# Build Universal Release .app (aarch64 + x86_64)
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo run -p xtask -- bundle --release --universal

# CLI inspection while app is running
"dist/AltTab Rust.app/Contents/MacOS/AltTab" --list
```

## Upstream Sync

See [`UPSTREAM_SYNC.md`](UPSTREAM_SYNC.md) and run `./scripts/sync-upstream.sh` to fast-forward `master` against `lwouis/alt-tab-macos` and review new commits since `.upstream-sync-commit`.

## License & Attribution

Licensed under the **GNU General Public License v3.0** (`LICENCE.md`).
All credit for the original macOS UX, specs, icons, and localizations goes to [`lwouis/alt-tab-macos`](https://github.com/lwouis/alt-tab-macos) and its contributors (see [`docs/acknowledgments.md`](docs/acknowledgments.md) and [`docs/contributors.md`](docs/contributors.md)).
