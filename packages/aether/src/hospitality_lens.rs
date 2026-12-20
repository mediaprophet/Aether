//! Reusable host-composable primitives for Multi-Lens presentation, `serene-hospitality-default`
//! visual/motion tokens, `M0-M3` Commons Maturity admission, `Source Whisper` (`oa:Annotation` ->
//! `did:q42`), `PC-PAYDOWN-1.0` ODRL badges, and zero-rebuild Live Look-Dev revision tracking.
//!
//! Copyright (c) 2026 Timothy Charles Holborn — CC BY-NC-ND 4.0.
//! Human-rights, fiduciary, guardianship, and human-agency vocabulary exclusively.
//! Aether is a toolkit consumed by host applications; no product identity is hardcoded here.

use core::fmt;

/// Canonical identifier for the calm, non-coercive default hospitality profile.
pub const SERENE_HOSPITALITY_DEFAULT_ID: &str = "serene-hospitality-default";
/// OUT-05 Harding photosensitive flash-rate ceiling in Hertz.
pub const HARDING_FLASH_MAX_HZ: f32 = 3.0;
/// Canonical `PC-PAYDOWN-1.0` finite-recoupment licence identifier.
pub const PC_PAYDOWN_LICENCE_ID: &str = "PC-PAYDOWN-1.0";

/// Fail-closed validation errors for Aether hospitality, lens, maturity, and provenance primitives.
#[derive(Clone, Debug, PartialEq)]
pub enum HospitalityLensError {
    HardingFlashCapExceeded { hz: f32 },
    CoerciveInteractionForbidden { field: &'static str },
    InsufficientContrastRatio { ratio: f32 },
    NonPositiveOrNonFiniteScale { scale_m: f64 },
    ScaleOutOfSupportedRange { scale_m: f64 },
    NonFiniteInterpolationFactor { t: f64 },
    MaturityGateBlockedProbabilisticSelfAttestation { level: CommonsMaturityLevel },
    MaturityGateBlockedLegacyHexFallback { level: CommonsMaturityLevel },
    InvalidSourceWhisperUri { field: &'static str },
    PaydownPerpetualFeesForbidden,
    PaydownNaturalPersonAccessRequired,
}

impl fmt::Display for HospitalityLensError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HardingFlashCapExceeded { hz } => write!(f, "flash cap {hz} Hz > 3.0 Hz"),
            Self::CoerciveInteractionForbidden { field } => write!(f, "`{field}` must be false"),
            Self::InsufficientContrastRatio { ratio } => write!(f, "contrast {ratio} < 4.5"),
            Self::NonPositiveOrNonFiniteScale { scale_m } => write!(f, "invalid scale {scale_m} m"),
            Self::ScaleOutOfSupportedRange { scale_m } => write!(f, "scale {scale_m} m outside [1e-6, 1e2]"),
            Self::NonFiniteInterpolationFactor { t } => write!(f, "non-finite lerp factor {t}"),
            Self::MaturityGateBlockedProbabilisticSelfAttestation { level } => {
                write!(f, "{} blocked: probabilistic self-attestation", level.tag())
            }
            Self::MaturityGateBlockedLegacyHexFallback { level } => {
                write!(f, "{} blocked: legacy HEX/sRGB fallback", level.tag())
            }
            Self::InvalidSourceWhisperUri { field } => write!(f, "invalid source whisper `{field}`"),
            Self::PaydownPerpetualFeesForbidden => write!(f, "perpetual fees prohibited"),
            Self::PaydownNaturalPersonAccessRequired => write!(f, "natural persons access must be free"),
        }
    }
}

impl std::error::Error for HospitalityLensError {}

/// Calm visual, motion, and anti-coercion tokens for `serene-hospitality-default`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SereneHospitalityTokens {
    pub profile_id: &'static str,
    pub harding_flash_hz_max: f32,
    pub dark_pattern_popups_allowed: bool,
    pub nagging_modals_allowed: bool,
    pub auto_open_drawers_on_startup: bool,
    pub opt_in_source_whisper_default: bool,
    pub min_contrast_ratio: f32,
    pub calm_spacing_unit_px: u16,
    pub surface_radius_px: u16,
    pub reduced_motion_respect: bool,
}

impl SereneHospitalityTokens {
    pub const fn serene_default() -> Self {
        Self {
            profile_id: SERENE_HOSPITALITY_DEFAULT_ID,
            harding_flash_hz_max: 2.5,
            dark_pattern_popups_allowed: false,
            nagging_modals_allowed: false,
            auto_open_drawers_on_startup: false,
            opt_in_source_whisper_default: true,
            min_contrast_ratio: 7.0,
            calm_spacing_unit_px: 8,
            surface_radius_px: 8,
            reduced_motion_respect: true,
        }
    }

