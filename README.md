# Smooth edges for binary masks

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-orange.svg)](https://www.rust-lang.org/)
[![Unsafe Forbidden](https://img.shields.io/badge/unsafe-forbidden-success.svg)](#)

This repository is a Rust workspace for anti-aliasing hard-edged binary raster
masks. It contains both the reusable library crate and a command-line tool for
turning black-white or grayscale mask PNGs into smoother anti-aliased alpha
masks.

Use this project when you have segmentation masks, thresholded bitmaps,
glyph-like shapes, stencils, binary mattes, or other raster masks that need
smoother edges without changing the output resolution.

## Workspace crates

| Crate                       | Path                               | Purpose                                                         |
| --------------------------- | ---------------------------------- | --------------------------------------------------------------- |
| `binary-mask-antialias`     | `crates/binary-mask-antialias`     | Core Rust library for anti-aliasing grayscale or boolean masks. |
| `binary-mask-antialias-cli` | `crates/binary-mask-antialias-cli` | CLI wrapper for processing PNG masks from the terminal.         |

The workspace uses Cargo resolver `2` so features are resolved per package more
predictably in multi-crate builds.

## Repository layout

```text
.
├── Cargo.toml
├── LICENSE
├── README.md
└── crates/
    ├── binary-mask-antialias/
    │   ├── Cargo.toml
    │   ├── README.md
    │   ├── docs/AGENTS.md
    │   ├── src/lib.rs
    │   └── tests/basic.rs
    └── binary-mask-antialias-cli/
        ├── Cargo.toml
        ├── README.md
        ├── docs/AGENTS.md
        └── src/main.rs
```

## Features

* Anti-aliases 8-bit grayscale masks and pre-thresholded boolean masks.
* Returns row-major `Vec<u8>` alpha values where `0` is transparent/background
  and `255` is opaque/foreground.
* Provides four algorithm modes:

    * `fast`: low-cost integral-image box coverage.
    * `balanced`: approximate signed-distance field via chamfer distance.
    * `quality`: exact Euclidean signed-distance field.
    * `contour`: contour extraction, optional simplification/smoothing, and
      supersampled rasterization.
* Includes a PNG-based CLI for quick visual checks and pipeline experiments.
* Optional `debug` feature for timing diagnostics and contour statistics.
* Safe Rust only in the library crate: `unsafe` code is forbidden.

## Requirements

* Rust stable toolchain.
* Cargo.
* PNG input files for CLI usage.

## Building the workspace

From the repository root:

```bash
cargo build --workspace
```

Build optimized binaries:

```bash
cargo build --workspace --release
```

The CLI binary is named `binary-mask-antialias` and is produced by the
`binary-mask-antialias-cli` package.

## Using the core crate from Git

The core library can be used directly from this GitHub repository before it is published to crates.io.

Add it to your `Cargo.toml`:

```toml
[dependencies]
binary-mask-antialias = { git = "https://github.com/alexey-potory/binary-mask-antialias.git", package = "binary-mask-antialias" }
```

To pin the dependency to a release tag:

```toml
[dependencies]
binary-mask-antialias = { git = "https://github.com/alexey-potory/binary-mask-antialias.git", tag = "v0.1.0", package = "binary-mask-antialias" }
```

To use the latest code from `master` explicitly:

```toml
[dependencies]
binary-mask-antialias = { git = "https://github.com/alexey-potory/binary-mask-antialias.git", branch = "master", package = "binary-mask-antialias" }
```

Then import the crate in Rust using underscores:

```rust
use binary_mask_antialias::{antialias_mask_alpha, AaMode, AaOptions};
```

Example:

```rust
use binary_mask_antialias::{antialias_mask_alpha, AaMode, AaOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let width = 4;
    let height = 4;

    let mask = vec![
        255, 255, 0, 0,
        255, 255, 0, 0,
        255, 255, 0, 0,
        255, 255, 0, 0,
    ];

    let alpha = antialias_mask_alpha(
        width,
        height,
        &mask,
        AaOptions::new(AaMode::Quality).with_radius(1.5),
    )?;

    assert_eq!(alpha.len(), mask.len());

    Ok(())
}
```


## CLI quick start

Run the CLI from the workspace root:

```bash
cargo run -p binary-mask-antialias-cli -- input-mask.png output-mask.png
```

Use the default high-quality mode with a wider edge transition:

```bash
cargo run -p binary-mask-antialias-cli -- input-mask.png output-mask.png \
  --mode quality \
  --radius 1.75
```

Write white RGBA pixels with the anti-aliased mask stored in the alpha channel:

```bash
cargo run -p binary-mask-antialias-cli -- input-mask.png output-rgba.png \
  --output-format rgba-alpha
```

Install the CLI locally from the workspace checkout:

```bash
cargo install --path crates/binary-mask-antialias-cli
```

See `crates/binary-mask-antialias-cli/README.md` for the full CLI option
reference.

## Debug diagnostics

The library and CLI both expose an optional `debug` feature.

Run library tests with debug diagnostics enabled:

```bash
cargo test -p binary-mask-antialias --features debug
```

Run the CLI with debug timing output:

```bash
cargo run -p binary-mask-antialias-cli --features debug -- \
  input-mask.png output-mask.png \
  --debug-timings --stats
```

`--debug-timings` is available only when the CLI is compiled with
`--features debug`.

## Development

Recommended checks from the workspace root:

```bash
cargo fmt --all --check
cargo test --workspace
cargo test -p binary-mask-antialias --features debug
cargo test -p binary-mask-antialias-cli --features debug
cargo clippy --workspace --all-targets -- -D warnings
```

Run package-specific commands when you are changing only one crate:

```bash
cargo test -p binary-mask-antialias
cargo test -p binary-mask-antialias-cli
```

## Documentation for AI coding agents

Agent-facing documentation lives in each crate:

* `crates/binary-mask-antialias/docs/AGENTS.md`
* `crates/binary-mask-antialias-cli/docs/AGENTS.md`

Human-facing usage documentation should stay in this root README and in each
crate README. Rust API details should stay close to the code in rustdoc comments.

## License

This workspace is licensed under the MIT License.