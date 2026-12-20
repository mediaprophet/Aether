//! Unit tests for `aether::hospitality_lens` (`WP-SOTA-18` Phase 3).
//!
//! Copyright (c) 2026 Timothy Charles Holborn — CC BY-NC-ND 4.0.

use super::*;

#[test]
fn serene_hospitality_tokens_enforce_harding_and_non_coercion() {
    let ok = SereneHospitalityTokens::default();
    assert_eq!(ok.profile_id, SERENE_HOSPITALITY_DEFAULT_ID);
    assert!(ok.harding_flash_hz_max <= HARDING_FLASH_MAX_HZ);
    assert!(!ok.dark_pattern_popups_allowed);
    assert!(!ok.nagging_modals_allowed);
    assert!(!ok.auto_open_drawers_on_startup);
    assert!(ok.opt_in_source_whisper_default);
    assert!(ok.validate().is_ok());

    let mut bad_flash = ok;
    bad_flash.harding_flash_hz_max = 3.5;
    assert!(matches!(
        bad_flash.validate(),
        Err(HospitalityLensError::HardingFlashCapExceeded { .. })
    ));

    let mut bad_zero = ok;
    bad_zero.harding_flash_hz_max = 0.0;
    assert!(bad_zero.validate().is_err());

    let mut bad_nan = ok;
    bad_nan.harding_flash_hz_max = f32::NAN;
    assert!(bad_nan.validate().is_err());

    let mut bad_popup = ok;
    bad_popup.dark_pattern_popups_allowed = true;
    assert!(matches!(
        bad_popup.validate(),
        Err(HospitalityLensError::CoerciveInteractionForbidden { .. })
    ));

    let mut bad_modal = ok;
    bad_modal.nagging_modals_allowed = true;
    assert!(bad_modal.validate().is_err());

    let mut bad_contrast = ok;
    bad_contrast.min_contrast_ratio = 3.0;
    assert!(matches!(
        bad_contrast.validate(),
        Err(HospitalityLensError::InsufficientContrastRatio { .. })
    ));
}

#[test]
fn assistive_micro_lens_log_space_uplift_and_fail_closed_validation() {
    let place = AssistiveMicroLensScale::try_new(100.0).unwrap();
    let micro = AssistiveMicroLensScale::try_new(1.0e-3).unwrap();
    let cellular = AssistiveMicroLensScale::try_new(1.0e-6).unwrap();

    assert_eq!(place.meronymy_relation(), "hasStructuralPart");
    assert_eq!(micro.meronymy_relation(), "hostsMicroOrganism");
    assert_eq!(cellular.meronymy_relation(), "hasCellularSample");

    // Midpoint in log space between 10^2 m and 10^-6 m is 10^-2 m
    let mid = AssistiveMicroLensScale::interpolate_log_space(place, cellular, 0.5).unwrap();
    assert!((mid.log10_m() - (-2.0)).abs() < 1e-9);
    assert_eq!(mid.meronymy_relation(), "hostsMicroOrganism");

    // Quarter-way between 10^2 m and 10^-6 m is 10^0 m (1.0 m Form scale)
    let form = AssistiveMicroLensScale::interpolate_log_space(place, cellular, 0.25).unwrap();
    assert!((form.scale_m - 1.0).abs() < 1e-9);
    assert_eq!(form.meronymy_relation(), "hasStructuralPart");

    // Fail closed on non-finite, zero, negative, and out-of-range scales
    assert!(AssistiveMicroLensScale::try_new(0.0).is_err());
    assert!(AssistiveMicroLensScale::try_new(-1.0).is_err());
    assert!(AssistiveMicroLensScale::try_new(f64::NAN).is_err());
    assert!(AssistiveMicroLensScale::try_new(f64::INFINITY).is_err());
    assert!(AssistiveMicroLensScale::try_new(1.0e-9).is_err());
    assert!(AssistiveMicroLensScale::try_new(1.0e5).is_err());
    assert!(AssistiveMicroLensScale::from_log10(f64::NAN).is_err());
    assert!(AssistiveMicroLensScale::interpolate_log_space(place, cellular, f64::NAN).is_err());
}