    pub fn validate(&self) -> Result<(), HospitalityLensError> {
        if !self.harding_flash_hz_max.is_finite()
            || self.harding_flash_hz_max <= 0.0
            || self.harding_flash_hz_max > HARDING_FLASH_MAX_HZ
        {
            return Err(HospitalityLensError::HardingFlashCapExceeded { hz: self.harding_flash_hz_max });
        }
        if self.dark_pattern_popups_allowed {
            return Err(HospitalityLensError::CoerciveInteractionForbidden { field: "dark_pattern_popups_allowed" });
        }
        if self.nagging_modals_allowed {
            return Err(HospitalityLensError::CoerciveInteractionForbidden { field: "nagging_modals_allowed" });
        }
        if !self.min_contrast_ratio.is_finite() || self.min_contrast_ratio < 4.5 {
            return Err(HospitalityLensError::InsufficientContrastRatio { ratio: self.min_contrast_ratio });
        }
        Ok(())
    }
}

impl Default for SereneHospitalityTokens {
    fn default() -> Self { Self::serene_default() }
}

/// Canonical v1.9 one-click presentation lens selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PresentationLensKind {
    #[default]
    SpatialLens,
    PageLens,
    MapLens,
}

impl PresentationLensKind {
    pub const ALL: [Self; 3] = [Self::SpatialLens, Self::PageLens, Self::MapLens];

    pub const fn id(self) -> &'static str {
        match self { Self::SpatialLens => "spatial_lens", Self::PageLens => "page_lens", Self::MapLens => "map_lens" }
    }

    pub const fn label(self) -> &'static str {
        match self { Self::SpatialLens => "Spatial Lens", Self::PageLens => "Page Lens", Self::MapLens => "Map Lens" }
    }

    pub const fn ontology_iri(self) -> &'static str {
        match self {
            Self::SpatialLens => "https://ns.civics.au/qualiadb/core#SpatialLens",
            Self::PageLens => "https://ns.civics.au/qualiadb/core#PageLens",
            Self::MapLens => "https://ns.civics.au/qualiadb/core#MapLens",
        }
    }
}

/// Validated physical scale for `AssistiveMicroLens` uplift (`10^2 m -> 10^-3 m -> 10^-6 m`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssistiveMicroLensScale {
    pub scale_m: f64,
}

impl AssistiveMicroLensScale {
    pub const MAX_SCALE_M: f64 = 100.0;
    pub const FORM_SCALE_M: f64 = 1.0;
    pub const MICRO_ORGANISM_SCALE_M: f64 = 1.0e-3;
    pub const MIN_SCALE_M: f64 = 1.0e-6;

    pub fn try_new(scale_m: f64) -> Result<Self, HospitalityLensError> {
        if !scale_m.is_finite() || scale_m <= 0.0 {
            return Err(HospitalityLensError::NonPositiveOrNonFiniteScale { scale_m });
        }
        if !(Self::MIN_SCALE_M..=Self::MAX_SCALE_M).contains(&scale_m) {
            return Err(HospitalityLensError::ScaleOutOfSupportedRange { scale_m });
        }
        Ok(Self { scale_m })
    }

    pub fn from_log10(log10_m: f64) -> Result<Self, HospitalityLensError> {
        if !log10_m.is_finite() {
            return Err(HospitalityLensError::NonPositiveOrNonFiniteScale { scale_m: log10_m });
        }
        Self::try_new(10.0_f64.powf(log10_m))
    }

    pub fn interpolate_log_space(from: Self, to: Self, t: f64) -> Result<Self, HospitalityLensError> {
        if !t.is_finite() {
            return Err(HospitalityLensError::NonFiniteInterpolationFactor { t });
        }
        let log_a = from.scale_m.log10();
        let log_b = to.scale_m.log10();
        let scale = 10.0_f64.powf(log_a + (log_b - log_a) * t.clamp(0.0, 1.0));
        Self::try_new(scale.clamp(Self::MIN_SCALE_M, Self::MAX_SCALE_M))
    }

    pub fn log10_m(self) -> f64 { self.scale_m.log10() }

    pub fn meronymy_relation(self) -> &'static str {
        if self.scale_m <= 3.162_277_66e-5 { "hasCellularSample" }
        else if self.scale_m <= 1.0e-2 { "hostsMicroOrganism" }
        else { "hasStructuralPart" }
    }
}

impl Default for AssistiveMicroLensScale {
    fn default() -> Self { Self { scale_m: Self::FORM_SCALE_M } }
}

/// Canonical `M0-M3` Commons Maturity level (`qprod:CommonsMaturityTier`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommonsMaturityLevel { M0 = 0, #[default] M1 = 1, M2 = 2, M3 = 3 }

