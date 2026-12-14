"""Measure two bundled AltTab clients on the missing-server path."""

import argparse
import json
import math
from pathlib import Path
import re
import statistics
import subprocess
import sys
import time


def run_cli(command: list[str], expected_error: bytes) -> tuple[float, bytes]:
    start = time.perf_counter_ns()
    result = subprocess.run(command, capture_output=True, check=False)
    wall_ms = (time.perf_counter_ns() - start) / 1_000_000
    if result.returncode != 1 or result.stdout or expected_error not in result.stderr:
        raise RuntimeError(
            f"{command[-2]} did not report a missing server. Quit both AltTab apps "
            f"before running this benchmark. Exit {result.returncode}, stderr {result.stderr!r}"
        )
    return wall_ms, result.stderr


def read_memory_metric(stderr: bytes, label: bytes) -> int:
    match = re.search(rb"(\d+)\s+" + label, stderr)
    if match is None:
        raise RuntimeError(f"macOS time output lacks {label.decode()}.")
    return int(match.group(1))


def measure(apps: dict, warmups: int, sample_count: int) -> dict:
    samples = {name: [] for name in apps}
    names = tuple(apps)
    for index in range(warmups):
        order = names if index % 2 == 0 else names[::-1]
        for name in order:
            binary, expected_error = apps[name]
            run_cli([binary, "--list"], expected_error)

    for index in range(sample_count):
        order = names if index % 2 == 0 else names[::-1]
        for name in order:
            binary, expected_error = apps[name]
            command = [binary, "--list"]
            wall_ms, _ = run_cli(command, expected_error)
            _, memory = run_cli(["/usr/bin/time", "-l", *command], expected_error)
            samples[name].append(
                {
                    "wall_ms": wall_ms,
                    "peak_rss_bytes": read_memory_metric(memory, b"maximum resident set size"),
                    "peak_footprint_bytes": read_memory_metric(memory, b"peak memory footprint"),
                }
            )
    return samples


def summarize(samples: dict) -> dict:
    summary = {}
    for name, rows in samples.items():
        summary[name] = {}
        for metric in rows[0]:
            values = sorted(row[metric] for row in rows)
            summary[name][metric] = {
                "median": statistics.median(values),
                "p95": values[math.ceil(0.95 * len(values)) - 1],
                "min": values[0],
                "max": values[-1],
            }
    return summary


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--swift-app", type=Path, required=True)
    parser.add_argument("--rust-app", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True, help="Destination for raw JSON samples")
    parser.add_argument("--warmups", type=int, default=10)
    parser.add_argument("--samples", type=int, default=101)
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("This benchmark requires macOS.")
    if args.warmups < 0 or args.samples < 1:
        parser.error("Provide a nonnegative warmup count and at least one sample.")

    swift = args.swift_app.resolve() / "Contents/MacOS/AltTab"
    rust = args.rust_app.resolve() / "Contents/MacOS/AltTab"
    apps = {
        "swift": (str(swift), b"needs to be running"),
        "rust": (str(rust), b"no listener"),
    }
    try:
        samples = measure(apps, args.warmups, args.samples)
        args.output.write_text(json.dumps(samples, indent=2) + "\n", encoding="utf-8")
    except (OSError, RuntimeError) as error:
        parser.exit(1, f"{error}\n")
    print(json.dumps(summarize(samples), indent=2))


if __name__ == "__main__":
    main()
