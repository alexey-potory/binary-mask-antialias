use binary_mask_antialias::{
    antialias_binary, antialias_binary_alpha, antialias_mask, antialias_mask_alpha, AaMode,
    AaOptions, EdgeCurve, MaskAaError,
};

#[test]
fn output_accessors_are_consistent() {
    let mask = vec![0, 255, 255, 0];
    let out = antialias_mask(2, 2, &mask, AaOptions::new(AaMode::Balanced)).unwrap();

    let borrowed = out.alpha().to_vec();
    let consumed = out.into_alpha();

    assert_eq!(borrowed, consumed);
}

#[test]
fn binary_output_api_matches_binary_alpha_helper() {
    let inside = vec![true, false, false, true, true, false];
    let options = AaOptions::new(AaMode::Balanced).with_radius(1.5);

    let from_output = antialias_binary(3, 2, &inside, options).unwrap();
    let from_helper = antialias_binary_alpha(3, 2, &inside, options).unwrap();

    assert_eq!(from_output.alpha(), from_helper.as_slice());
}

#[test]
fn inverted_threshold_keeps_boundary_inclusive() {
    let mask = vec![127, 128];
    let options = AaOptions::new(AaMode::Quality).with_radius(0.25);

    let normal = antialias_mask_alpha(2, 1, &mask, options).unwrap();
    let inverted = antialias_mask_alpha(2, 1, &mask, options.with_invert(true)).unwrap();

    assert_eq!(normal, vec![0, 255]);
    assert_eq!(inverted, vec![255, 0]);
}

#[test]
fn fast_mode_box_coverage_is_predictable_for_one_dimensional_masks() {
    let mask = vec![255, 0, 0];
    let out = antialias_mask_alpha(
        3,
        1,
        &mask,
        AaOptions::new(AaMode::Fast).with_radius(1.0),
    )
    .unwrap();

    assert_eq!(out, vec![128, 85, 0]);
}

#[test]
fn contour_builder_methods_update_options() {
    let options = AaOptions::new(AaMode::Contour)
        .with_contour_supersample(8)
        .with_contour_simplify(0.25)
        .with_contour_smooth_iters(4)
        .with_contour_preserve_image_edges(false)
        .with_contour_adaptive_supersample(true)
        .with_contour_edge_band(3.5);

    assert_eq!(options.mode, AaMode::Contour);
    assert_eq!(options.contour_supersample, 8);
    assert_eq!(options.contour_simplify, 0.25);
    assert_eq!(options.contour_smooth_iters, 4);
    assert!(!options.contour_preserve_image_edges);
    assert!(options.contour_adaptive_supersample);
    assert_eq!(options.contour_edge_band, 3.5);
}

#[test]
fn all_modes_return_same_size() {
    let mask = vec![0, 0, 255, 255, 0, 0, 255, 255, 0];
    for mode in [AaMode::Fast, AaMode::Balanced, AaMode::Quality, AaMode::Contour] {
        let out = antialias_mask(3, 3, &mask, AaOptions::new(mode)).unwrap();
        assert_eq!(out.alpha().len(), mask.len());
    }
}

#[test]
fn invert_switches_foreground() {
    let mask = vec![0u8; 4];
    let out = antialias_mask(
        2,
        2,
        &mask,
        AaOptions::new(AaMode::Quality).with_invert(true),
    )
    .unwrap();
    assert_eq!(out.alpha(), &[255u8; 4][..]);
}

#[test]
fn contour_mode_handles_staircase_mask() {
    let mask = vec![
        255, 0, 0, 0,
        255, 255, 0, 0,
        255, 255, 255, 0,
        255, 255, 255, 255,
    ];

    let out = antialias_mask(
        4,
        4,
        &mask,
        AaOptions::new(AaMode::Contour)
            .with_contour_supersample(4)
            .with_contour_simplify(0.5)
            .with_contour_smooth_iters(2),
    )
    .unwrap();

    assert!(out.alpha().iter().any(|&v| v > 0 && v < 255));
}

#[test]
fn contour_mode_preserves_canvas_edge_corners_by_default() {
    let mut mask = vec![0u8; 6 * 6];
    for y in 0..4 {
        for x in 0..4 {
            mask[y * 6 + x] = 255;
        }
    }

    let out = antialias_mask(
        6,
        6,
        &mask,
        AaOptions::new(AaMode::Contour)
            .with_contour_supersample(8)
            .with_contour_simplify(0.75)
            .with_contour_smooth_iters(3),
    )
    .unwrap();

    assert_eq!(out.alpha()[0], 255);
    assert_eq!(out.alpha()[1], 255);
    assert_eq!(out.alpha()[6], 255);
}

#[test]
fn mask_and_binary_helpers_are_consistent_after_thresholding() {
    let mask = vec![0, 255, 128, 127, 255, 0];
    let inside: Vec<bool> = mask.iter().map(|&px| px >= 128).collect();
    let options = AaOptions::new(AaMode::Quality).with_radius(1.25);

    let from_mask = antialias_mask_alpha(3, 2, &mask, options).unwrap();
    let from_binary = antialias_binary_alpha(3, 2, &inside, options).unwrap();

    assert_eq!(from_mask, from_binary);
}

#[test]
fn threshold_is_inclusive() {
    let mask = vec![127, 128];
    let out = antialias_mask_alpha(
        2,
        1,
        &mask,
        AaOptions::new(AaMode::Quality).with_radius(0.25),
    )
    .unwrap();

    assert_eq!(out, vec![0, 255]);
}

