//! Unit tests for `display_rig_surface`: `DisplayRigSurfaceSet` arbitrary scaling and `OUT-05`
//! `HardingFlashGuard` `< 3 Hz` photosensitive flash-rate clamping.
//!
//! Copyright (c) 2026 Timothy Charles Holborn — CC BY-NC-ND 4.0.

use super::*;

#[test]
fn k1_n3_triple_monitor_desk_takes_direct_view_single_host_fast_path() {
    let rig = DisplayRigSurfaceSet::single_host_direct_monitors("desk-3x", 3, 2560, 1440)
        .expect("valid K=1 G=1 N=3 desk surface set");
    assert_eq!(rig.display_count(), 3);
    assert_eq!(rig.host_count(), 1);
    assert_eq!(rig.gpu_count(), 1);
    assert!(rig.is_direct_view_single_host_fast_path());
    assert!(rig.surfaces.iter().all(|s| s.warp_bypass && s.rig_locked_exposure));
}

#[test]
fn k25_g4_n100_dome_scales_with_zero_hardcoded_caps() {
    let mut surfaces = Vec::with_capacity(100);
    for host in 0..25u32 {
        for gpu in 0..4u32 {
            surfaces.push(SurfaceFrustumBinding {
                display_id: format!("dome-h{host:02}-g{gpu}"),
                gpu_index: gpu,
                host_index: host,
                width_px: 4096,
                height_px: 2160,
                bezel_mm: [0.0, 0.0, 0.0, 0.0],
                off_axis_frustum: [-0.62, 0.48, -0.45, 0.55],
                warp_bypass: false,
                rig_locked_exposure: true,
            });
        }
    }
    let dome = DisplayRigSurfaceSet::new("planetarium-100x4k", surfaces)
        .expect("valid K=25 G=4 N=100 dome surface set");
    assert_eq!(dome.host_count(), 25);
    assert_eq!(dome.gpu_count(), 100);
    assert_eq!(dome.display_count(), 100);
    assert!(!dome.is_direct_view_single_host_fast_path());
}

#[test]
fn surface_set_fails_closed_on_unlocked_exposure_duplicates_and_bad_geometry() {
    assert_eq!(
        DisplayRigSurfaceSet::new("empty", Vec::new()),
        Err(DisplayRigSurfaceError::EmptySurfaceSet)
    );

    // Unlocked rig_locked_exposure on N > 1 MUST fail closed.
    let mut desk = DisplayRigSurfaceSet::single_host_direct_monitors("desk-2x", 2, 1920, 1080)
        .expect("valid 2-monitor desk");
    desk.surfaces[1].rig_locked_exposure = false;
    assert_eq!(
        desk.validate(),
        Err(DisplayRigSurfaceError::UnlockedMultiDisplayExposure {
            display_id: "monitor-1".to_string(),
        })
    );

    // Duplicate display_id MUST fail closed.
    let mut dup = DisplayRigSurfaceSet::single_host_direct_monitors("dup-rig", 2, 1920, 1080)
        .expect("valid base");
    dup.surfaces[1].display_id = "monitor-0".to_string();
    assert_eq!(
        dup.validate(),
        Err(DisplayRigSurfaceError::DuplicateDisplayId {
            display_id: "monitor-0".to_string(),
        })
    );

    // Zero pixel dimension, negative bezel, and inverted frustum fail closed.
    let mut bad_dim = DisplayRigSurfaceSet::single_host_direct_monitors("d", 1, 1920, 1080).unwrap();
    bad_dim.surfaces[0].width_px = 0;
    assert!(matches!(bad_dim.validate(), Err(DisplayRigSurfaceError::InvalidSurfaceDimensions { .. })));

    let mut bad_bezel = DisplayRigSurfaceSet::single_host_direct_monitors("b", 1, 1920, 1080).unwrap();
    bad_bezel.surfaces[0].bezel_mm[2] = -2.0;
    assert!(matches!(bad_bezel.validate(), Err(DisplayRigSurfaceError::InvalidBezelCompensation { .. })));

    let mut bad_frustum = DisplayRigSurfaceSet::single_host_direct_monitors("f", 1, 1920, 1080).unwrap();
    bad_frustum.surfaces[0].off_axis_frustum = [0.5, 0.5, -0.3, 0.3];
    assert!(matches!(bad_frustum.validate(), Err(DisplayRigSurfaceError::InvalidOffAxisFrustum { .. })));
}

