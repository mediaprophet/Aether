//! Reusable topology-agnostic multi-display surface contract (`WP-SOTA-21`) and `OUT-05`
//! Harding `< 3 Hz` temporal luminance-flash safety monitor (`WP-SOTA-18`) for Aether host apps.
//!
//! Copyright (c) 2026 Timothy Charles Holborn — CC BY-NC-ND 4.0.
//! Human-rights, fiduciary, guardianship, and human-agency vocabulary exclusively.
//! Aether is a toolkit consumed by host applications; no product identity is hardcoded here.

use core::fmt;
use std::collections::BTreeSet;

use crate::hospitality_lens::{HARDING_FLASH_MAX_HZ, SereneHospitalityTokens};

/// Rolling temporal analysis window (seconds) for ITU-R BT.1702 / Harding flash checks.
pub const HARDING_WINDOW_SECONDS: f64 = 1.0;
/// Minimum opposing relative luminance transition step counted as a flash half-cycle.
pub const HARDING_MIN_LUMA_DELTA: f32 = 0.10;
/// Fixed zero-heap ring buffer capacity for rolling 1-second flash transition tracking.
pub const HARDING_RING_CAPACITY: usize = 128;

/// Fail-closed validation errors for Aether multi-display surface bindings and Harding flash tracking.
#[derive(Clone, Debug, PartialEq)]
pub enum DisplayRigSurfaceError {
    EmptySurfaceSet,
    EmptyDisplayId { index: usize },
    DuplicateDisplayId { display_id: String },
    InvalidSurfaceDimensions { display_id: String, width_px: u32, height_px: u32 },
    InvalidBezelCompensation { display_id: String },
    InvalidOffAxisFrustum { display_id: String },
    UnlockedMultiDisplayExposure { display_id: String },
    InvalidHardingFlashCap { hz: f32 },
    NonFiniteOrNegativeTimestamp { timestamp_s: f64 },
    NonMonotonicTimestamp { prev_s: f64, current_s: f64 },
    InvalidLuminanceSample { luma: f32 },
}

impl fmt::Display for DisplayRigSurfaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySurfaceSet => write!(f, "display rig surface set must declare at least 1 surface"),
            Self::EmptyDisplayId { index } => write!(f, "surface at index {index} has empty display_id"),
            Self::DuplicateDisplayId { display_id } => write!(f, "duplicate display_id `{display_id}`"),
            Self::InvalidSurfaceDimensions { display_id, width_px, height_px } => {
                write!(f, "surface `{display_id}` has zero dimensions ({width_px}x{height_px})")
            }
            Self::InvalidBezelCompensation { display_id } => {
                write!(f, "surface `{display_id}` has negative or non-finite bezel_mm")
            }
            Self::InvalidOffAxisFrustum { display_id } => {
                write!(f, "surface `{display_id}` has invalid off-axis frustum bounds")
            }
            Self::UnlockedMultiDisplayExposure { display_id } => {
                write!(f, "multi-display surface `{display_id}` must lock rig_locked_exposure")
            }
            Self::InvalidHardingFlashCap { hz } => {
                write!(f, "invalid Harding flash cap {hz} Hz (must be in (0.0, {HARDING_FLASH_MAX_HZ}])")
            }
            Self::NonFiniteOrNegativeTimestamp { timestamp_s } => {
                write!(f, "invalid timestamp {timestamp_s} s (must be finite and >= 0.0)")
            }
            Self::NonMonotonicTimestamp { prev_s, current_s } => {
                write!(f, "non-monotonic timestamp {current_s} s < previous {prev_s} s")
            }
            Self::InvalidLuminanceSample { luma } => {
                write!(f, "invalid relative luminance {luma} (must be finite and in [0.0, 1.0])")
            }
        }
    }
}

impl std::error::Error for DisplayRigSurfaceError {}

