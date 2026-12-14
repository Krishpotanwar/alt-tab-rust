# Reproduce the AltTab benchmark

The December 14, 2026 run used an Apple M4 Mac (`Mac16,1`, 16 GiB RAM), macOS 27.2.1 (build 26B131), and Rust 1.100.0. The Swift baseline is the signed [v11.11.0 release](https://github.com/lwouis/alt-tab-macos/releases/tag/v11.11.0) at [`9daadcac`](https://github.com/lwouis/alt-tab-macos/commit/9daadcac5eab7fd606a128a15cc8fd47be834678). The Rust comparison is an optimized local ARM64 build of v0.1.0 at [`9309f81a`](https://github.com/Krishpotanwar/alt-tab-rust/commit/9309f81a026ca3dcb9e50265d7e3d6646bda64ee).

## Command-line run

The workload runs `--list` with both background apps closed. Both clients enter their command-line path and fail to connect to their respective local message ports. The harness checks the exit code and missing-server message on every invocation. The dataset pairs each direct process launch timed with Python’s monotonic clock with a separate launch measured by macOS `/usr/bin/time -l` for peak footprint and peak RSS. There are ten warmups and 101 samples of each kind per app. The launch order alternates throughout.

From the repository root on an Apple Silicon Mac, use a native ARM64 shell with Python 3.9 or later, Rust, and the Xcode Command Line Tools. Quit both apps before running the benchmark.

```bash
bench_dir="$(mktemp -d "${TMPDIR:-/tmp}/alttab-benchmark.XXXXXX")"
mkdir "$bench_dir/rust"
git archive 9309f81a026ca3dcb9e50265d7e3d6646bda64ee | tar -x -C "$bench_dir/rust"
(
  cd "$bench_dir/rust"
  cargo run --locked -p xtask -- bundle --release
)

curl --fail --location \
  "https://github.com/lwouis/alt-tab-macos/releases/download/v11.11.0/AltTab-11.11.0.zip" \
  --output "$bench_dir/AltTab-11.11.0.zip"
printf '%s  %s\n' \
  'deebb047acfdddba0a7c2e4e395a2436ef7025ef1ef32bee0307103099844b0d' \
  "$bench_dir/AltTab-11.11.0.zip" | shasum -a 256 --check
ditto -x -k "$bench_dir/AltTab-11.11.0.zip" "$bench_dir/swift"
codesign --verify --deep --strict "$bench_dir/swift/AltTab.app"

python3 docs/benchmarks/measure_cli.py \
  --swift-app "$bench_dir/swift/AltTab.app" \
  --rust-app "$bench_dir/rust/dist/AltTab Rust.app" \
  --output "$bench_dir/cli-samples.json"
```

The runner prints percentiles and writes individual measurements in milliseconds and bytes. The [recorded samples](cli-samples-2026-12-14.json) use the same measurement procedure. The 95th percentile uses nearest rank `ceil(0.95 × n)`. Percent reductions use `100 × (Swift value − Rust value) / Swift value`, and one MiB is 1,048,576 bytes.

The on-disk comparison uses the ARM64 Mach-O slice in the Swift universal executable and the Rust ARM64 executable. It includes each slice’s code signature. The official app also ships an Intel slice, so full-bundle sizes are excluded from the reduction table.

```bash
# Read the size field for architecture arm64 in the Swift executable.
lipo -detailed_info "$bench_dir/swift/AltTab.app/Contents/MacOS/AltTab"
stat -f '%z bytes' "$bench_dir/rust/dist/AltTab Rust.app/Contents/MacOS/AltTab"
```

## GUI benchmark protocol

GUI measurements are pending. To compare the working switchers on the same Mac:

1. Give both apps equivalent Accessibility and Screen Recording permissions. Match shortcut, thumbnail style, display delay, filters, and preview settings using options available in both apps. Keep the window set, display layout, and Space arrangement fixed throughout.
2. Start one app at a time, alternating app order between rounds. Confirm the active inventory with `--list` and dismiss the switcher. Allow 30 seconds to settle, then collect ten per-process `phys_footprint` readings one second apart using `/usr/bin/footprint --noCategories -f bytes -p PID`. Repeat across at least five launches per app and report idle medians. Record post-workload idle footprint separately.
3. Use identical input and visual or Accessibility observation for both apps. Measure from the shortcut keydown to the first visible switcher frame. Measure separately from selection confirmation to the target window becoming focused, checking the expected window ID. Collect at least 50 trials per app, report p50 and p95 for both timings, and report the share of trials that showed the switcher and focused the correct window within a fixed timeout. Record cold first-use measurements separately from warmed trials.