#[test]
fn harding_flash_guard_allows_steady_fades_clamps_strobes_and_recovers() {
    let tokens = SereneHospitalityTokens::serene_default();
    let mut guard = HardingFlashGuard::from_hospitality_tokens(&tokens).expect("2.5 Hz guard");
    assert_eq!(guard.max_flash_hz(), 2.5);
    assert_eq!(guard.transitions_in_window(), 0);

    // Smooth monotonic ramp (0.0 -> 1.0) never triggers opposing-reversal clamping.
    for step in 0..=10 {
        let t = (step as f64) * 0.05;
        let luma = (step as f32) * 0.1;
        assert_eq!(guard.record_frame(t, luma), Ok(HardingSafetyAction::Allow));
    }
    assert!(guard.transitions_in_window() <= 1);
    guard.reset();

    // High-frequency ~7 Hz strobe (alternating 0.05 / 0.95 every 70 ms within 0.98 s)
    // MUST clamp every opposing flash beyond the 2.5 Hz serene cap (< 3.0 Hz Harding ceiling).
    let mut clamped_count = 0usize;
    assert_eq!(guard.record_frame(0.0, 0.05), Ok(HardingSafetyAction::Allow));
    for i in 1..=14 {
        let t = (i as f64) * 0.07;
        let luma = if i % 2 == 1 { 0.95 } else { 0.05 };
        match guard.record_frame(t, luma).expect("valid strobe sample") {
            HardingSafetyAction::Allow => {}
            HardingSafetyAction::ClampTransition { damping_factor } => {
                assert!(damping_factor > 0.0 && damping_factor <= 0.5);
                clamped_count += 1;
            }
        }
    }
    assert!(clamped_count >= 5, "strobe must clamp opposing transitions once flash rate exceeds cap");
    assert!(guard.effective_flash_hz() <= guard.max_flash_hz());
    assert!(guard.effective_flash_hz() < HARDING_FLASH_MAX_HZ);

    // After > 1.0 s calm period, rolling window evicts expired transitions and allows fresh transitions again.
    assert_eq!(guard.record_frame(2.5, 0.86), Ok(HardingSafetyAction::Allow));
    assert_eq!(guard.transitions_in_window(), 0);
    assert_eq!(guard.record_frame(2.6, 0.10), Ok(HardingSafetyAction::Allow));
    assert_eq!(guard.transitions_in_window(), 1);
}

#[test]
fn harding_flash_guard_fails_closed_on_invalid_caps_and_samples() {
    assert!(matches!(
        HardingFlashGuard::try_new(3.5),
        Err(DisplayRigSurfaceError::InvalidHardingFlashCap { .. })
    ));
    assert!(matches!(
        HardingFlashGuard::try_new(f32::NAN),
        Err(DisplayRigSurfaceError::InvalidHardingFlashCap { .. })
    ));

    let mut guard = HardingFlashGuard::serene_default();
    assert!(matches!(
        guard.record_frame(-0.1, 0.5),
        Err(DisplayRigSurfaceError::NonFiniteOrNegativeTimestamp { .. })
    ));
    assert!(matches!(
        guard.record_frame(f64::NAN, 0.5),
        Err(DisplayRigSurfaceError::NonFiniteOrNegativeTimestamp { .. })
    ));
    assert!(matches!(
        guard.record_frame(0.1, 1.5),
        Err(DisplayRigSurfaceError::InvalidLuminanceSample { .. })
    ));
    assert!(matches!(
        guard.record_frame(0.1, f32::NAN),
        Err(DisplayRigSurfaceError::InvalidLuminanceSample { .. })
    ));
    assert_eq!(guard.record_frame(1.0, 0.4), Ok(HardingSafetyAction::Allow));
    assert!(matches!(
        guard.record_frame(0.9, 0.5),
        Err(DisplayRigSurfaceError::NonMonotonicTimestamp { .. })
    ));
}