#[test]
fn all_modes_keep_solid_masks_solid() {
    let background = vec![0u8; 9];
    let foreground = vec![255u8; 9];

    for mode in [AaMode::Fast, AaMode::Balanced, AaMode::Quality, AaMode::Contour] {
        let background_out = antialias_mask(3, 3, &background, AaOptions::new(mode)).unwrap();
        assert_eq!(background_out.alpha(), &[0u8; 9][..], "mode={mode:?}");

        let foreground_out = antialias_mask(3, 3, &foreground, AaOptions::new(mode)).unwrap();
        assert_eq!(foreground_out.alpha(), &[255u8; 9][..], "mode={mode:?}");
    }
}

#[test]
fn validation_rejects_zero_dimensions() {
    let err = antialias_mask(0, 1, &[], AaOptions::default()).unwrap_err();
    assert_eq!(err, MaskAaError::InvalidDimensions { width: 0, height: 1 });
}

#[test]
fn validation_rejects_dimension_mismatch() {
    let err = antialias_mask(2, 2, &[0, 255, 0], AaOptions::default()).unwrap_err();
    assert_eq!(err, MaskAaError::DimensionMismatch { expected: 4, actual: 3 });
}

#[test]
fn validation_rejects_invalid_radius() {
    let err = antialias_mask(
        1,
        1,
        &[255],
        AaOptions::new(AaMode::Quality).with_radius(0.0),
    )
    .unwrap_err();
    assert_eq!(err, MaskAaError::InvalidRadius(0.0));

    let err = antialias_mask(
        1,
        1,
        &[255],
        AaOptions::new(AaMode::Quality).with_radius(f32::NAN),
    )
    .unwrap_err();
    assert!(matches!(err, MaskAaError::InvalidRadius(v) if v.is_nan()));
}

#[test]
fn validation_rejects_invalid_contour_options() {
    let err = antialias_mask(
        1,
        1,
        &[255],
        AaOptions::new(AaMode::Contour).with_contour_supersample(0),
    )
    .unwrap_err();
    assert_eq!(err, MaskAaError::InvalidSupersample(0));

    let err = antialias_mask(
        1,
        1,
        &[255],
        AaOptions::new(AaMode::Contour).with_contour_supersample(65),
    )
    .unwrap_err();
    assert_eq!(err, MaskAaError::InvalidSupersample(65));

    let err = antialias_mask(
        1,
        1,
        &[255],
        AaOptions::new(AaMode::Contour).with_contour_simplify(-0.1),
    )
    .unwrap_err();
    assert_eq!(err, MaskAaError::InvalidSimplify(-0.1));

    let err = antialias_mask(
        1,
        1,
        &[255],
        AaOptions::new(AaMode::Contour).with_contour_edge_band(f32::INFINITY),
    )
    .unwrap_err();
    assert_eq!(err, MaskAaError::InvalidEdgeBand(f32::INFINITY));
}

#[test]
fn smoothstep_curve_preserves_solid_extremes() {
    let mask = vec![0, 0, 255, 255];
    let out = antialias_mask(
        4,
        1,
        &mask,
        AaOptions::new(AaMode::Quality)
            .with_radius(0.25)
            .with_curve(EdgeCurve::Smoothstep),
    )
    .unwrap();

    assert_eq!(out.alpha(), &[0, 0, 255, 255][..]);
}

#[cfg(feature = "debug")]
#[test]
fn debug_timings_include_contour_stages() {
    let mask = vec![
        255, 0, 0, 0,
        255, 255, 0, 0,
        255, 255, 255, 0,
        255, 255, 255, 255,
    ];

    let out = antialias_mask(
        4,
        4,
        &mask,
        AaOptions::new(AaMode::Contour)
            .with_contour_supersample(4)
            .with_contour_simplify(0.5)
            .with_contour_smooth_iters(2)
            .with_debug(true),
    )
    .unwrap();

    let debug = out.debug().expect("debug info");
    assert!(debug.stages.iter().any(|stage| stage.name == "threshold"));
    assert!(debug.stages.iter().any(|stage| stage.name == "contour_extract"));
    assert!(debug.stages.iter().any(|stage| stage.name == "contour_rasterize_scanline"));
    assert!(debug.slowest_stage().is_some());
    assert!(debug.contour.unwrap().points_extracted > 0);
}

#[cfg(feature = "debug")]
#[test]
fn adaptive_supersample_reports_band_stats() {
    let mask = vec![
        255, 0, 0, 0,
        255, 255, 0, 0,
        255, 255, 255, 0,
        255, 255, 255, 255,
    ];

    let out = antialias_mask(
        4,
        4,
        &mask,
        AaOptions::new(AaMode::Contour)
            .with_contour_supersample(8)
            .with_contour_simplify(0.5)
            .with_contour_smooth_iters(2)
            .with_contour_adaptive_supersample(true)
            .with_contour_edge_band(2.0)
            .with_debug(true),
    )
    .unwrap();

    let debug = out.debug().expect("debug info");
    assert!(debug.stages.iter().any(|stage| stage.name == "contour_build_adaptive_band"));
    let contour = debug.contour.expect("contour stats");
    assert!(contour.adaptive_supersample);
    assert!(contour.adaptive_pixels > 0);
}