/// One native Aether surface frustum binding inside a topology-agnostic display rig.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceFrustumBinding {
    pub display_id: String,
    pub gpu_index: u32,
    pub host_index: u32,
    pub width_px: u32,
    pub height_px: u32,
    /// Bezel compensation `[left, right, top, bottom]` in millimeters (finite, `>= 0.0`).
    pub bezel_mm: [f32; 4],
    /// Asymmetric off-axis tangent bounds `[left, right, bottom, top]` (`left < right`, `bottom < top`).
    pub off_axis_frustum: [f32; 4],
    /// `true` on direct-view monitors to bypass geometric warp and edge-blend at zero cost.
    pub warp_bypass: bool,
    /// Must be `true` whenever `N > 1` displays share a rig to eliminate inter-screen exposure seams.
    pub rig_locked_exposure: bool,
}

impl SurfaceFrustumBinding {
    /// Fail-closed validation of dimensions, bezel geometry, off-axis frustum, and exposure lock.
    pub fn validate(&self, index: usize, multi_display: bool) -> Result<(), DisplayRigSurfaceError> {
        if self.display_id.trim().is_empty() {
            return Err(DisplayRigSurfaceError::EmptyDisplayId { index });
        }
        if self.width_px == 0 || self.height_px == 0 {
            return Err(DisplayRigSurfaceError::InvalidSurfaceDimensions {
                display_id: self.display_id.clone(),
                width_px: self.width_px,
                height_px: self.height_px,
            });
        }
        if self.bezel_mm.iter().any(|mm| !mm.is_finite() || *mm < 0.0) {
            return Err(DisplayRigSurfaceError::InvalidBezelCompensation {
                display_id: self.display_id.clone(),
            });
        }
        let [left, right, bottom, top] = self.off_axis_frustum;
        if self.off_axis_frustum.iter().any(|v| !v.is_finite()) || left >= right || bottom >= top {
            return Err(DisplayRigSurfaceError::InvalidOffAxisFrustum {
                display_id: self.display_id.clone(),
            });
        }
        if multi_display && !self.rig_locked_exposure {
            return Err(DisplayRigSurfaceError::UnlockedMultiDisplayExposure {
                display_id: self.display_id.clone(),
            });
        }
        Ok(())
    }
}

/// Topology-agnostic `K >= 1` hosts x `G >= 1` GPUs x `N >= 1` native Aether surface frustums.
///
/// Enforces zero hardcoded caps on display, GPU, or host counts; single-host direct-view
/// multi-monitor desks (`K = 1`, all `warp_bypass == true`) run on the zero-network fast path.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayRigSurfaceSet {
    pub rig_id: String,
    pub surfaces: Vec<SurfaceFrustumBinding>,
}

impl DisplayRigSurfaceSet {
    pub fn new(
        rig_id: impl Into<String>,
        surfaces: Vec<SurfaceFrustumBinding>,
    ) -> Result<Self, DisplayRigSurfaceError> {
        let set = Self {
            rig_id: rig_id.into(),
            surfaces,
        };
        set.validate()?;
        Ok(set)
    }

    /// Build an everyday `K = 1, G = 1, N >= 1` direct-view multi-monitor desk surface set.
    pub fn single_host_direct_monitors(
        rig_id: impl Into<String>,
        count: usize,
        width_px: u32,
        height_px: u32,
    ) -> Result<Self, DisplayRigSurfaceError> {
        let mut surfaces = Vec::with_capacity(count);
        for idx in 0..count {
            surfaces.push(SurfaceFrustumBinding {
                display_id: format!("monitor-{idx}"),
                gpu_index: 0,
                host_index: 0,
                width_px,
                height_px,
                bezel_mm: [0.0, 0.0, 0.0, 0.0],
                off_axis_frustum: [-0.577, 0.577, -0.325, 0.325],
                warp_bypass: true,
                rig_locked_exposure: true,
            });
        }
        Self::new(rig_id, surfaces)
    }

    /// Total display surface count (`N`).
    pub fn display_count(&self) -> usize {
        self.surfaces.len()
    }

    /// Distinct host node count (`K`) with zero hardcoded limits.
    pub fn host_count(&self) -> usize {
        let mut hosts = BTreeSet::new();
        for s in &self.surfaces {
            hosts.insert(s.host_index);
        }
        hosts.len()
    }

