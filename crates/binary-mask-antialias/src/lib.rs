//! Anti-aliasing for binary and thresholded raster masks.
//!
//! The main entry point is [`antialias_mask`]. It accepts an 8-bit grayscale
//! mask, thresholds it into foreground/background, and returns [`AaOutput`].
//! The output always contains the anti-aliased alpha mask and can optionally
//! contain debug information when the `debug` feature is enabled.
//!
//! Modes:
//! - [`AaMode::Fast`]: integral-image box coverage, lowest cost.
//! - [`AaMode::Balanced`]: 8-neighbour chamfer signed-distance field.
//! - [`AaMode::Quality`]: exact Euclidean signed-distance field using the
//!   separable squared EDT by Felzenszwalb/Huttenlocher.
//! - [`AaMode::Contour`]: contour extraction, optional simplification,
//!   Chaikin smoothing, and supersampled rasterization. This is slower than
//!   the SDF modes but can substantially improve large staircase edges by
//!   reconstructing a smoother contour.

#![forbid(unsafe_code)]

use rayon::prelude::*;
use std::collections::HashMap;
use std::fmt;
#[cfg(feature = "debug")]
use std::time::{Duration, Instant};

const INF: f32 = 1.0e20;
const SQRT_2: f32 = std::f32::consts::SQRT_2;
const EDGE_EPS: f32 = 1.0e-4;

/// Anti-aliasing algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AaMode {
    /// Fast integral-image box coverage. Very cheap, can look slightly soft.
    Fast,
    /// Approximate signed distance field via 8-neighbour chamfer distance.
    Balanced,
    /// Exact Euclidean distance transform signed distance field.
    Quality,
    /// Contour extraction + smoothing + supersampled rasterization.
    ///
    /// This mode tries to improve large staircase edges by converting the
    /// binary mask into polygonal contours, optionally simplifying them,
    /// smoothing them with Chaikin corner cutting, and finally rasterizing
    /// back to the original resolution with supersampling.
    Contour,
}

/// Mapping from signed distance to output alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeCurve {
    /// Linear coverage ramp. Best default for masks used as alpha.
    Linear,
    /// Cubic smoothstep ramp. Slightly softer visual edge.
    Smoothstep,
}

/// Settings for mask anti-aliasing.
#[derive(Debug, Clone, Copy)]
pub struct AaOptions {
    /// Algorithm choice.
    pub mode: AaMode,
    /// Input pixels `>= threshold` are foreground unless `invert` is true.
    pub threshold: u8,
    /// Edge transition width in pixels. Typical values: `1.25..2.0`.
    /// `1.0` is very sharp; larger values produce a softer edge.
    ///
    /// Used by `fast`, `balanced`, and `quality` modes.
    pub radius: f32,
    /// Treat dark pixels as foreground instead of bright pixels.
    pub invert: bool,
    /// Alpha ramp shape for distance-field modes.
    pub curve: EdgeCurve,
    /// Supersampling grid size for [`AaMode::Contour`]. `4` means 4x4 samples
    /// per destination pixel.
    pub contour_supersample: u32,
    /// Ramer-Douglas-Peucker tolerance, in source-pixel units, applied to
    /// extracted contours before smoothing in [`AaMode::Contour`].
    pub contour_simplify: f32,
    /// Number of Chaikin smoothing iterations in [`AaMode::Contour`].
    pub contour_smooth_iters: u32,
    /// Keep contours that lie on the outer image boundary fixed in
    /// [`AaMode::Contour`].
    ///
    /// This prevents Chaikin smoothing from rounding/clipping objects that
    /// touch the canvas edge. Enabled by default.
    pub contour_preserve_image_edges: bool,
    /// When enabled, contour mode uses full supersampling only near the edge
    /// band and writes solid 0/255 values elsewhere from the original binary
    /// mask. This can greatly reduce rasterization cost at high supersampling.
    pub contour_adaptive_supersample: bool,
    /// Width of the adaptive edge band, in source pixels. Used only when
    /// [`AaOptions::contour_adaptive_supersample`] is enabled.
    pub contour_edge_band: f32,
    /// Collect per-stage diagnostic information in the returned [`AaOutput`].
    ///
    /// This field exists only when the crate is built with the `debug` feature.
    /// It is `false` by default, so enabling the feature does not add timing
    /// overhead unless this option is explicitly enabled.
    #[cfg(feature = "debug")]
    pub collect_debug: bool,
}

impl Default for AaOptions {
    fn default() -> Self {
        Self {
            mode: AaMode::Quality,
            threshold: 128,
            radius: 1.5,
            invert: false,
            curve: EdgeCurve::Linear,
            contour_supersample: 4,
            contour_simplify: 0.75,
            contour_smooth_iters: 2,
            contour_preserve_image_edges: true,
            contour_adaptive_supersample: false,
            contour_edge_band: 2.0,
            #[cfg(feature = "debug")]
            collect_debug: false,
        }
    }
}

impl AaOptions {
    /// Construct options with a selected mode and all other fields defaulted.
    pub fn new(mode: AaMode) -> Self {
        Self { mode, ..Self::default() }
    }

    pub fn with_threshold(mut self, threshold: u8) -> Self {
        self.threshold = threshold;
        self
    }

    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    pub fn with_invert(mut self, invert: bool) -> Self {
        self.invert = invert;
        self
    }

    pub fn with_curve(mut self, curve: EdgeCurve) -> Self {
        self.curve = curve;
        self
    }

    pub fn with_contour_supersample(mut self, contour_supersample: u32) -> Self {
        self.contour_supersample = contour_supersample;
        self
    }

    pub fn with_contour_simplify(mut self, contour_simplify: f32) -> Self {
        self.contour_simplify = contour_simplify;
        self
    }

    pub fn with_contour_smooth_iters(mut self, contour_smooth_iters: u32) -> Self {
        self.contour_smooth_iters = contour_smooth_iters;
        self
    }

    pub fn with_contour_preserve_image_edges(mut self, preserve: bool) -> Self {
        self.contour_preserve_image_edges = preserve;
        self
    }

    pub fn with_contour_adaptive_supersample(mut self, adaptive: bool) -> Self {
        self.contour_adaptive_supersample = adaptive;
        self
    }

    pub fn with_contour_edge_band(mut self, edge_band: f32) -> Self {
        self.contour_edge_band = edge_band;
        self
    }

    /// Enable or disable collecting debug information for the common API.
    ///
    /// This method exists only when the crate is built with the `debug` feature.
    #[cfg(feature = "debug")]
    pub fn with_debug(mut self, collect_debug: bool) -> Self {
        self.collect_debug = collect_debug;
        self
    }
}

