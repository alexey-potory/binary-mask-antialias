# AI Agent Guide

This file contains repository-specific instructions for AI coding agents working
on `binary-mask-antialias-cli`.

## Project overview

`binary-mask-antialias-cli` is a Rust command-line application that wraps the
sibling `binary-mask-antialias` library. It reads a PNG mask, applies the core
library's anti-aliasing algorithm, and saves the result as either a grayscale PNG
or a white RGBA PNG with the anti-aliased mask in the alpha channel.

The CLI implementation lives in `src/main.rs` and is intentionally small:

- `Cli` defines command-line parsing through `clap` derive macros.
- `validate_cli` checks numeric invariants that `clap` does not enforce by type.
- `main` loads the input image, builds `AaOptions`, invokes `antialias_mask`, and
  writes the selected output format.
- `save_luma` and `save_rgba_alpha` isolate PNG output construction.

## Repository layout

```text
.
├── AGENTS.md          # Root pointer to this guide
├── Cargo.toml         # Package metadata, features, and dependencies
├── LICENSE            # Project license
├── README.md          # Human-facing GitHub documentation
├── docs/
│   └── AGENTS.md      # Agent-facing instructions
└── src/
    └── main.rs        # CLI implementation and unit tests
```

This crate is expected to sit beside the core library crate:

```text
../binary-mask-antialias
```

Do not assume tests can pass unless that sibling path exists or the dependency is
updated intentionally.

## Build, test, and format commands

Run these commands from the repository root:

```bash
cargo fmt --check
cargo test
cargo test --features debug
cargo run -- --help
```

For a manual smoke test with real PNG files:

```bash
cargo run -- input-mask.png output-mask.png --mode quality --stats
cargo run -- input-mask.png output-rgba.png --output-format rgba-alpha
```

## Engineering conventions

- Keep the CLI thin. Algorithm changes belong in the sibling library, not here.
- Prefer adding options by mapping directly to existing `AaOptions` builder
  methods.
- Validate user-facing numeric arguments before image processing starts.
- Keep error messages actionable and tied to the relevant flag name.
- Avoid adding new runtime dependencies unless they materially improve CLI
  usability.
- Keep examples copy-pasteable and use real flag names from `clap`.
- Preserve the output behavior:
  - `luma` writes one byte per pixel.
  - `rgba-alpha` writes white RGB values and stores the mask in alpha.

## Testing checklist

When changing argument parsing or validation, add or update unit tests in
`src/main.rs` for:

1. Default parsing from minimal positional arguments.
2. Non-default parsing for every changed flag.
3. Rejection of invalid numeric values.
4. Boundary values that should remain valid.

When changing output writing, test:

1. Pixel dimensions are preserved.
2. Grayscale output bytes match the supplied alpha mask.
3. RGBA output uses `[255, 255, 255, alpha]` for each pixel.
4. Length mismatches return errors instead of silently writing corrupt images.

When changing integration with the core library, prefer small deterministic PNG
fixtures or generated test images. Avoid committing large binary fixtures unless
they are required for regression coverage.

## Feature flags

The `debug` feature forwards to `binary-mask-antialias/debug` and exposes the
`--debug-timings` CLI flag. Keep all debug-only code behind
`#[cfg(feature = "debug")]` so default builds remain clean.

## Documentation rules

- Keep `README.md` focused on human users: purpose, setup, examples, option
  overview, development commands, and license.
- Keep this file focused on agent behavior: layout, commands, conventions,
  constraints, and verification.
- If CLI behavior changes, update both `README.md` and tests in the same change.
- Do not duplicate detailed algorithm documentation from the core library; link
  or refer to the library crate instead.

## Safety and robustness

- Treat input files as untrusted. Preserve the current pattern of returning
  contextual errors instead of panicking.
- Do not introduce network access.
- Do not write files other than the explicit output path, except temporary files
  in tests.
- Keep validation for dimensions, lengths, and finite numeric values close to the
  code that uses them.

## Definition of done

A change is ready when:

- User-facing behavior is documented or intentionally unchanged.
- Relevant tests have been added or updated.
- `cargo fmt --check`, `cargo test`, and `cargo test --features debug` pass in
  an environment with Rust installed and the sibling library available.
- The final response clearly states any checks that could not be run.