#[test]
fn maturity_admission_fails_closed_on_m2_m3_violations() {
    assert_eq!(
        validate_maturity_admission(CommonsMaturityLevel::M0, true, true).unwrap(),
        CommonsMaturityLevel::M0
    );
    assert_eq!(
        validate_maturity_admission(CommonsMaturityLevel::M1, true, true).unwrap(),
        CommonsMaturityLevel::M1
    );

    assert_eq!(
        validate_maturity_admission(CommonsMaturityLevel::M2, true, false),
        Err(
            HospitalityLensError::MaturityGateBlockedProbabilisticSelfAttestation {
                level: CommonsMaturityLevel::M2
            }
        )
    );
    assert_eq!(
        validate_maturity_admission(CommonsMaturityLevel::M3, false, true),
        Err(HospitalityLensError::MaturityGateBlockedLegacyHexFallback {
            level: CommonsMaturityLevel::M3
        })
    );
    assert_eq!(
        validate_maturity_admission(CommonsMaturityLevel::M3, false, false).unwrap(),
        CommonsMaturityLevel::M3
    );

    for level in CommonsMaturityLevel::ALL {
        assert!(level.ontology_iri().starts_with("https://ns.civics.au/qualiadb/production#"));
    }

    let badge = CommonsMaturityBadgeSpec::from_level(CommonsMaturityLevel::M2, 0.94);
    assert_eq!(badge.tag, "M2");
    assert_eq!(badge.tone, MaturityBadgeTone::VerifiedPhysical);
    assert_eq!(badge.confidence_pct, 94);
    assert_eq!(CommonsMaturityBadgeSpec::from_level(CommonsMaturityLevel::M0, f32::NAN).confidence_pct, 0);
}

#[test]
fn source_whisper_and_pc_paydown_validate_fail_closed() {
    let mut sw = SourceWhisperToken::new(
        "urn:oa:annotation:host:form-01",
        "did:q42:zQmVerifiedAnchor01",
        "did:q42:person:timothy-holborn",
        PcPaydownPolicyBadge::default(),
    )
    .unwrap();
    assert!(!sw.open);
    sw.toggle();
    assert!(sw.open);
    assert_eq!(sw.paydown.status_label(), "Free for Natural Persons (PC-PAYDOWN-1.0)");

    sw.paydown.discharged_to_permissive_commons = true;
    assert_eq!(sw.paydown.status_label(), "$0 PermissiveCommons (Discharged)");

    let bad_paydown = PcPaydownPolicyBadge {
        free_for_natural_persons: false,
        discharged_to_permissive_commons: false,
        perpetual_fees_prohibited: true,
    };
    assert_eq!(
        bad_paydown.validate(),
        Err(HospitalityLensError::PaydownNaturalPersonAccessRequired)
    );

    let perpetual = PcPaydownPolicyBadge {
        free_for_natural_persons: true,
        discharged_to_permissive_commons: false,
        perpetual_fees_prohibited: false,
    };
    assert_eq!(
        perpetual.validate(),
        Err(HospitalityLensError::PaydownPerpetualFeesForbidden)
    );

    assert!(SourceWhisperToken::new(
        "bad-uri",
        "did:q42:zQmOk",
        "did:q42:person:x",
        PcPaydownPolicyBadge::default()
    )
    .is_err());
    assert!(SourceWhisperToken::new(
        "urn:oa:annotation:ok",
        "did:web:wrong",
        "did:q42:person:x",
        PcPaydownPolicyBadge::default()
    )
    .is_err());
    assert!(SourceWhisperToken::new(
        "urn:oa:annotation:ok",
        "did:q42:zQmOk",
        "   ",
        PcPaydownPolicyBadge::default()
    )
    .is_err());
}

#[test]
fn live_lookdev_revision_tracks_all_tiers_and_sensoria_without_rebuild() {
    let mut rev = LiveLookDevRevision::default();
    assert_eq!(rev.revision, 0);
    assert!(!rev.requires_rebuild);

    for tier in HardwareTierPreviewTag::ALL {
        rev.set_hardware_tier(tier);
        assert_eq!(rev.hardware_tier, tier);
        assert!(!rev.requires_rebuild);
    }
    for profile in FaunaSensoriumTag::ALL {
        rev.set_fauna_sensorium(profile);
        assert_eq!(rev.fauna_sensorium, profile);
        assert!(!rev.requires_rebuild);
    }
    for lens in PresentationLensKind::ALL {
        rev.set_lens(lens);
        assert_eq!(rev.active_lens, lens);
        assert!(lens.ontology_iri().starts_with("https://ns.civics.au/qualiadb/core#"));
        assert!(!rev.requires_rebuild);
    }
    rev.set_cross_spectrum_overlay(true);
    let micro = AssistiveMicroLensScale::from_log10(-3.0).unwrap();
    rev.set_micro_scale(micro);
    assert_eq!(rev.active_lens, PresentationLensKind::SpatialLens);
    assert_eq!(rev.revision, 15);
    assert!(!rev.requires_rebuild);
}