/// Result returned by the common anti-aliasing APIs.
///
/// The output shape is intentionally stable for normal users: `alpha` is always
/// available. When the crate is built with the `debug` feature, callers may ask
/// for diagnostic data by setting [`AaOptions::with_debug(true)`].
#[derive(Debug, Clone)]
pub struct AaOutput {
    /// Anti-aliased alpha mask in row-major order.
    pub alpha: Vec<u8>,
    /// Optional debug information collected during processing.
    ///
    /// This field exists only when the crate is built with the `debug` feature.
    #[cfg(feature = "debug")]
    pub debug: Option<AaDebugInfo>,
}

impl AaOutput {
    fn new(alpha: Vec<u8>) -> Self {
        Self {
            alpha,
            #[cfg(feature = "debug")]
            debug: None,
        }
    }

    #[cfg(feature = "debug")]
    fn with_debug(alpha: Vec<u8>, debug: AaDebugInfo) -> Self {
        Self {
            alpha,
            debug: Some(debug),
        }
    }

    /// Borrow the anti-aliased alpha mask.
    pub fn alpha(&self) -> &[u8] {
        &self.alpha
    }

    /// Consume the output and return only the alpha mask.
    pub fn into_alpha(self) -> Vec<u8> {
        self.alpha
    }

    /// Borrow optional debug information.
    ///
    /// This method exists only when the crate is built with the `debug` feature.
    #[cfg(feature = "debug")]
    pub fn debug(&self) -> Option<&AaDebugInfo> {
        self.debug.as_ref()
    }
}

/// A measured processing stage returned by the debug APIs.
#[cfg(feature = "debug")]
#[derive(Debug, Clone)]
pub struct AaStageTiming {
    /// Stable short stage name, suitable for logs.
    pub name: &'static str,
    /// Wall-clock time spent in this stage.
    pub duration: Duration,
}

/// Extra contour-mode counters for debugging quality/performance trade-offs.
#[cfg(feature = "debug")]
#[derive(Debug, Clone, Copy, Default)]
pub struct ContourDebugStats {
    pub contours: usize,
    pub points_extracted: usize,
    pub points_after_simplify: usize,
    pub points_after_smoothing: usize,
    pub supersample: u32,
    pub preserve_image_edges: bool,
    pub adaptive_supersample: bool,
    pub edge_band: f32,
    pub adaptive_pixels: usize,
}

/// Debug timing information returned by the feature-gated debug APIs.
#[cfg(feature = "debug")]
#[derive(Debug, Clone)]
pub struct AaDebugInfo {
    pub mode: AaMode,
    pub width: u32,
    pub height: u32,
    pub stages: Vec<AaStageTiming>,
    pub contour: Option<ContourDebugStats>,
}

#[cfg(feature = "debug")]
impl AaDebugInfo {
    fn new(mode: AaMode, width: usize, height: usize) -> Self {
        Self {
            mode,
            width: width as u32,
            height: height as u32,
            stages: Vec::new(),
            contour: None,
        }
    }

    fn record(&mut self, name: &'static str, duration: Duration) {
        self.stages.push(AaStageTiming { name, duration });
    }

    fn extend_from(&mut self, other: AaDebugInfo) {
        self.stages.extend(other.stages);
        if other.contour.is_some() {
            self.contour = other.contour;
        }
    }

    /// Sum of all measured library stages.
    pub fn measured_total(&self) -> Duration {
        self.stages.iter().fold(Duration::ZERO, |acc, stage| acc + stage.duration)
    }

    /// Slowest measured library stage, if any.
    pub fn slowest_stage(&self) -> Option<&AaStageTiming> {
        self.stages.iter().max_by_key(|s| s.duration)
    }

    /// Print the human-readable debug report to stderr.
    pub fn print_to_stderr(&self) {
        eprintln!("{self}");
    }
}

#[cfg(feature = "debug")]
impl fmt::Display for AaDebugInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "binary-mask-antialias debug report:")?;
        writeln!(f, "  mode: {:?}", self.mode)?;
        writeln!(f, "  size: {}x{}", self.width, self.height)?;

        if self.stages.is_empty() {
            writeln!(f, "  stages: none")?;
        } else {
            writeln!(f, "  stages:")?;
            for stage in &self.stages {
                writeln!(f, "    {:<30} {:>10.3} ms", stage.name, ms(stage.duration))?;
            }
            writeln!(
                f,
                "    {:<30} {:>10.3} ms",
                "library_measured_total",
                ms(self.measured_total())
            )?;
        }

        if let Some(stage) = self.slowest_stage() {
            writeln!(
                f,
                "  slowest library stage: {} ({:.3} ms)",
                stage.name,
                ms(stage.duration)
            )?;
        }

        if let Some(contour) = self.contour {
            writeln!(f, "  contour stats:")?;
            writeln!(f, "    contours: {}", contour.contours)?;
            writeln!(f, "    points extracted: {}", contour.points_extracted)?;
            writeln!(f, "    points after simplify: {}", contour.points_after_simplify)?;
            writeln!(f, "    points after smoothing: {}", contour.points_after_smoothing)?;
            writeln!(f, "    supersample: {}", contour.supersample)?;
            writeln!(f, "    preserve_image_edges: {}", contour.preserve_image_edges)?;
            writeln!(f, "    adaptive_supersample: {}", contour.adaptive_supersample)?;
            writeln!(f, "    edge_band: {:.2}", contour.edge_band)?;
            writeln!(f, "    adaptive_pixels: {}", contour.adaptive_pixels)?;
        }

        Ok(())
    }
}

#[cfg(feature = "debug")]
#[inline]
fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Errors returned by the library.
#[derive(Debug, Clone, PartialEq)]
pub enum MaskAaError {
    InvalidDimensions { width: u32, height: u32 },
    DimensionMismatch { expected: usize, actual: usize },
    InvalidRadius(f32),
    InvalidSupersample(u32),
    InvalidSimplify(f32),
    InvalidEdgeBand(f32),
}

impl fmt::Display for MaskAaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid mask dimensions: {width}x{height}")
            }
            Self::DimensionMismatch { expected, actual } => {
                write!(f, "input buffer length mismatch: expected {expected}, got {actual}")
            }
            Self::InvalidRadius(radius) => {
                write!(f, "invalid anti-alias radius: {radius}; expected a finite positive value")
            }
            Self::InvalidSupersample(ss) => {
                write!(f, "invalid contour supersample: {ss}; expected an integer in 1..=64")
            }
            Self::InvalidSimplify(tol) => {
                write!(f, "invalid contour simplify tolerance: {tol}; expected a finite value >= 0")
            }
            Self::InvalidEdgeBand(edge_band) => {
                write!(f, "invalid contour edge band: {edge_band}; expected a finite value >= 0")
            }
        }
    }
}

