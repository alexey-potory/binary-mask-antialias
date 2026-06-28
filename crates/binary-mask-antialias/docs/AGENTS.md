# AI Agent Guide

This file contains repository-specific instructions for AI coding agents working
on `binary-mask-antialias`.

## Project overview

`binary-mask-antialias` is a Rust library that converts binary or thresholded
raster masks into anti-aliased alpha masks. The public API lives in `src/lib.rs`
and exposes:

- `antialias_mask` / `antialias_mask_alpha` for 8-bit grayscale masks.
- `antialias_binary` / `antialias_binary_alpha` for already-thresholded masks.
- `AaOptions`, `AaMode`, `EdgeCurve`, and `MaskAaError` for configuration and
  error handling.
- Feature-gated debug types and methods behind `--features debug`.

The crate forbids unsafe Rust with `#![forbid(unsafe_code)]`. Do not introduce
`unsafe` code.

## Repository layout

```text
.
├── Cargo.toml          # Crate metadata, features, and dependencies
├── LICENSE             # Project license
├── README.md           # Human-facing GitHub documentation
├── docs/
│   └── AGENTS.md       # Agent-facing instructions
├── src/
│   └── lib.rs          # Library implementation and unit tests
└── tests/
    └── basic.rs        # Integration tests for the public API
```

## Build, test, and format commands

Run these commands from the repository root:

```bash
cargo fmt --check
cargo test
cargo test --features debug
```

When changing public API behavior, add or update integration tests in
`tests/basic.rs`. When changing private algorithms, also consider crate-internal
unit tests in `src/lib.rs` if the behavior is easier to validate there.

## Engineering conventions

- Keep the public API small and stable. Prefer extending `AaOptions` with
  builder-style methods over adding many new top-level functions.
- Preserve row-major output order and the `width * height` output length
  invariant for every successful call.
- Keep validation errors explicit and testable through `MaskAaError`.
- Maintain `debug` as an optional feature. Debug-only fields and methods must be
  guarded with `#[cfg(feature = "debug")]`.
- Avoid new dependencies unless they are clearly justified. The current runtime
  dependency is `rayon`.
- Keep examples copy-pasteable and small.

## Algorithm notes

- `Fast` mode uses integral-image box coverage.
- `Balanced` mode uses an 8-neighbour chamfer signed-distance field.
- `Quality` mode uses a separable squared Euclidean distance transform.
- `Contour` mode extracts contours, optionally simplifies and smooths them, and
  rasterizes polygons with supersampling.

When modifying an algorithm, verify at least these cases:

1. Empty masks remain all `0`.
2. Full masks remain all `255`.
3. Edge masks produce at least some intermediate alpha values when smoothing is
   expected.
4. Invalid dimensions and invalid options return `MaskAaError` instead of
   panicking.
5. `debug` builds still compile and report relevant stages.

## Documentation rules

- Keep `README.md` focused on human users: what the crate does, how to install
  it, quick examples, mode selection, development commands, and license.
- Keep this file focused on agent behavior: repo layout, commands, conventions,
  constraints, and verification.
- Do not duplicate long implementation details in both files. Link between docs
  when needed.

## Security and safety

- Do not add `unsafe` blocks.
- Do not add network access, file-system side effects, or image I/O to the core
  library without an explicit design decision. The library should operate on
  caller-provided buffers.
- Check arithmetic involving dimensions and buffer lengths for overflow or
  mismatch before indexing.

## Definition of done

A change is ready when:

- Public behavior is documented or intentionally unchanged.
- Relevant tests have been added or updated.
- `cargo fmt --check`, `cargo test`, and `cargo test --features debug` pass in
  an environment with Rust installed.
- The final response clearly states any checks that could not be run.
