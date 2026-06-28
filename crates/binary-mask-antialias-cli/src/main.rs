use std::path::PathBuf;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use clap::{Parser, ValueEnum};
use image::{ImageBuffer, Luma, Rgba};
use binary_mask_antialias::{antialias_mask, AaMode, AaOptions, EdgeCurve};

#[derive(Debug, Parser)]
#[command(name = "binary-mask-antialias")]
#[command(about = "Anti-alias black-white PNG masks", long_about = None)]
struct Cli {
    /// Input black-white or grayscale mask PNG.
    input: PathBuf,

    /// Output PNG path.
    output: PathBuf,

    /// Anti-aliasing mode.
    #[arg(short, long, value_enum, default_value = "quality")]
    mode: ModeArg,

    /// Foreground threshold. Default treats pixels >= 128 as white foreground.
    #[arg(short, long, default_value_t = 128)]
    threshold: u8,

    /// Edge transition width in pixels. Try 1.25..2.0.
    /// Used by fast / balanced / quality modes.
    #[arg(short, long, default_value_t = 1.5)]
    radius: f32,

    /// Treat dark pixels as foreground.
    #[arg(long)]
    invert: bool,

    /// Alpha ramp curve for distance-field modes.
    #[arg(long, value_enum, default_value = "linear")]
    curve: CurveArg,

    /// Output image format.
    #[arg(long, value_enum, default_value = "luma")]
    output_format: OutputFormatArg,

    /// Supersampling grid size for contour mode.
    #[arg(long, default_value_t = 4)]
    supersample: u32,

    /// Simplification tolerance for contour mode, in source-pixel units.
    #[arg(long, default_value_t = 0.75)]
    simplify: f32,

    /// Number of Chaikin smoothing iterations for contour mode.
    #[arg(long, default_value_t = 2)]
    smooth_iters: u32,

    /// Allow contour smoothing to modify contours on the outer image boundary.
    /// By default, image-edge contours are preserved to avoid rounded clipped corners.
    #[arg(long)]
    smooth_image_edges: bool,

    /// Use full contour supersampling only near an automatically detected edge band.
    /// Outside that band, contour mode writes solid 0/255 from the original binary mask.
    #[arg(long)]
    adaptive_supersample: bool,

    /// Width of the adaptive edge band, in source pixels.
    #[arg(long, default_value_t = 2.0)]
    edge_band: f32,

    /// Print timing and image size to stderr.
    #[arg(long)]
    stats: bool,