impl std::error::Error for MaskAaError {}

/// Threshold and anti-alias an 8-bit grayscale mask, using the common output API.
///
/// `luma` must contain exactly `width * height` bytes in row-major order.
/// The returned [`AaOutput`] always contains anti-aliased alpha values where
/// `0` is transparent/background and `255` is opaque/foreground.
///
/// When the crate is built with `--features debug`, callers can enable runtime
/// diagnostics with [`AaOptions::with_debug(true)`]. Without that runtime flag,
/// the function uses the same fast path as a non-debug build.
pub fn antialias_mask(
    width: u32,
    height: u32,
    luma: &[u8],
    options: AaOptions,
) -> Result<AaOutput, MaskAaError> {
    let (w, h, n) = validate(width, height, luma.len(), options)?;

    #[cfg(feature = "debug")]
    if options.collect_debug {
        let mut debug = AaDebugInfo::new(options.mode, w, h);

        let started = Instant::now();
        let inside: Vec<bool> = luma
            .iter()
            .map(|&px| {
                let white_foreground = px >= options.threshold;
                if options.invert { !white_foreground } else { white_foreground }
            })
            .collect();
        debug.record("threshold", started.elapsed());

        debug_assert_eq!(inside.len(), n);
        let (alpha, inner_debug) = antialias_binary_impl_debug(w, h, &inside, options);
        debug.extend_from(inner_debug);
        return Ok(AaOutput::with_debug(alpha, debug));
    }

    let inside: Vec<bool> = luma
        .iter()
        .map(|&px| {
            let white_foreground = px >= options.threshold;
            if options.invert { !white_foreground } else { white_foreground }
        })
        .collect();

    debug_assert_eq!(inside.len(), n);
    Ok(AaOutput::new(antialias_binary_impl(w, h, &inside, options)))
}

/// Convenience helper for callers that only need the alpha mask.
pub fn antialias_mask_alpha(
    width: u32,
    height: u32,
    luma: &[u8],
    options: AaOptions,
) -> Result<Vec<u8>, MaskAaError> {
    antialias_mask(width, height, luma, options).map(AaOutput::into_alpha)
}

/// Anti-alias an already-thresholded binary mask, using the common output API.
///
/// `inside[i] == true` means foreground/opaque.
pub fn antialias_binary(
    width: u32,
    height: u32,
    inside: &[bool],
    options: AaOptions,
) -> Result<AaOutput, MaskAaError> {
    let (w, h, _) = validate(width, height, inside.len(), options)?;

    #[cfg(feature = "debug")]
    if options.collect_debug {
        let (alpha, debug) = antialias_binary_impl_debug(w, h, inside, options);
        return Ok(AaOutput::with_debug(alpha, debug));
    }

    Ok(AaOutput::new(antialias_binary_impl(w, h, inside, options)))
}

/// Convenience helper for callers that only need the alpha mask.
pub fn antialias_binary_alpha(
    width: u32,
    height: u32,
    inside: &[bool],
    options: AaOptions,
) -> Result<Vec<u8>, MaskAaError> {
    antialias_binary(width, height, inside, options).map(AaOutput::into_alpha)
}

fn validate(
    width: u32,
    height: u32,
    actual_len: usize,
    options: AaOptions,
) -> Result<(usize, usize, usize), MaskAaError> {
    if width == 0 || height == 0 {
        return Err(MaskAaError::InvalidDimensions { width, height });
    }
    if !options.radius.is_finite() || options.radius <= 0.0 {
        return Err(MaskAaError::InvalidRadius(options.radius));
    }
    if options.contour_supersample == 0 || options.contour_supersample > 64 {
        return Err(MaskAaError::InvalidSupersample(options.contour_supersample));
    }
    if !options.contour_simplify.is_finite() || options.contour_simplify < 0.0 {
        return Err(MaskAaError::InvalidSimplify(options.contour_simplify));
    }
    if !options.contour_edge_band.is_finite() || options.contour_edge_band < 0.0 {
        return Err(MaskAaError::InvalidEdgeBand(options.contour_edge_band));
    }

    let w = width as usize;
    let h = height as usize;
    let expected = w.checked_mul(h).ok_or(MaskAaError::InvalidDimensions { width, height })?;
    if actual_len != expected {
        return Err(MaskAaError::DimensionMismatch { expected, actual: actual_len });
    }
    Ok((w, h, expected))
}

fn antialias_binary_impl(w: usize, h: usize, inside: &[bool], options: AaOptions) -> Vec<u8> {
    match options.mode {
        AaMode::Fast => fast_box_coverage(w, h, inside, options.radius),
        AaMode::Balanced => chamfer_sdf_coverage(w, h, inside, options.radius, options.curve),
        AaMode::Quality => exact_edt_sdf_coverage(w, h, inside, options.radius, options.curve),
        AaMode::Contour => contour_coverage(
            w,
            h,
            inside,
            options.contour_supersample,
            options.contour_simplify,
            options.contour_smooth_iters,
            options.contour_preserve_image_edges,
            options.contour_adaptive_supersample,
            options.contour_edge_band,
        ),
    }
}


#[cfg(feature = "debug")]
fn antialias_binary_impl_debug(w: usize, h: usize, inside: &[bool], options: AaOptions) -> (Vec<u8>, AaDebugInfo) {
    let mut debug = AaDebugInfo::new(options.mode, w, h);
    let out = match options.mode {
        AaMode::Fast => {
            let started = Instant::now();
            let out = fast_box_coverage(w, h, inside, options.radius);
            debug.record("fast_box_coverage", started.elapsed());
            out
        }
        AaMode::Balanced => chamfer_sdf_coverage_debug(w, h, inside, options.radius, options.curve, &mut debug),
        AaMode::Quality => exact_edt_sdf_coverage_debug(w, h, inside, options.radius, options.curve, &mut debug),
        AaMode::Contour => contour_coverage_debug(
            w,
            h,
            inside,
            options.contour_supersample,
            options.contour_simplify,
            options.contour_smooth_iters,
            options.contour_preserve_image_edges,
            options.contour_adaptive_supersample,
            options.contour_edge_band,
            &mut debug,
        ),
    };
    (out, debug)
}