impl CommonsMaturityLevel {
    pub const ALL: [Self; 4] = [Self::M0, Self::M1, Self::M2, Self::M3];

    pub const fn tag(self) -> &'static str {
        match self { Self::M0 => "M0", Self::M1 => "M1", Self::M2 => "M2", Self::M3 => "M3" }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::M0 => "M0 Provisional Sketch",
            Self::M1 => "M1 Cohort-Parameterized",
            Self::M2 => "M2 Physics-Coupled",
            Self::M3 => "M3 Specialist-Attested",
        }
    }

    pub const fn ontology_iri(self) -> &'static str {
        match self {
            Self::M0 => "https://ns.civics.au/qualiadb/production#M0AgentSeededProvisionalSketch",
            Self::M1 => "https://ns.civics.au/qualiadb/production#M1StructurallyAndCohortParameterized",
            Self::M2 => "https://ns.civics.au/qualiadb/production#M2PhysicsAndPhenomenonCoupled",
            Self::M3 => "https://ns.civics.au/qualiadb/production#M3SpecialistAndCommunityAttestedBenchmark",
        }
    }
}

/// Visual tone for unobtrusive `M0-M3` pill badges rendered by host apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaturityBadgeTone { Muted, Informational, VerifiedPhysical, SpecialistBenchmark }

/// Host-composable specification for an unobtrusive `M0-M3` maturity badge pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommonsMaturityBadgeSpec {
    pub level: CommonsMaturityLevel,
    pub tag: &'static str,
    pub tone: MaturityBadgeTone,
    pub aria_label: &'static str,
    pub confidence_pct: u8,
}

impl CommonsMaturityBadgeSpec {
    pub fn from_level(level: CommonsMaturityLevel, confidence: f32) -> Self {
        let tone = match level {
            CommonsMaturityLevel::M0 => MaturityBadgeTone::Muted,
            CommonsMaturityLevel::M1 => MaturityBadgeTone::Informational,
            CommonsMaturityLevel::M2 => MaturityBadgeTone::VerifiedPhysical,
            CommonsMaturityLevel::M3 => MaturityBadgeTone::SpecialistBenchmark,
        };
        let confidence_pct = if confidence.is_finite() {
            (confidence.clamp(0.0, 1.0) * 100.0).round() as u8
        } else { 0 };
        Self { level, tag: level.tag(), tone, aria_label: level.label(), confidence_pct }
    }
}

/// Fail-closed Bridge §3.2 maturity gate rejecting `M2`/`M3` on AI self-attestation or HEX fallback.
pub fn validate_maturity_admission(
    level: CommonsMaturityLevel,
    attested_solely_by_probabilistic_agent: bool,
    uses_legacy_hex_color_fallback: bool,
) -> Result<CommonsMaturityLevel, HospitalityLensError> {
    if level >= CommonsMaturityLevel::M2 {
        if attested_solely_by_probabilistic_agent {
            return Err(HospitalityLensError::MaturityGateBlockedProbabilisticSelfAttestation { level });
        }
        if uses_legacy_hex_color_fallback {
            return Err(HospitalityLensError::MaturityGateBlockedLegacyHexFallback { level });
        }
    }
    Ok(level)
}

/// `PC-PAYDOWN-1.0` ODRL two-pathway commons policy badge descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcPaydownPolicyBadge {
    pub free_for_natural_persons: bool,
    pub discharged_to_permissive_commons: bool,
    pub perpetual_fees_prohibited: bool,
}

impl Default for PcPaydownPolicyBadge {
    fn default() -> Self {
        Self { free_for_natural_persons: true, discharged_to_permissive_commons: false, perpetual_fees_prohibited: true }
    }
}

impl PcPaydownPolicyBadge {
    pub fn validate(&self) -> Result<(), HospitalityLensError> {
        if !self.free_for_natural_persons { return Err(HospitalityLensError::PaydownNaturalPersonAccessRequired); }
        if !self.perpetual_fees_prohibited { return Err(HospitalityLensError::PaydownPerpetualFeesForbidden); }
        Ok(())
    }

    pub const fn status_label(self) -> &'static str {
        if self.discharged_to_permissive_commons { "$0 PermissiveCommons (Discharged)" }
        else { "Free for Natural Persons (PC-PAYDOWN-1.0)" }
    }
}

/// Toggleable `Source Whisper` (`oa:Annotation` -> `did:q42`) provenance descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceWhisperToken {
    pub annotation_uri: String,
    pub q42_did_anchor: String,
    pub attributed_to: String,
    pub open: bool,
    pub paydown: PcPaydownPolicyBadge,
}