    /// Distinct `(host_index, gpu_index)` adapter count (`G`) with zero hardcoded limits.
    pub fn gpu_count(&self) -> usize {
        let mut gpus = BTreeSet::new();
        for s in &self.surfaces {
            gpus.insert((s.host_index, s.gpu_index));
        }
        gpus.len()
    }

    /// True iff `K = 1` host and every surface bypasses projector warp/edge-blending.
    pub fn is_direct_view_single_host_fast_path(&self) -> bool {
        !self.surfaces.is_empty()
            && self.host_count() == 1
            && self.surfaces.iter().all(|s| s.warp_bypass)
    }

    /// Fail-closed validation across all surfaces (`N >= 1`, unique IDs, valid frustums, locked exposure).
    pub fn validate(&self) -> Result<(), DisplayRigSurfaceError> {
        if self.surfaces.is_empty() {
            return Err(DisplayRigSurfaceError::EmptySurfaceSet);
        }
        let multi_display = self.surfaces.len() > 1;
        let mut seen_ids = BTreeSet::new();
        for (idx, surface) in self.surfaces.iter().enumerate() {
            surface.validate(idx, multi_display)?;
            if !seen_ids.insert(surface.display_id.as_str()) {
                return Err(DisplayRigSurfaceError::DuplicateDisplayId {
                    display_id: surface.display_id.clone(),
                });
            }
        }
        Ok(())
    }
}

/// Output action produced by [`HardingFlashGuard::record_frame`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HardingSafetyAction {
    /// Transition is within the `< 3.0 Hz` photosensitive safety envelope.
    Allow,
    /// Transition would exceed the flash ceiling; scale luminance delta by `damping_factor` in `(0.0, 1.0)`.
    ClampTransition { damping_factor: f32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct FlashTransitionSample {
    timestamp_s: f64,
    direction: i8,
}

impl FlashTransitionSample {
    const ZERO: Self = Self {
        timestamp_s: 0.0,
        direction: 0,
    };
}

/// Zero-heap fixed-ring rolling 1-second `OUT-05` Harding `< 3 Hz` flash safety guard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HardingFlashGuard {
    max_flash_hz: f32,
    ring: [FlashTransitionSample; HARDING_RING_CAPACITY],
    head: usize,
    len: usize,
    last_timestamp_s: Option<f64>,
    last_luma: Option<f32>,
    last_significant_dir: i8,
}

impl HardingFlashGuard {
    /// Construct a guard bound to [`SereneHospitalityTokens::harding_flash_hz_max`].
    pub fn from_hospitality_tokens(
        tokens: &SereneHospitalityTokens,
    ) -> Result<Self, DisplayRigSurfaceError> {
        Self::try_new(tokens.harding_flash_hz_max)
    }

    /// Construct a guard with explicit flash ceiling `hz` in `(0.0, 3.0]`.
    pub fn try_new(max_flash_hz: f32) -> Result<Self, DisplayRigSurfaceError> {
        if !max_flash_hz.is_finite() || max_flash_hz <= 0.0 || max_flash_hz > HARDING_FLASH_MAX_HZ {
            return Err(DisplayRigSurfaceError::InvalidHardingFlashCap { hz: max_flash_hz });
        }
        Ok(Self {
            max_flash_hz,
            ring: [FlashTransitionSample::ZERO; HARDING_RING_CAPACITY],
            head: 0,
            len: 0,
            last_timestamp_s: None,
            last_luma: None,
            last_significant_dir: 0,
        })
    }

    /// Calm default guard configured from [`SereneHospitalityTokens::serene_default`] (`2.5 Hz`).
    pub const fn serene_default() -> Self {
        Self {
            max_flash_hz: SereneHospitalityTokens::serene_default().harding_flash_hz_max,
            ring: [FlashTransitionSample::ZERO; HARDING_RING_CAPACITY],
            head: 0,
            len: 0,
            last_timestamp_s: None,
            last_luma: None,
            last_significant_dir: 0,
        }
    }

    pub const fn max_flash_hz(&self) -> f32 {
        self.max_flash_hz
    }

    /// Number of significant opposing luminance transitions currently inside the rolling 1-second window.
    pub const fn transitions_in_window(&self) -> usize {
        self.len
    }