fn fast_box_coverage(w: usize, h: usize, inside: &[bool], radius: f32) -> Vec<u8> {
    let r = radius.ceil().max(1.0) as usize;
    let stride = w + 1;
    let mut integral = vec![0u64; (w + 1) * (h + 1)];

    for y in 0..h {
        let mut row_sum = 0u64;
        for x in 0..w {
            row_sum += inside[y * w + x] as u64;
            integral[(y + 1) * stride + (x + 1)] = integral[y * stride + (x + 1)] + row_sum;
        }
    }

    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r + 1).min(h);
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r + 1).min(w);
            let sum = rect_sum(&integral, stride, x0, y0, x1, y1);
            let count = ((x1 - x0) * (y1 - y0)) as u64;
            out[y * w + x] = ((sum * 255 + count / 2) / count) as u8;
        }
    }

    out
}

#[inline]
fn rect_sum(integral: &[u64], stride: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> u64 {
    integral[y1 * stride + x1]
        + integral[y0 * stride + x0]
        - integral[y0 * stride + x1]
        - integral[y1 * stride + x0]
}

fn chamfer_sdf_coverage(w: usize, h: usize, inside: &[bool], radius: f32, curve: EdgeCurve) -> Vec<u8> {
    let dist_to_inside = chamfer_distance(w, h, inside);
    let outside: Vec<bool> = inside.iter().map(|&v| !v).collect();
    let dist_to_outside = chamfer_distance(w, h, &outside);

    let mut out = vec![0u8; w * h];
    for i in 0..out.len() {
        // Negative signed distance means foreground.
        let signed = dist_to_inside[i] - dist_to_outside[i];
        out[i] = signed_distance_to_alpha(signed, radius, curve);
    }
    out
}


#[cfg(feature = "debug")]
fn chamfer_sdf_coverage_debug(
    w: usize,
    h: usize,
    inside: &[bool],
    radius: f32,
    curve: EdgeCurve,
    debug: &mut AaDebugInfo,
) -> Vec<u8> {
    let started = Instant::now();
    let dist_to_inside = chamfer_distance(w, h, inside);
    debug.record("chamfer_distance_to_inside", started.elapsed());

    let started = Instant::now();
    let outside: Vec<bool> = inside.iter().map(|&v| !v).collect();
    debug.record("invert_binary_mask", started.elapsed());

    let started = Instant::now();
    let dist_to_outside = chamfer_distance(w, h, &outside);
    debug.record("chamfer_distance_to_outside", started.elapsed());

    let started = Instant::now();
    let mut out = vec![0u8; w * h];
    for i in 0..out.len() {
        let signed = dist_to_inside[i] - dist_to_outside[i];
        out[i] = signed_distance_to_alpha(signed, radius, curve);
    }
    debug.record("map_sdf_to_alpha", started.elapsed());
    out
}

fn chamfer_distance(w: usize, h: usize, features: &[bool]) -> Vec<f32> {
    if !features.iter().any(|&v| v) {
        return vec![INF; w * h];
    }

    let mut dist: Vec<f32> = features.iter().map(|&v| if v { 0.0 } else { INF }).collect();

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let mut best = dist[idx];
            if x > 0 {
                best = best.min(dist[idx - 1] + 1.0);
            }
            if y > 0 {
                best = best.min(dist[idx - w] + 1.0);
                if x > 0 {
                    best = best.min(dist[idx - w - 1] + SQRT_2);
                }
                if x + 1 < w {
                    best = best.min(dist[idx - w + 1] + SQRT_2);
                }
            }
            dist[idx] = best;
        }
    }

    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let idx = y * w + x;
            let mut best = dist[idx];
            if x + 1 < w {
                best = best.min(dist[idx + 1] + 1.0);
            }
            if y + 1 < h {
                best = best.min(dist[idx + w] + 1.0);
                if x + 1 < w {
                    best = best.min(dist[idx + w + 1] + SQRT_2);
                }
                if x > 0 {
                    best = best.min(dist[idx + w - 1] + SQRT_2);
                }
            }
            dist[idx] = best;
        }
    }

    dist
}

fn exact_edt_sdf_coverage(w: usize, h: usize, inside: &[bool], radius: f32, curve: EdgeCurve) -> Vec<u8> {
    let dist_to_inside_sq = exact_squared_edt(w, h, inside);
    let outside: Vec<bool> = inside.iter().map(|&v| !v).collect();
    let dist_to_outside_sq = exact_squared_edt(w, h, &outside);

    let mut out = vec![0u8; w * h];
    for i in 0..out.len() {
        // Negative signed distance means foreground.
        let signed = dist_to_inside_sq[i].sqrt() - dist_to_outside_sq[i].sqrt();
        out[i] = signed_distance_to_alpha(signed, radius, curve);
    }
    out
}


#[cfg(feature = "debug")]
fn exact_edt_sdf_coverage_debug(
    w: usize,
    h: usize,
    inside: &[bool],
    radius: f32,
    curve: EdgeCurve,
    debug: &mut AaDebugInfo,
) -> Vec<u8> {
    let started = Instant::now();
    let dist_to_inside_sq = exact_squared_edt(w, h, inside);
    debug.record("exact_edt_to_inside", started.elapsed());

    let started = Instant::now();
    let outside: Vec<bool> = inside.iter().map(|&v| !v).collect();
    debug.record("invert_binary_mask", started.elapsed());

    let started = Instant::now();
    let dist_to_outside_sq = exact_squared_edt(w, h, &outside);
    debug.record("exact_edt_to_outside", started.elapsed());

    let started = Instant::now();
    let mut out = vec![0u8; w * h];
    for i in 0..out.len() {
        let signed = dist_to_inside_sq[i].sqrt() - dist_to_outside_sq[i].sqrt();
        out[i] = signed_distance_to_alpha(signed, radius, curve);
    }
    debug.record("map_sdf_to_alpha", started.elapsed());
    out
}

fn exact_squared_edt(w: usize, h: usize, features: &[bool]) -> Vec<f32> {
    if !features.iter().any(|&v| v) {
        return vec![INF; w * h];
    }

    let mut tmp = vec![0.0f32; w * h];
    let mut out = vec![0.0f32; w * h];
    let max_len = w.max(h);
    let mut f = vec![0.0f32; max_len];
    let mut d = vec![0.0f32; max_len];

    // Horizontal pass.
    for y in 0..h {
        for x in 0..w {
            f[x] = if features[y * w + x] { 0.0 } else { INF };
        }
        edt_1d(&f[..w], &mut d[..w]);
        for x in 0..w {
            tmp[y * w + x] = d[x];
        }
    }

    // Vertical pass.
    for x in 0..w {
        for y in 0..h {
            f[y] = tmp[y * w + x];
        }
        edt_1d(&f[..h], &mut d[..h]);
        for y in 0..h {
            out[y * w + x] = d[y];
        }
    }

    out
}

