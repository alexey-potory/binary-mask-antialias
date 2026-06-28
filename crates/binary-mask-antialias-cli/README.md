# binary-mask-antialias-cli

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-orange.svg)](https://www.rust-lang.org/)
[![Unsafe Forbidden](https://img.shields.io/badge/unsafe-forbidden-success.svg)](#

`binary-mask-antialias-cli` is a small command-line wrapper around the
`binary-mask-antialias` Rust library. It reads a black-white or grayscale PNG
mask, converts it into an anti-aliased alpha mask, and writes the result as a PNG.

Use it for quick visual checks, manual comparisons, benchmark inputs, and
pipeline experiments when you want to test mask anti-aliasing without writing a
Rust program.

## Features

- Reads 8-bit grayscale-compatible PNG input through the `image` crate.
- Writes either:
  - `luma`: an 8-bit grayscale PNG mask.
  - `rgba-alpha`: white RGBA pixels where the anti-aliased mask becomes alpha.
- Exposes the library modes: `fast`, `balanced`, `quality`, and `contour`.
- Supports thresholding, inverted foregrounds, edge radius, distance-field curve,
  and contour-specific supersampling/smoothing options.
- Optional `debug` feature for detailed timing output when the sibling library is
  built with debug diagnostics.

## Repository layout

This package is meant to live next to the core library checkout:

```text
parent-directory/
├── binary-mask-antialias/      # Core library crate
└── binary-mask-antialias-cli/  # This CLI crate
```

The local path dependency in `Cargo.toml` points to `../binary-mask-antialias`.
Adjust that path if your checkout uses a different directory structure.

## Installation

From the CLI crate directory:

```bash
cargo build --release
```

The binary will be written to:

```text
target/release/binary-mask-antialias
```

You can also run it directly during development:

```bash
cargo run -- input.png output.png
```

## Quick start

Convert a binary or grayscale mask to a smoothed grayscale mask:

```bash
cargo run -- input-mask.png output-mask.png
```

Use the exact Euclidean distance-field mode with a wider edge transition:

```bash
cargo run -- input-mask.png output-mask.png \
  --mode quality \
  --radius 1.75
```

Write white RGBA pixels with the mask stored in the alpha channel:

```bash
cargo run -- input-mask.png output-rgba.png \
  --output-format rgba-alpha
```

Treat dark pixels as foreground:

```bash
cargo run -- input-mask.png output-mask.png --invert
```

## CLI options

```text
binary-mask-antialias [OPTIONS] <INPUT> <OUTPUT>
```

Important options:

| Option | Default | Description |
| --- | --- | --- |
| `--mode <fast|balanced|quality|contour>` | `quality` | Anti-aliasing algorithm. |
| `--threshold <0..255>` | `128` | Pixels greater than or equal to this value are foreground. |
| `--radius <float>` | `1.5` | Edge transition width for distance-field modes. |
| `--invert` | off | Treat dark pixels as foreground. |
| `--curve <linear|smoothstep>` | `linear` | Alpha ramp curve for distance-field modes. |
| `--output-format <luma|rgba-alpha>` | `luma` | Output PNG representation. |
| `--stats` | off | Print image size, selected options, and elapsed time to stderr. |

Contour-only options:

| Option | Default | Description |
| --- | --- | --- |
| `--supersample <n>` | `4` | Supersampling grid size, accepted range `1..=64`. |
| `--simplify <float>` | `0.75` | Contour simplification tolerance in source-pixel units. |
| `--smooth-iters <n>` | `2` | Chaikin smoothing iteration count. |
| `--smooth-image-edges` | off | Allow smoothing of contours that touch the image boundary. |
| `--adaptive-supersample` | off | Supersample only near an automatically detected edge band. |
| `--edge-band <float>` | `2.0` | Adaptive edge band width in source pixels. |

Run the generated help for the authoritative option list:

```bash
cargo run -- --help
```

## Choosing a mode

| Mode | Use it when | Notes |
| --- | --- | --- |
| `fast` | You need the cheapest smoothing pass. | Useful for quick previews. |
| `balanced` | You want a speed/quality trade-off. | Uses the core library's chamfer distance approximation. |
| `quality` | You want the default high-quality result. | Uses the core library's exact squared Euclidean distance transform. |
| `contour` | You want smoother large staircase edges. | Uses contour extraction, simplification, smoothing, and supersampled rasterization. |

## Debug diagnostics

Build with the optional `debug` feature and pass `--debug-timings`:

```bash
cargo run --features debug -- input.png output.png --debug-timings --stats
```

`--debug-timings` is only available when the crate is compiled with
`--features debug`.

## Development

Common checks:

```bash
cargo fmt --check
cargo test
cargo test --features debug
```

Because this crate depends on `../binary-mask-antialias`, run the commands from a
checkout where the sibling library path exists, or update the path dependency
before testing.

## Documentation for AI coding agents

Agent-facing project instructions are maintained in [`docs/AGENTS.md`](docs/AGENTS.md).
Human-facing usage documentation should stay in this README.

## License

This project is licensed under the [MIT License](LICENSE).