    /// Effective flash rate (Hz) inside the current 1-second window (`2` opposing transitions = `1` flash).
    pub fn effective_flash_hz(&self) -> f32 {
        (self.len as f32) * 0.5
    }

    /// Clear rolling state when switching presentations cleanly.
    pub fn reset(&mut self) {
        self.head = 0;
        self.len = 0;
        self.last_timestamp_s = None;
        self.last_luma = None;
        self.last_significant_dir = 0;
    }

    /// Record a frame's monotonic timestamp (`seconds >= 0.0`) and normalized relative luminance (`[0.0, 1.0]`).
    ///
    /// Fails closed on non-finite, negative, non-monotonic, or out-of-range inputs.
    pub fn record_frame(
        &mut self,
        timestamp_s: f64,
        relative_luminance: f32,
    ) -> Result<HardingSafetyAction, DisplayRigSurfaceError> {
        if !timestamp_s.is_finite() || timestamp_s < 0.0 {
            return Err(DisplayRigSurfaceError::NonFiniteOrNegativeTimestamp { timestamp_s });
        }
        if !relative_luminance.is_finite() || !(0.0..=1.0).contains(&relative_luminance) {
            return Err(DisplayRigSurfaceError::InvalidLuminanceSample { luma: relative_luminance });
        }
        if let Some(prev_s) = self.last_timestamp_s {
            if timestamp_s < prev_s {
                return Err(DisplayRigSurfaceError::NonMonotonicTimestamp {
                    prev_s,
                    current_s: timestamp_s,
                });
            }
        }

        // Evict samples older than the rolling 1.0 s Harding window.
        while self.len > 0 {
            let oldest = self.ring[self.head];
            if timestamp_s - oldest.timestamp_s > HARDING_WINDOW_SECONDS {
                self.head = (self.head + 1) % HARDING_RING_CAPACITY;
                self.len -= 1;
            } else {
                break;
            }
        }
        if self.len == 0 {
            self.last_significant_dir = 0;
        }

        self.last_timestamp_s = Some(timestamp_s);
        let Some(prev_luma) = self.last_luma else {
            self.last_luma = Some(relative_luminance);
            return Ok(HardingSafetyAction::Allow);
        };

        let delta = relative_luminance - prev_luma;
        if delta.abs() < HARDING_MIN_LUMA_DELTA {
            self.last_luma = Some(relative_luminance);
            return Ok(HardingSafetyAction::Allow);
        }

        let dir: i8 = if delta > 0.0 { 1 } else { -1 };
        let is_opposing_or_initial = self.last_significant_dir == 0 || dir != self.last_significant_dir;
        if !is_opposing_or_initial {
            self.last_luma = Some(relative_luminance);
            return Ok(HardingSafetyAction::Allow);
        }

        // 2 opposing transitions = 1 full flash cycle; enforce strictly < 3.0 Hz AND <= max_flash_hz.
        let prospective_hz = ((self.len + 1) as f32) * 0.5;
        if prospective_hz > self.max_flash_hz || prospective_hz >= HARDING_FLASH_MAX_HZ {
            let damping_factor = ((HARDING_MIN_LUMA_DELTA * 0.85) / delta.abs()).clamp(0.05, 0.5);
            self.last_luma = Some((prev_luma + delta * damping_factor).clamp(0.0, 1.0));
            return Ok(HardingSafetyAction::ClampTransition { damping_factor });
        }

        self.push_transition(FlashTransitionSample {
            timestamp_s,
            direction: dir,
        });
        self.last_significant_dir = dir;
        self.last_luma = Some(relative_luminance);
        Ok(HardingSafetyAction::Allow)
    }

    fn push_transition(&mut self, sample: FlashTransitionSample) {
        if self.len == HARDING_RING_CAPACITY {
            self.head = (self.head + 1) % HARDING_RING_CAPACITY;
            self.len -= 1;
        }
        let tail = (self.head + self.len) % HARDING_RING_CAPACITY;
        self.ring[tail] = sample;
        self.len += 1;
    }
}

impl Default for HardingFlashGuard {
    fn default() -> Self {
        Self::serene_default()
    }
}

#[cfg(test)]
#[path = "display_rig_surface_tests.rs"]
mod tests;