/// 1-D squared Euclidean distance transform.
///
/// Input `f[i]` is `0` at feature pixels and `INF` elsewhere, or already a
/// squared-distance lower envelope from a previous pass.
fn edt_1d(f: &[f32], d: &mut [f32]) {
    let n = f.len();
    debug_assert!(n > 0);
    debug_assert!(d.len() >= n);

    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];

    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;

    for q in 1..n {
        let qf = q as f32;
        let mut s;
        loop {
            let p = v[k];
            let pf = p as f32;
            s = ((f[q] + qf * qf) - (f[p] + pf * pf)) / (2.0 * (qf - pf));
            if s > z[k] || k == 0 {
                break;
            }
            k -= 1;
        }

        if s <= z[k] {
            // This can only happen at k == 0 with very large finite INF values.
            // Replacing the first parabola keeps the lower envelope valid.
            k = 0;
            v[0] = q;
            z[0] = f32::NEG_INFINITY;
            z[1] = f32::INFINITY;
        } else {
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f32::INFINITY;
        }
    }

    k = 0;
    for q in 0..n {
        let qf = q as f32;
        while z[k + 1] < qf {
            k += 1;
        }
        let p = v[k];
        let pf = p as f32;
        d[q] = (qf - pf) * (qf - pf) + f[p];
    }
}

fn contour_coverage(
    w: usize,
    h: usize,
    inside: &[bool],
    supersample: u32,
    simplify_tolerance: f32,
    smooth_iters: u32,
    preserve_image_edges: bool,
    adaptive_supersample: bool,
    edge_band: f32,
) -> Vec<u8> {
    if !inside.iter().any(|&v| v) {
        return vec![0u8; w * h];
    }

    let image_w = w as f32;
    let image_h = h as f32;
    let mut loops = extract_contours(w, h, inside);
    for loop_points in &mut loops {
        if simplify_tolerance > 0.0 {
            *loop_points = if preserve_image_edges {
                simplify_closed_preserve_image_edges(loop_points, simplify_tolerance, image_w, image_h)
            } else {
                simplify_closed(loop_points, simplify_tolerance)
            };
        }
        if smooth_iters > 0 && loop_points.len() >= 3 {
            for _ in 0..smooth_iters {
                *loop_points = if preserve_image_edges {
                    chaikin_closed_preserve_image_edges(loop_points, image_w, image_h)
                } else {
                    chaikin_closed(loop_points)
                };
            }
        }
    }
    loops.retain(|p| p.len() >= 3);

    if loops.is_empty() {
        return vec![0u8; w * h];
    }

    let polygons: Vec<Polygon> = loops.into_iter().map(Polygon::new).collect();
    if adaptive_supersample {
        let (adaptive_runs, _) = build_adaptive_runs(w, h, inside, edge_band);
        rasterize_polygons_adaptive(w, h, &polygons, supersample, inside, &adaptive_runs)
    } else {
        rasterize_polygons(w, h, &polygons, supersample)
    }
}


#[cfg(feature = "debug")]
fn contour_coverage_debug(
    w: usize,
    h: usize,
    inside: &[bool],
    supersample: u32,
    simplify_tolerance: f32,
    smooth_iters: u32,
    preserve_image_edges: bool,
    adaptive_supersample: bool,
    edge_band: f32,
    debug: &mut AaDebugInfo,
) -> Vec<u8> {
    let started = Instant::now();
    let has_foreground = inside.iter().any(|&v| v);
    debug.record("scan_foreground", started.elapsed());
    if !has_foreground {
        debug.contour = Some(ContourDebugStats {
            supersample,
            preserve_image_edges,
            adaptive_supersample,
            edge_band,
            ..ContourDebugStats::default()
        });
        return vec![0u8; w * h];
    }

    let image_w = w as f32;
    let image_h = h as f32;

    let started = Instant::now();
    let mut loops = extract_contours(w, h, inside);
    let contours = loops.len();
    let points_extracted = count_points(&loops);
    debug.record("contour_extract", started.elapsed());

    let started = Instant::now();
    if simplify_tolerance > 0.0 {
        for loop_points in &mut loops {
            *loop_points = if preserve_image_edges {
                simplify_closed_preserve_image_edges(loop_points, simplify_tolerance, image_w, image_h)
            } else {
                simplify_closed(loop_points, simplify_tolerance)
            };
        }
    }
    let points_after_simplify = count_points(&loops);
    debug.record("contour_simplify", started.elapsed());

    let started = Instant::now();
    if smooth_iters > 0 {
        for loop_points in &mut loops {
            if loop_points.len() >= 3 {
                for _ in 0..smooth_iters {
                    *loop_points = if preserve_image_edges {
                        chaikin_closed_preserve_image_edges(loop_points, image_w, image_h)
                    } else {
                        chaikin_closed(loop_points)
                    };
                }
            }
        }
    }
    let points_after_smoothing = count_points(&loops);
    debug.record("contour_smooth", started.elapsed());

    let started = Instant::now();
    loops.retain(|p| p.len() >= 3);
    let polygons: Vec<Polygon> = loops.into_iter().map(Polygon::new).collect();
    debug.record("contour_build_polygons", started.elapsed());

    let (adaptive_runs, adaptive_pixels) = if adaptive_supersample {
        let started = Instant::now();
        let result = build_adaptive_runs(w, h, inside, edge_band);
        debug.record("contour_build_adaptive_band", started.elapsed());
        result
    } else {
        (Vec::new(), 0)
    };

    debug.contour = Some(ContourDebugStats {
        contours,
        points_extracted,
        points_after_simplify,
        points_after_smoothing,
        supersample,
        preserve_image_edges,
        adaptive_supersample,
        edge_band,
        adaptive_pixels,
    });

    if polygons.is_empty() {
        return vec![0u8; w * h];
    }

    let started = Instant::now();
    let out = if adaptive_supersample {
        rasterize_polygons_adaptive(w, h, &polygons, supersample, inside, &adaptive_runs)
    } else {
        rasterize_polygons(w, h, &polygons, supersample)
    };
    debug.record("contour_rasterize_scanline", started.elapsed());
    out
}

