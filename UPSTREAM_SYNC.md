# Upstream Sync Workflow (`lwouis/alt-tab-macos` -> `Krishpotanwar/alt-tab-rust`)

`Krishpotanwar/alt-tab-rust` is an official GPL-3.0 fork of [`lwouis/alt-tab-macos`](https://github.com/lwouis/alt-tab-macos) rewritten in pure Rust.

## Branch Topology

- `main`: Sole repository branch holding the active Rust rewrite (`Cargo.toml`, `crates/*`, `xtask/`, `resources/`).
- `upstream/master`: Remote tracking ref pointing to `lwouis/alt-tab-macos`'s `master` branch (fetched on demand, never stored as a branch on `origin`).
- `.upstream-sync-commit`: Tracks the exact upstream commit SHA whose features, `*Specs.md` rules, and macOS fixes have been ported into Rust.

## Automated Weekly Tracking

`.github/workflows/sync-upstream.yml` runs every Monday (and on manual `workflow_dispatch`), fetches `lwouis/alt-tab-macos` (`upstream/master`), and opens or updates an `upstream-sync` GitHub Issue whenever upstream moves past `.upstream-sync-commit`.

## Local Sync & Porting

Run:

```bash
./scripts/sync-upstream.sh
```

This fetches `upstream/master` and lists every commit and changed file (`src/`, `resources/`, `Info.plist`, `alt_tab_macos.entitlements`) since `.upstream-sync-commit`.

Inspect upstream changes and port them to the matching Rust crate:

- Core state, layout, search, filtering, preferences, onboarding rules -> `crates/alttab-core`
- macOS SPI/AX/capture/hotkey/TCC/CLI/IPC changes -> `crates/alttab-macos`
- HUD, tiles, preview, settings, menubar, l10n -> `crates/alttab-ui` and `resources/`
- Startup lifecycle / signals -> `crates/alttab-app`

```bash
git diff $(cat .upstream-sync-commit)..upstream/master -- src/ resources/
```

Once ported and verified with `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`, update `.upstream-sync-commit`:

```bash
git rev-parse upstream/master > .upstream-sync-commit
```