impl SourceWhisperToken {
    pub fn new(
        annotation_uri: impl Into<String>,
        q42_did_anchor: impl Into<String>,
        attributed_to: impl Into<String>,
        paydown: PcPaydownPolicyBadge,
    ) -> Result<Self, HospitalityLensError> {
        let token = Self {
            annotation_uri: annotation_uri.into(),
            q42_did_anchor: q42_did_anchor.into(),
            attributed_to: attributed_to.into(),
            open: false,
            paydown,
        };
        token.validate()?;
        Ok(token)
    }

    pub fn validate(&self) -> Result<(), HospitalityLensError> {
        let ann_ok = self.annotation_uri.starts_with("urn:oa:annotation:")
            || self.annotation_uri.starts_with("https://")
            || self.annotation_uri.starts_with("oa:");
        if !ann_ok { return Err(HospitalityLensError::InvalidSourceWhisperUri { field: "annotation_uri" }); }
        if !self.q42_did_anchor.starts_with("did:q42:") || self.q42_did_anchor.len() <= 8 {
            return Err(HospitalityLensError::InvalidSourceWhisperUri { field: "q42_did_anchor" });
        }
        if self.attributed_to.trim().is_empty() {
            return Err(HospitalityLensError::InvalidSourceWhisperUri { field: "attributed_to" });
        }
        self.paydown.validate()
    }

    pub fn toggle(&mut self) { self.open = !self.open; }
}

/// Reusable hardware-tier preview tag (`H0..H6MultiDisplay`, zero hardcoded display caps).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HardwareTierPreviewTag { H0Phone, H1Mobile, #[default] H3Desktop, H5Cinema, H6MultiDisplay }

impl HardwareTierPreviewTag {
    pub const ALL: [Self; 5] = [Self::H0Phone, Self::H1Mobile, Self::H3Desktop, Self::H5Cinema, Self::H6MultiDisplay];

    pub const fn tag(self) -> &'static str {
        match self {
            Self::H0Phone => "H0Phone", Self::H1Mobile => "H1Mobile", Self::H3Desktop => "H3Desktop",
            Self::H5Cinema => "H5Cinema", Self::H6MultiDisplay => "H6MultiDisplay",
        }
    }
}

/// Non-anthropocentric observer sensorium tag (`qdb:FaunaSensoriumProfile`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FaunaSensoriumTag {
    #[default]
    HumanTrichromatic,
    PollinatorAvianUv300_400nm,
    ThermalLwir8_14um,
    StokesPolarization,
    GeomagneticInclination,
}

impl FaunaSensoriumTag {
    pub const ALL: [Self; 5] = [
        Self::HumanTrichromatic, Self::PollinatorAvianUv300_400nm,
        Self::ThermalLwir8_14um, Self::StokesPolarization, Self::GeomagneticInclination,
    ];

    pub const fn tag(self) -> &'static str {
        match self {
            Self::HumanTrichromatic => "human_trichromatic",
            Self::PollinatorAvianUv300_400nm => "pollinator_avian_uv_300_400nm",
            Self::ThermalLwir8_14um => "thermal_lwir_8_14um",
            Self::StokesPolarization => "stokes_polarization",
            Self::GeomagneticInclination => "geomagnetic_inclination",
        }
    }
}

/// Zero-rebuild live Look-Dev parameter update tracker composable by any Aether host app.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveLookDevRevision {
    pub revision: u64,
    pub requires_rebuild: bool,
    pub hardware_tier: HardwareTierPreviewTag,
    pub fauna_sensorium: FaunaSensoriumTag,
    pub assistive_cross_spectrum_overlay: bool,
    pub active_lens: PresentationLensKind,
    pub micro_scale: AssistiveMicroLensScale,
}

impl LiveLookDevRevision {
    pub fn bump(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.requires_rebuild = false;
    }
    pub fn set_hardware_tier(&mut self, tier: HardwareTierPreviewTag) { self.hardware_tier = tier; self.bump(); }
    pub fn set_fauna_sensorium(&mut self, profile: FaunaSensoriumTag) { self.fauna_sensorium = profile; self.bump(); }
    pub fn set_cross_spectrum_overlay(&mut self, enabled: bool) { self.assistive_cross_spectrum_overlay = enabled; self.bump(); }
    pub fn set_lens(&mut self, lens: PresentationLensKind) { self.active_lens = lens; self.bump(); }
    pub fn set_micro_scale(&mut self, scale: AssistiveMicroLensScale) {
        self.active_lens = PresentationLensKind::SpatialLens;
        self.micro_scale = scale;
        self.bump();
    }
}

#[cfg(test)]
#[path = "hospitality_lens_tests.rs"]
mod tests;