#[cfg(feature = "debug")]
fn count_points(loops: &[Vec<Point>]) -> usize {
    loops.iter().map(Vec::len).sum()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct IPoint {
    x: i32,
    y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Point {
    x: f32,
    y: f32,
}

impl Point {
    #[inline]
    fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }
}

#[derive(Debug, Clone)]
struct Polygon {
    points: Vec<Point>,
    min_y: f32,
    max_y: f32,
}

impl Polygon {
    fn new(points: Vec<Point>) -> Self {
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for p in &points {
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
        Self { points, min_y, max_y }
    }

    #[inline]
    fn add_scanline_intersections(&self, y: f32, intersections: &mut Vec<f32>) {
        if y < self.min_y || y >= self.max_y || self.points.len() < 3 {
            return;
        }

        let mut prev = self.points[self.points.len() - 1];
        for &curr in &self.points {
            // Half-open edge rule avoids double-counting vertices:
            // include the lower endpoint, exclude the upper endpoint.
            let crosses = (prev.y <= y && curr.y > y) || (curr.y <= y && prev.y > y);
            if crosses {
                let t = (y - prev.y) / (curr.y - prev.y);
                intersections.push(prev.x + t * (curr.x - prev.x));
            }
            prev = curr;
        }
    }
}

fn extract_contours(w: usize, h: usize, inside: &[bool]) -> Vec<Vec<Point>> {
    let mut edges: Vec<(IPoint, IPoint)> = Vec::new();

    for y in 0..h {
        for x in 0..w {
            if !inside[y * w + x] {
                continue;
            }

            let xi = x as i32;
            let yi = y as i32;

            // Top
            if y == 0 || !inside[(y - 1) * w + x] {
                edges.push((IPoint { x: xi, y: yi }, IPoint { x: xi + 1, y: yi }));
            }
            // Right
            if x + 1 == w || !inside[y * w + (x + 1)] {
                edges.push((IPoint { x: xi + 1, y: yi }, IPoint { x: xi + 1, y: yi + 1 }));
            }
            // Bottom
            if y + 1 == h || !inside[(y + 1) * w + x] {
                edges.push((IPoint { x: xi + 1, y: yi + 1 }, IPoint { x: xi, y: yi + 1 }));
            }
            // Left
            if x == 0 || !inside[y * w + (x - 1)] {
                edges.push((IPoint { x: xi, y: yi + 1 }, IPoint { x: xi, y: yi }));
            }
        }
    }

    if edges.is_empty() {
        return Vec::new();
    }

    let mut start_map: HashMap<IPoint, Vec<usize>> = HashMap::new();
    for (idx, &(a, _)) in edges.iter().enumerate() {
        start_map.entry(a).or_default().push(idx);
    }

    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();

    for start_edge in 0..edges.len() {
        if used[start_edge] {
            continue;
        }

        let start = edges[start_edge].0;
        let mut current_edge = start_edge;
        let mut loop_points = vec![Point {
            x: start.x as f32,
            y: start.y as f32,
        }];

        loop {
            used[current_edge] = true;
            let end = edges[current_edge].1;
            if end == start {
                break;
            }

            loop_points.push(Point {
                x: end.x as f32,
                y: end.y as f32,
            });

            let Some(candidates) = start_map.get(&end) else {
                break;
            };
            let mut next_edge = None;
            for &edge_idx in candidates {
                if !used[edge_idx] {
                    next_edge = Some(edge_idx);
                    break;
                }
            }

            let Some(next_edge) = next_edge else {
                break;
            };
            current_edge = next_edge;
        }

        if loop_points.len() >= 3 {
            loops.push(loop_points);
        }
    }

    loops
}

#[inline]
fn is_on_image_edge(p: Point, width: f32, height: f32) -> bool {
    p.x.abs() <= EDGE_EPS
        || (p.x - width).abs() <= EDGE_EPS
        || p.y.abs() <= EDGE_EPS
        || (p.y - height).abs() <= EDGE_EPS
}

#[inline]
fn same_point(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= EDGE_EPS && (a.y - b.y).abs() <= EDGE_EPS
}

#[inline]
fn push_unique(points: &mut Vec<Point>, point: Point) {
    if points.last().map_or(true, |&last| !same_point(last, point)) {
        points.push(point);
    }
}

fn simplify_closed_preserve_image_edges(
    points: &[Point],
    epsilon: f32,
    width: f32,
    height: f32,
) -> Vec<Point> {
    if points.len() <= 3 || epsilon <= 0.0 {
        return points.to_vec();
    }

    let locked: Vec<usize> = points
        .iter()
        .enumerate()
        .filter_map(|(idx, &p)| is_on_image_edge(p, width, height).then_some(idx))
        .collect();

    if locked.is_empty() {
        return simplify_closed(points, epsilon);
    }

    // If the whole contour is on the image boundary, touching it at all would
    // create exactly the unwanted rounded canvas corners. Leave it as-is.
    if locked.len() == points.len() {
        return points.to_vec();
    }

    // Simplify only between locked image-edge vertices. This prevents RDP from
    // replacing a boundary-following path with a diagonal chord across the
    // canvas corner/edge.
    let mut out = Vec::with_capacity(points.len());
    for window_idx in 0..locked.len() {
        let start = locked[window_idx];
        let end = locked[(window_idx + 1) % locked.len()];

        let mut segment = Vec::new();
        let mut idx = start;
        loop {
            segment.push(points[idx]);
            if idx == end {
                break;
            }
            idx = (idx + 1) % points.len();
        }

        let simplified = if segment.len() > 2 {
            simplify_open(&segment, epsilon)
        } else {
            segment
        };

        for p in simplified {
            push_unique(&mut out, p);
        }
    }

    if out.len() > 1 && same_point(out[0], *out.last().expect("non-empty")) {
        out.pop();
    }

    if out.len() < 3 {
        points.to_vec()
    } else {
        out
    }
}

fn simplify_closed(points: &[Point], epsilon: f32) -> Vec<Point> {
    if points.len() <= 3 || epsilon <= 0.0 {
        return points.to_vec();
    }

    let mut open = points.to_vec();
    open.push(points[0]);
    let mut simplified = simplify_open(&open, epsilon);
    if simplified.len() > 1 {
        simplified.pop();
    }

    if simplified.len() < 3 {
        points.to_vec()
    } else {
        simplified
    }
}

fn simplify_open(points: &[Point], epsilon: f32) -> Vec<Point> {
    if points.len() <= 2 {
        return points.to_vec();
    }

    let first = points[0];
    let last = points[points.len() - 1];

    let mut max_dist = 0.0f32;
    let mut index = 0usize;
    for (i, &p) in points.iter().enumerate().take(points.len() - 1).skip(1) {
        let d = perpendicular_distance(p, first, last);
        if d > max_dist {
            max_dist = d;
            index = i;
        }
    }

    if max_dist > epsilon {
        let mut left = simplify_open(&points[..=index], epsilon);
        let right = simplify_open(&points[index..], epsilon);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![first, last]
    }
}

fn perpendicular_distance(p: Point, a: Point, b: Point) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    if dx == 0.0 && dy == 0.0 {
        let px = p.x - a.x;
        let py = p.y - a.y;
        return (px * px + py * py).sqrt();
    }

    let t = ((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy);
    let proj_x = a.x + t * dx;
    let proj_y = a.y + t * dy;
    let ex = p.x - proj_x;
    let ey = p.y - proj_y;
    (ex * ex + ey * ey).sqrt()
}

fn chaikin_closed(points: &[Point]) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }

    let mut out = Vec::with_capacity(points.len() * 2);
    for i in 0..points.len() {
        let p0 = points[i];
        let p1 = points[(i + 1) % points.len()];
        out.push(p0.lerp(p1, 0.25));
        out.push(p0.lerp(p1, 0.75));
    }
    out
}

