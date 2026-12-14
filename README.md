# AltTab Rust

AltTab Rust is an independent GPL-3.0 fork that rewrites the macOS window switcher in Rust using native AppKit. It includes search and configurable shortcut profiles without a Pro license. The switcher can display thumbnails, app icons, or window titles. The bundle targets macOS 12 or later and can be built for Apple Silicon and Intel. [Original AltTab project](https://github.com/lwouis/alt-tab-macos)

Official AltTab offers core window switching and thumbnails for free. Its signed app includes a 14-day trial of optional Pro features such as search, additional styles, auto-sizing, and extra shortcuts. The upstream source is available under GPL-3.0. [Official FAQ](https://alt-tab.app/faq) · [Official Free and Pro comparison](https://alt-tab.app/pricing)

## Performance

On an M4 Mac, the Rust `--list` command took **55.9% less wall time** and had a **35.4% lower peak memory footprint** at the median. Both commands ran with their background app closed and returned the expected missing-server error. The benchmark measures only this short-lived CLI path.

![Paired bar chart of CLI timing and memory with official Swift as the baseline. Rust measured 44.1% of Swift wall time, 64.6% of Swift peak memory footprint, and 67.6% of Swift peak RSS.](docs/benchmarks/cli-comparison.svg)

| Measure | Official Swift | Rust | Reduction |
| --- | ---: | ---: | ---: |
| Median CLI wall time | 10.04 ms | 4.43 ms | 55.9% |
| 95th-percentile CLI wall time | 11.15 ms | 5.22 ms | 53.2% |
| Median peak CLI memory footprint | 2.78 MiB | 1.80 MiB | 35.4% |
| Median peak CLI resident set size (RSS) | 12.05 MiB | 8.14 MiB | 32.4% |
| ARM64 main executable size on disk | 3.38 MiB | 2.47 MiB | 26.9% |

The comparison uses the signed Swift release [v11.11.0](https://github.com/lwouis/alt-tab-macos/releases/tag/v11.11.0) and an optimized ARM64 build of Rust 0.1.0 at [`9309f81a`](https://github.com/Krishpotanwar/alt-tab-rust/commit/9309f81a026ca3dcb9e50265d7e3d6646bda64ee). Both ran on macOS 27.2.1 with an Apple M4 and 16 GiB RAM. Each CLI metric uses 101 samples per app, with ten warmup runs per app and alternating launch order. Reduction is `100 × (Swift value − Rust value) / Swift value` using unrounded values. RSS reports resident pages. Peak memory footprint is the separate value reported by macOS.

Steady-state app RAM, GUI startup time, and shortcut-to-switcher latency remain unmeasured. [Method and reproduction commands](docs/benchmarks/README.md) · [Raw samples](docs/benchmarks/cli-samples-2026-12-14.json)

## Swift and Rust comparison

| | Official AltTab | AltTab Rust |
| --- | --- | --- |
| App implementation | Swift and AppKit | Rust and AppKit through `objc2` |
| Search, additional appearance styles, extra shortcut profiles | Pro features in the distributed app | Available without a license in this fork |
| Settings | Searchable settings, shortcut configuration, appearance, app exceptions, and Pro account management | Sidebar settings with a live appearance sample, per-profile controls, and a readout of imported exception rules |
| Updates | Bundled Sparkle updater | GitHub Releases check through `NSURLSession` |
| Bundle identifier | `com.lwouis.alt-tab-macos` | `io.github.krishpotanwar.alttab-rust` |

[Official features](https://alt-tab.app/features) · [Swift settings source](https://github.com/lwouis/alt-tab-macos/tree/v11.11.0/src/preferences/settings-window) · [Rust settings source](crates/alttab-ui/src/settings/)

## Settings

Open the AltTab Rust menu bar item and select **Settings…**. The sidebar has **General**, **Controls**, **Appearance**, **Exceptions**, and **About**, with native scrolling within each page.

- **General** includes startup and menu bar preferences and an import action for official AltTab preferences.
- **Controls** lets you edit the selected shortcut profile’s keys and window filters.
- **Appearance** updates a sample switcher as you change settings.
- **Exceptions** lists app rules and shows what each rule is configured to hide or ignore.

See the [bug report](BUG_REPORT.md) for open upstream reports, Rust integration defects, and proposed fixes and reproduction steps.

## Runtime

```mermaid
flowchart LR
    input["Keyboard, pointer, trackpad"] --> mac["macOS integration"]
    desktop["WindowServer and Accessibility"] --> mac
    mac --> core["Window state, filtering, ordering, and layout"]
    core --> hud["Native AppKit switcher"]
    mac --> capture["Window thumbnails"]
    capture --> hud
    hud --> focus["Activate the selected window"]
```

| Crate | Responsibility |
| --- | --- |
| [`alttab-core`](crates/alttab-core) | Preferences, window admission and ordering, search, selection, and switcher layout |
| [`alttab-macos`](crates/alttab-macos) | Hotkeys, macOS permissions, window discovery and capture, focus, login, updates, and local CLI IPC |
| [`alttab-ui`](crates/alttab-ui) | AppKit switcher, menu bar, settings, permission window, and debug logs |
| [`alttab-app`](crates/alttab-app) | Application entry point, CLI dispatch, permission-gated startup, and shutdown |
| [`xtask`](xtask) | Builds and signs macOS app bundles |

## Build and run from source

Install Rust and the Xcode Command Line Tools. Run these commands from the repository root.

```bash
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings

# Build and open a native debug app.
cargo run --locked -p xtask -- bundle
open "dist/AltTab Rust.app"

# Build a universal release for Apple Silicon and Intel.
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo run --locked -p xtask -- bundle --release --universal

# Inspect the window inventory while the Rust app is running.
"dist/AltTab Rust.app/Contents/MacOS/AltTab" --list
```

Allow Accessibility during setup so the app can switch windows. Allow Screen Recording for thumbnails and previews.

## Upstream sync

Run `./scripts/sync-upstream.sh` to fetch `lwouis/alt-tab-macos` and review changes since the commit pinned in `.upstream-sync-commit`. See the [upstream sync guide](UPSTREAM_SYNC.md) and [GitHub Actions workflow](.github/workflows/sync-upstream.yml).

## License and attribution

This project is licensed under the [GNU General Public License v3.0](LICENCE.md). The original macOS UX, specifications, icons, and localizations come from [lwouis/alt-tab-macos](https://github.com/lwouis/alt-tab-macos) and its contributors. [Acknowledgments](docs/acknowledgments.md) · [Contributors](docs/contributors.md)
