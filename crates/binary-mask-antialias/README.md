# binary-mask-antialias

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-orange.svg)](https://www.rust-lang.org/)
[![Unsafe Forbidden](https://img.shields.io/badge/unsafe-forbidden-success.svg)](#)

`binary-mask-antialias` is a small Rust library for turning hard-edged 8-bit or
already-thresholded binary raster masks into anti-aliased alpha masks.

It is useful when you have a segmentation mask, thresholded bitmap, glyph-like
shape, stencil, or binary matte and need smoother edges without changing the
output resolution.

## Features

- Works with 8-bit grayscale masks and pre-thresholded `bool` masks.
- Returns row-major `Vec<u8>` alpha values where `0` is transparent and `255` is
  opaque.
- Provides four quality/performance modes:
  - `Fast`: integral-image box coverage.
  - `Balanced`: chamfer signed-distance field.
  - `Quality`: exact Euclidean signed-distance field.
  - `Contour`: contour extraction, simplification, smoothing, and supersampled
    rasterization.
- Optional `debug` feature for per-stage timings and contour statistics.
- Safe Rust only: the crate forbids `unsafe` code.

## Installation

Add the crate to your `Cargo.toml`:

```toml
[dependencies]
binary-mask-antialias = "0.1"
```

When working from a local checkout, use a path dependency instead:

```toml
[dependencies]
binary-mask-antialias = { path = "../binary-mask-antialias" }
```

## Quick start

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

## Choosing a mode

| Mode | Use it when | Notes |
| --- | --- | --- |
| `AaMode::Fast` | You need the cheapest smoothing pass. | Uses local box coverage and can look softer. |
| `AaMode::Balanced` | You want a good speed/quality trade-off. | Uses an 8-neighbour chamfer distance approximation. |
| `AaMode::Quality` | You want the default high-quality result. | Uses an exact squared Euclidean distance transform. |
| `AaMode::Contour` | You want smoother large staircase edges. | Reconstructs contours, optionally simplifies and smooths them, then rasterizes with supersampling. |

For distance-field modes, `AaOptions::radius` controls the transition width in
pixels. Typical values are in the `1.25..2.0` range.

## Working with binary masks

If your data is already thresholded, call the binary API and skip the grayscale
thresholding step:

```rust
use binary_mask_antialias::{antialias_binary_alpha, AaMode, AaOptions};

let inside = vec![true, true, false, false];
let alpha = antialias_binary_alpha(
    2,
    2,
    &inside,
    AaOptions::new(AaMode::Balanced),
)
.expect("anti-aliasing should succeed");
```

## Performance snapshot

### Key takeaways

- **All tested configurations completed successfully** across both masks and all four image sizes.
- **Fast mode is the quickest baseline**, averaging **20.2 ms** across all runs.
- **Contour mode scales very well on these masks**: the heavier `8x` contour preset averaged **27.5 ms**, making it about **3.0× faster** than the `quality r1.5` preset in this run.
- **Quality mode is the most expensive family** in this benchmark, with `quality r1.5` averaging **83.6 ms** and reaching about **247.4 ms** on the largest feather mask.
- On `2048×2048` masks, the fastest tested configuration stayed around **44.4 ms**, while the slowest quality preset was around **234.8 ms**.

### Average runtime by configuration

| Configuration | Average | Min | Max | Relative to quality r1.5 |
| --- | --- | --- | --- | --- |
| Fast r1.5 | 20.2 | 7.8 | 47.1 | 4.1× |
| Balanced r1.5 | 52.8 | 9.3 | 142.1 | 1.6× |
| Quality r1.0 | 82.6 | 9.3 | 231.4 | 1.0× |
| Quality r1.5 | 83.6 | 8.9 | 247.4 | 1.0× |
| Quality r2.0 | 82.7 | 9.0 | 234.2 | 1.0× |
| Contour 4x | 23.3 | 8.2 | 53.2 | 3.6× |
| Contour 8x | 27.5 | 8.5 | 68.4 | 3.0× |

### Largest-mask runtime

Average runtime on `2048×2048` masks:

| Configuration | Average runtime |
| --- | --- |
| Fast r1.5 | 44.4 ms |
| Balanced r1.5 | 141.6 ms |
| Quality r1.0 | 227.3 ms |
| Quality r1.5 | 234.8 ms |
| Quality r2.0 | 229.6 ms |
| Contour 4x | 46.8 ms |
| Contour 8x | 59.4 ms |

### Practical mode guidance

| Use case | Suggested preset | Why |
| --- | --- | --- |
| Fast previews or batch sweeps | `--mode fast --radius 1.5` | Lowest average runtime and good enough for quick visual checks. |
| General-purpose README demo | `--mode contour --supersample 8 --simplify 1 --smooth-iters 3` | Strong visual smoothing with excellent measured runtime on the tested masks. |
| Conservative smooth edges | `--mode quality --radius 1.5 --curve smoothstep` | Distance-field based result with predictable soft edge behavior. |
| Softer edge transition | `--mode quality --radius 2.0 --curve smoothstep` | Slightly wider transition band for rough binary masks. |

## Debug diagnostics

Enable debug diagnostics at build time, then opt in at runtime:

```bash
cargo test --features debug
```

```rust
use binary_mask_antialias::{antialias_mask, AaMode, AaOptions};

let mask = vec![0, 255, 255, 0];
let out = antialias_mask(
    2,
    2,
    &mask,
    AaOptions::new(AaMode::Contour).with_debug(true),
)
.expect("anti-aliasing should succeed");

if let Some(debug) = out.debug() {
    eprintln!("{debug}");
}
```

The debug feature is compile-time gated. Without `--features debug`, debug-only
fields and methods are not part of the public API.

## Development

Common checks:

```bash
cargo fmt --check
cargo test
cargo test --features debug
```

The integration tests live in `tests/basic.rs`; crate-internal tests live at the
bottom of `src/lib.rs`.

## Documentation for AI coding agents

Agent-facing project instructions are maintained in [`docs/AGENTS.md`](docs/AGENTS.md).
Human-facing documentation should stay in this README and rustdoc comments.

## License

This project is licensed under the [MIT License](LICENSE).