fn chaikin_closed_preserve_image_edges(points: &[Point], width: f32, height: f32) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }

    let mut out = Vec::with_capacity(points.len() * 2);
    for i in 0..points.len() {
        let p0 = points[i];
        let p1 = points[(i + 1) % points.len()];

        if is_on_image_edge(p0, width, height) || is_on_image_edge(p1, width, height) {
            // Do not smooth segments touching the image boundary. This keeps
            // canvas-edge silhouettes flush with the canvas and prevents rounded
            // clipped corners.
            push_unique(&mut out, p0);
            push_unique(&mut out, p1);
        } else {
            push_unique(&mut out, p0.lerp(p1, 0.25));
            push_unique(&mut out, p0.lerp(p1, 0.75));
        }
    }

    if out.len() > 1 && same_point(out[0], *out.last().expect("non-empty")) {
        out.pop();
    }

    if out.len() < 3 {
        points.to_vec()
    } else {
        out
    }
}


fn build_adaptive_runs(
    w: usize,
    h: usize,
    inside: &[bool],
    edge_band: f32,
) -> (Vec<Vec<(usize, usize)>>, usize) {
    let radius = edge_band.ceil().max(0.0) as usize;
    let stride = w + 1;
    let mut integral = vec![0u32; (w + 1) * (h + 1)];

    for y in 0..h {
        let mut row_sum = 0u32;
        for x in 0..w {
            let idx = y * w + x;
            let v = inside[idx];
            let mut boundary = false;
            if x == 0 {
                boundary |= v;
            } else {
                boundary |= inside[idx - 1] != v;
            }
            if x + 1 == w {
                boundary |= v;
            } else {
                boundary |= inside[idx + 1] != v;
            }
            if y == 0 {
                boundary |= v;
            } else {
                boundary |= inside[idx - w] != v;
            }
            if y + 1 == h {
                boundary |= v;
            } else {
                boundary |= inside[idx + w] != v;
            }

            row_sum += boundary as u32;
            integral[(y + 1) * stride + (x + 1)] = integral[y * stride + (x + 1)] + row_sum;
        }
    }

    let mut runs_per_row = Vec::with_capacity(h);
    let mut adaptive_pixels = 0usize;
    for y in 0..h {
        let mut row_runs = Vec::new();
        let mut x = 0usize;
        while x < w {
            let is_adaptive = has_boundary_in_radius(&integral, stride, w, h, x, y, radius);
            if !is_adaptive {
                x += 1;
                continue;
            }
            let start = x;
            x += 1;
            while x < w && has_boundary_in_radius(&integral, stride, w, h, x, y, radius) {
                x += 1;
            }
            row_runs.push((start, x));
            adaptive_pixels += x - start;
        }
        runs_per_row.push(row_runs);
    }

    (runs_per_row, adaptive_pixels)
}

#[inline]
fn has_boundary_in_radius(
    integral: &[u32],
    stride: usize,
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    radius: usize,
) -> bool {
    let x0 = x.saturating_sub(radius);
    let y0 = y.saturating_sub(radius);
    let x1 = (x + radius + 1).min(w);
    let y1 = (y + radius + 1).min(h);
    let sum = integral[y1 * stride + x1]
        + integral[y0 * stride + x0]
        - integral[y0 * stride + x1]
        - integral[y1 * stride + x0];
    sum > 0
}

fn rasterize_polygons_adaptive(
    w: usize,
    h: usize,
    polygons: &[Polygon],
    supersample: u32,
    inside: &[bool],
    adaptive_runs: &[Vec<(usize, usize)>],
) -> Vec<u8> {
    let ss = supersample as usize;
    let total_samples = (ss * ss) as u32;
    let inv_ss = 1.0 / supersample as f32;
    let sub_w = w * ss;

    let mut out = vec![0u8; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(dst_y, row_out)| {
        let base_row = &inside[dst_y * w..(dst_y + 1) * w];
        for (x, out_px) in row_out.iter_mut().enumerate() {
            *out_px = if base_row[x] { 255 } else { 0 };
        }

        let row_runs = &adaptive_runs[dst_y];
        if row_runs.is_empty() {
            return;
        }

        let mut intersections = Vec::new();
        let mut row_diff = vec![0i32; w + 1];
        let mut row_partial = vec![0u32; w];

        for sy in 0..ss {
            let sub_y = dst_y * ss + sy;
            let py = (sub_y as f32 + 0.5) * inv_ss;

            intersections.clear();
            for poly in polygons {
                poly.add_scanline_intersections(py, &mut intersections);
            }
            if intersections.len() < 2 {
                continue;
            }
            intersections.sort_by(|a, b| a.total_cmp(b));

            for pair in intersections.chunks_exact(2) {
                let x0 = pair[0];
                let x1 = pair[1];
                if x1 <= 0.0 || x0 >= w as f32 || x1 <= x0 {
                    continue;
                }
                let start = ((x0 * supersample as f32) - 0.5).ceil().max(0.0) as usize;
                let end = ((x1 * supersample as f32) - 0.5).ceil().min(sub_w as f32) as usize;
                if end <= start {
                    continue;
                }
                accumulate_adaptive_span(start, end, ss, row_runs, &mut row_diff, &mut row_partial);
            }
        }

        let mut full_cover = 0i32;
        let mut run_idx = 0usize;
        let mut current_run = row_runs.get(run_idx).copied();
        for x in 0..w {
            full_cover += row_diff[x];
            while let Some((_, end)) = current_run {
                if x < end {
                    break;
                }
                run_idx += 1;
                current_run = row_runs.get(run_idx).copied();
            }
            if let Some((start, end)) = current_run {
                if x >= start && x < end {
                    let covered = row_partial[x] + full_cover.max(0) as u32;
                    row_out[x] = ((covered * 255 + total_samples / 2) / total_samples) as u8;
                }
            }
        }
    });
    out
}