    /// Print detailed per-stage timing logs to stderr.
    ///
    /// Available only when built with `--features debug`.
    #[cfg(feature = "debug")]
    #[arg(long)]
    debug_timings: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ModeArg {
    Fast,
    Balanced,
    Quality,
    Contour,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum CurveArg {
    Linear,
    Smoothstep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OutputFormatArg {
    /// Write an 8-bit grayscale PNG mask.
    Luma,
    /// Write white RGBA where the anti-aliased mask is the alpha channel.
    RgbaAlpha,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    validate_cli(&cli)?;

    let started = Instant::now();

    let image = image::ImageReader::open(&cli.input)
        .with_context(|| format!("failed to open {}", cli.input.display()))?
        .decode()
        .with_context(|| format!("failed to decode {}", cli.input.display()))?
        .to_luma8();
    let (width, height) = image.dimensions();
    let options = AaOptions::new(match cli.mode {
        ModeArg::Fast => AaMode::Fast,
        ModeArg::Balanced => AaMode::Balanced,
        ModeArg::Quality => AaMode::Quality,
        ModeArg::Contour => AaMode::Contour,
    })
    .with_threshold(cli.threshold)
    .with_radius(cli.radius)
    .with_invert(cli.invert)
    .with_curve(match cli.curve {
        CurveArg::Linear => EdgeCurve::Linear,
        CurveArg::Smoothstep => EdgeCurve::Smoothstep,
    })
    .with_contour_supersample(cli.supersample)
    .with_contour_simplify(cli.simplify)
    .with_contour_smooth_iters(cli.smooth_iters)
    .with_contour_preserve_image_edges(!cli.smooth_image_edges)
    .with_contour_adaptive_supersample(cli.adaptive_supersample)
    .with_contour_edge_band(cli.edge_band);

    #[cfg(feature = "debug")]
    let options = options.with_debug(cli.debug_timings);

    let output = antialias_mask(width, height, image.as_raw(), options)?;

    #[cfg(feature = "debug")]
    let debug_info = output.debug;
    let alpha = output.alpha;

    match cli.output_format {
        OutputFormatArg::Luma => save_luma(&cli.output, width, height, alpha)?,
        OutputFormatArg::RgbaAlpha => save_rgba_alpha(&cli.output, width, height, &alpha)?,
    }
    let total_elapsed = started.elapsed();

    if cli.stats {
        eprintln!(
            "binary-mask-antialias: {}x{}, mode={:?}, radius={}, supersample={}, simplify={}, smooth_iters={}, preserve_image_edges={}, adaptive_supersample={}, edge_band={}, elapsed={:.2?}",
            width,
            height,
            cli.mode,
            cli.radius,
            cli.supersample,
            cli.simplify,
            cli.smooth_iters,
            !cli.smooth_image_edges,
            cli.adaptive_supersample,
            cli.edge_band,
            total_elapsed
        );
    }

    #[cfg(feature = "debug")]
    if cli.debug_timings {
        if let Some(debug_info) = debug_info.as_ref() {
            debug_info.print_to_stderr();
        }
    }

    Ok(())
}

fn validate_cli(cli: &Cli) -> Result<()> {
    if !cli.radius.is_finite() || cli.radius <= 0.0 {
        bail!("--radius must be a finite positive number");
    }
    if cli.supersample == 0 || cli.supersample > 64 {
        bail!("--supersample must be in 1..=64");
    }
    if !cli.simplify.is_finite() || cli.simplify < 0.0 {
        bail!("--simplify must be a finite number >= 0");
    }
    if !cli.edge_band.is_finite() || cli.edge_band < 0.0 {
        bail!("--edge-band must be a finite number >= 0");
    }
    Ok(())
}

fn save_luma(path: &PathBuf, width: u32, height: u32, data: Vec<u8>) -> Result<()> {
    let out: ImageBuffer<Luma<u8>, Vec<u8>> = ImageBuffer::from_vec(width, height, data)
        .context("failed to construct luma output image")?;
    out.save(path)
        .with_context(|| format!("failed to save {}", path.display()))?;
    Ok(())
}

fn save_rgba_alpha(path: &PathBuf, width: u32, height: u32, alpha: &[u8]) -> Result<()> {
    let mut data = Vec::with_capacity(alpha.len() * 4);
    for &a in alpha {
        data.extend_from_slice(&[255, 255, 255, a]);
    }

    let out: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_vec(width, height, data)
        .context("failed to construct RGBA output image")?;
    out.save(path)
        .with_context(|| format!("failed to save {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_png_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time should be after the Unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "binary-mask-antialias-cli-{label}-{}-{nanos}.png",
            std::process::id()
        ))
    }

    #[test]
    fn parses_expected_defaults() {
        let cli = Cli::try_parse_from(["binary-mask-antialias", "input.png", "output.png"])
            .expect("minimal arguments should parse");

        assert_eq!(cli.input, PathBuf::from("input.png"));
        assert_eq!(cli.output, PathBuf::from("output.png"));
        assert_eq!(cli.mode, ModeArg::Quality);
        assert_eq!(cli.threshold, 128);
        assert_eq!(cli.radius, 1.5);
        assert!(!cli.invert);
        assert_eq!(cli.curve, CurveArg::Linear);
        assert_eq!(cli.output_format, OutputFormatArg::Luma);
        assert_eq!(cli.supersample, 4);
        assert_eq!(cli.simplify, 0.75);
        assert_eq!(cli.smooth_iters, 2);
        assert!(!cli.smooth_image_edges);
        assert!(!cli.adaptive_supersample);
        assert_eq!(cli.edge_band, 2.0);
        assert!(!cli.stats);
    }

    #[test]
    fn parses_non_default_flags() {
        let cli = Cli::try_parse_from([
            "binary-mask-antialias",
            "in.png",
            "out.png",
            "--mode",
            "contour",
            "--threshold",
            "200",
            "--radius",
            "2.25",
            "--invert",
            "--curve",
            "smoothstep",
            "--output-format",
            "rgba-alpha",
            "--supersample",
            "8",
            "--simplify",
            "0.25",
            "--smooth-iters",
            "4",
            "--smooth-image-edges",
            "--adaptive-supersample",
            "--edge-band",
            "3.5",
            "--stats",
        ])
        .expect("explicit flags should parse");

        assert_eq!(cli.mode, ModeArg::Contour);
        assert_eq!(cli.threshold, 200);
        assert_eq!(cli.radius, 2.25);
        assert!(cli.invert);
        assert_eq!(cli.curve, CurveArg::Smoothstep);
        assert_eq!(cli.output_format, OutputFormatArg::RgbaAlpha);
        assert_eq!(cli.supersample, 8);
        assert_eq!(cli.simplify, 0.25);
        assert_eq!(cli.smooth_iters, 4);
        assert!(cli.smooth_image_edges);
        assert!(cli.adaptive_supersample);
        assert_eq!(cli.edge_band, 3.5);
        assert!(cli.stats);
    }

    #[test]
    fn validation_rejects_invalid_numeric_options() {
        let base = Cli::try_parse_from(["binary-mask-antialias", "in.png", "out.png"])
            .expect("minimal arguments should parse");

        let mut cli = base;
        cli.radius = 0.0;
        assert!(validate_cli(&cli).is_err());

        cli.radius = f32::NAN;
        assert!(validate_cli(&cli).is_err());

        cli.radius = 1.0;
        cli.supersample = 0;
        assert!(validate_cli(&cli).is_err());

        cli.supersample = 65;
        assert!(validate_cli(&cli).is_err());

        cli.supersample = 1;
        cli.simplify = -0.1;
        assert!(validate_cli(&cli).is_err());

        cli.simplify = f32::INFINITY;
        assert!(validate_cli(&cli).is_err());

        cli.simplify = 0.0;
        cli.edge_band = -1.0;
        assert!(validate_cli(&cli).is_err());

        cli.edge_band = f32::NAN;
        assert!(validate_cli(&cli).is_err());

        cli.edge_band = 0.0;
        validate_cli(&cli).expect("valid boundary values should pass");
    }

    #[test]
    fn save_luma_writes_expected_png_pixels() -> Result<()> {
        let path = temp_png_path("luma");
        let pixels = vec![0, 64, 192, 255];

        save_luma(&path, 2, 2, pixels.clone())?;
        let image = image::ImageReader::open(&path)?.decode()?.to_luma8();
        assert_eq!(image.dimensions(), (2, 2));
        assert_eq!(image.as_raw(), &pixels);

        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn save_rgba_alpha_writes_white_pixels_with_alpha_mask() -> Result<()> {
        let path = temp_png_path("rgba-alpha");
        let alpha = vec![0, 128, 255];

        save_rgba_alpha(&path, 3, 1, &alpha)?;
        let image = image::ImageReader::open(&path)?.decode()?.to_rgba8();
        assert_eq!(image.dimensions(), (3, 1));
        assert_eq!(
            image.as_raw(),
            &[255, 255, 255, 0, 255, 255, 255, 128, 255, 255, 255, 255]
        );

        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn save_helpers_reject_length_mismatches() {
        let luma_path = temp_png_path("bad-luma");
        let rgba_path = temp_png_path("bad-rgba");

        assert!(save_luma(&luma_path, 2, 2, vec![0, 255, 0]).is_err());
        assert!(save_rgba_alpha(&rgba_path, 2, 2, &[0, 255, 0]).is_err());
    }
}