#[inline]
fn accumulate_adaptive_span(
    start: usize,
    end: usize,
    ss: usize,
    row_runs: &[(usize, usize)],
    row_diff: &mut [i32],
    row_partial: &mut [u32],
) {
    let first_px = start / ss;
    let last_px = (end - 1) / ss;
    for &(run_start, run_end) in row_runs {
        if run_end <= first_px {
            continue;
        }
        if run_start > last_px {
            break;
        }
        let clipped_start = start.max(run_start * ss);
        let clipped_end = end.min(run_end * ss);
        if clipped_end > clipped_start {
            accumulate_subpixel_span(clipped_start, clipped_end, ss, row_diff, row_partial);
        }
    }
}

fn rasterize_polygons(w: usize, h: usize, polygons: &[Polygon], supersample: u32) -> Vec<u8> {
    // Parallel scanline supersampling with span accumulation.
    //
    // Work is split by destination row using Rayon. Each worker owns its local
    // scanline scratch buffers (`intersections`, `row_diff`, `row_partial`), so
    // there is no locking or shared mutable state during rasterization.
    let ss = supersample as usize;
    let total_samples = (ss * ss) as u32;
    let inv_ss = 1.0 / supersample as f32;
    let sub_w = w * ss;

    let mut out = vec![0u8; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(dst_y, row_out)| {
        let mut intersections = Vec::new();
        let mut row_diff = vec![0i32; w + 1];
        let mut row_partial = vec![0u32; w];

        for sy in 0..ss {
            let sub_y = dst_y * ss + sy;
            let py = (sub_y as f32 + 0.5) * inv_ss;

            intersections.clear();
            for poly in polygons {
                poly.add_scanline_intersections(py, &mut intersections);
            }

            if intersections.len() < 2 {
                continue;
            }

            intersections.sort_by(|a, b| a.total_cmp(b));

            for pair in intersections.chunks_exact(2) {
                let x0 = pair[0];
                let x1 = pair[1];
                if x1 <= 0.0 || x0 >= w as f32 || x1 <= x0 {
                    continue;
                }

                // Subsample X positions are at (sub_x + 0.5) / ss.
                // Find integer sub_x values satisfying:
                //   x0 <= (sub_x + 0.5) / ss < x1
                let start = ((x0 * supersample as f32) - 0.5).ceil().max(0.0) as usize;
                let end = ((x1 * supersample as f32) - 0.5).ceil().min(sub_w as f32) as usize;
                if end <= start {
                    continue;
                }

                accumulate_subpixel_span(start, end, ss, &mut row_diff, &mut row_partial);
            }
        }

        let mut full_cover = 0i32;
        for x in 0..w {
            full_cover += row_diff[x];
            let covered = row_partial[x] + full_cover.max(0) as u32;
            row_out[x] = ((covered * 255 + total_samples / 2) / total_samples) as u8;
        }
    });

    out
}

#[inline]
fn accumulate_subpixel_span(
    start: usize,
    end: usize,
    ss: usize,
    row_diff: &mut [i32],
    row_partial: &mut [u32],
) {
    debug_assert!(end > start);

    let first_px = start / ss;
    let last_px = (end - 1) / ss;

    if first_px == last_px {
        row_partial[first_px] += (end - start) as u32;
        return;
    }

    let first_px_end = (first_px + 1) * ss;
    row_partial[first_px] += (first_px_end - start) as u32;

    let last_px_start = last_px * ss;
    row_partial[last_px] += (end - last_px_start) as u32;

    let full_start = first_px + 1;
    let full_end = last_px;
    if full_start < full_end {
        row_diff[full_start] += ss as i32;
        row_diff[full_end] -= ss as i32;
    }
}

#[inline]
fn signed_distance_to_alpha(signed: f32, radius: f32, curve: EdgeCurve) -> u8 {
    let mut a = 0.5 - signed / (2.0 * radius);
    a = a.clamp(0.0, 1.0);

    if curve == EdgeCurve::Smoothstep {
        a = a * a * (3.0 - 2.0 * a);
    }

    (a * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_background_stays_zero() {
        let mask = vec![0u8; 16];
        let out = antialias_mask(4, 4, &mask, AaOptions::default()).unwrap();
        assert_eq!(out.alpha(), &[0u8; 16][..]);
    }

    #[test]
    fn solid_foreground_stays_opaque() {
        let mask = vec![255u8; 16];
        let out = antialias_mask(4, 4, &mask, AaOptions::new(AaMode::Contour)).unwrap();
        assert_eq!(out.alpha(), &[255u8; 16][..]);
    }

    #[test]
    fn quality_mode_builds_transition_on_edge() {
        let mut mask = vec![0u8; 8 * 4];
        for y in 0..4 {
            for x in 0..4 {
                mask[y * 8 + x] = 255;
            }
        }

        let opts = AaOptions::new(AaMode::Quality).with_radius(2.0);
        let out = antialias_mask(8, 4, &mask, opts).unwrap();

        let inside_edge = out.alpha()[3];
        let outside_edge = out.alpha()[4];
        assert!(inside_edge > outside_edge);
        assert!(inside_edge < 255);
        assert!(outside_edge > 0);
    }

    #[test]
    fn contour_mode_produces_intermediate_alpha() {
        let mut mask = vec![0u8; 6 * 6];
        for y in 0..6 {
            for x in 0..=y.min(5) {
                mask[y * 6 + x] = 255;
            }
        }

        let opts = AaOptions::new(AaMode::Contour)
            .with_contour_supersample(4)
            .with_contour_simplify(0.5)
            .with_contour_smooth_iters(2);
        let out = antialias_mask(6, 6, &mask, opts).unwrap();

        assert!(out.alpha().iter().any(|&v| v > 0 && v < 255));
    }

    #[test]
    fn contour_preserves_canvas_edge_corners_by_default() {
        let mut mask = vec![0u8; 6 * 6];
        for y in 0..4 {
            for x in 0..4 {
                mask[y * 6 + x] = 255;
            }
        }

        let opts = AaOptions::new(AaMode::Contour)
            .with_contour_supersample(8)
            .with_contour_simplify(0.75)
            .with_contour_smooth_iters(3);
        let out = antialias_mask(6, 6, &mask, opts).unwrap();

        assert_eq!(out.alpha()[0], 255);
        assert_eq!(out.alpha()[1], 255);
        assert_eq!(out.alpha()[6], 255);
    }

    #[test]
    fn invalid_size_is_reported() {
        let err = antialias_mask(3, 3, &[0u8; 8], AaOptions::default()).unwrap_err();
        assert_eq!(err, MaskAaError::DimensionMismatch { expected: 9, actual: 8 });
    }
}
