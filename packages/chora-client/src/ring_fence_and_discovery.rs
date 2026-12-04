// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Three-Ring Licence Fence (`E0`), canonical `www-engine-worker` discovery,
//! and re-exported fail-closed old-web host-bridge authorization.
//!
//! Ring A: unmodified upstream Device OS.
//! Ring B: QualiaDB, Aether, Webizen, Etalon, Synth, Poet, Chora spatial commons (`CC-BY-NC-ND-4.0`).
//! Ring C: `webizen-WWW-engine` (`MPL-2.0` Covered Software) as an isolated sibling process
//! (`www-engine-worker`, with audited transition fallback to `chora-worker` until repo rename).

pub use crate::bridge_auth::{authorize_old_web_host_bridge, is_valid_https_web_origin};
pub use crate::path_security::{WorkerPathError, validate_secure_worker_executable_path};
use crate::path_security::{
    is_symlink_or_reparse, validate_no_traversal_and_absolute, validate_secure_search_dir,
};
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

pub const WWW_ENGINE_WORKER_ENV: &str = "WEBIZEN_WWW_ENGINE_WORKER";
#[cfg(windows)]
pub const CANONICAL_WORKER_BINARY_NAME: &str = "www-engine-worker.exe";
#[cfg(not(windows))]
pub const CANONICAL_WORKER_BINARY_NAME: &str = "www-engine-worker";

#[cfg(windows)]
pub const LEGACY_TRANSITION_WORKER_BINARY_NAME: &str = "chora-worker.exe";
#[cfg(not(windows))]
pub const LEGACY_TRANSITION_WORKER_BINARY_NAME: &str = "chora-worker";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LicenceRing {
    RingADeviceOsUpstream,
    RingBUserAgentOverlayCcByNcNd4,
    RingCWwwEngineMpl20,
}

impl LicenceRing {
    pub const fn spdx_id(self) -> &'static str {
        match self {
            Self::RingADeviceOsUpstream => "upstream-device-os",
            Self::RingBUserAgentOverlayCcByNcNd4 => "CC-BY-NC-ND-4.0",
            Self::RingCWwwEngineMpl20 => "MPL-2.0",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkerBoundaryMode {
    /// Separate sibling OS process speaking over the parent-owned IPC pipe.
    SiblingProcessIpc,
    /// Prohibited: static or in-process library linkage between Ring B and Ring C.
    StaticLibraryLink,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RingFenceError {
    StaticLinkProhibited,
    MixedLicenceOnSingleArtefact { artefact: String },
    RingCRelabeledAsRingB,
    InvalidHostRing(LicenceRing),
    InvalidWorkerRing(LicenceRing),
    MissingDualLicenceNotice,
    EmptyArtefactName,
    InvalidWorkerPath(WorkerPathError),
}

impl fmt::Display for RingFenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StaticLinkProhibited => f.write_str(
                "E0 licence fence forbids statically linking Ring C MPL-2.0 into Ring B",
            ),
            Self::MixedLicenceOnSingleArtefact { artefact } => {
                write!(
                    f,
                    "E0 licence fence forbids mixing Ring B and Ring C licences on {artefact}"
                )
            }
            Self::RingCRelabeledAsRingB => {
                f.write_str("E0 licence fence forbids relabeling Ring C Covered Software as Ring B")
            }
            Self::InvalidHostRing(ring) => {
                write!(f, "host artefact must remain Ring B, got {ring:?}")
            }
            Self::InvalidWorkerRing(ring) => {
                write!(
                    f,
                    "old-web worker must remain Ring C (MPL-2.0), got {ring:?}"
                )
            }
            Self::MissingDualLicenceNotice => {
                f.write_str("installer manifest must declare separate Ring B and MPL-2.0 notices")
            }
            Self::EmptyArtefactName => {
                f.write_str("host and worker artefact names must be nonempty")
            }
            Self::InvalidWorkerPath(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for RingFenceError {}

impl From<WorkerPathError> for RingFenceError {
    fn from(value: WorkerPathError) -> Self {
        Self::InvalidWorkerPath(value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiblingWorkerRingFenceManifest {
    pub host_artefact: String,
    pub host_ring: LicenceRing,
    pub host_declared_licence: String,
    pub worker_artefact: String,
    pub worker_ring: LicenceRing,
    pub worker_declared_licence: String,
    pub worker_source_repo: String,
    pub boundary_mode: WorkerBoundaryMode,
    pub links_ring_c_into_ring_b: bool,
    pub mixes_licences_in_single_artefact: bool,
    pub worker_depends_on_qualia_or_ring_b: bool,
    pub dual_licence_installer_notice: bool,
}

impl SiblingWorkerRingFenceManifest {
    pub fn canonical(host_artefact: impl Into<String>, worker_artefact: impl Into<String>) -> Self {
        Self {
            host_artefact: host_artefact.into(),
            host_ring: LicenceRing::RingBUserAgentOverlayCcByNcNd4,
            host_declared_licence: LicenceRing::RingBUserAgentOverlayCcByNcNd4.spdx_id().into(),
            worker_artefact: worker_artefact.into(),
            worker_ring: LicenceRing::RingCWwwEngineMpl20,
            worker_declared_licence: LicenceRing::RingCWwwEngineMpl20.spdx_id().into(),
            worker_source_repo: "webizen-WWW-engine".into(),
            boundary_mode: WorkerBoundaryMode::SiblingProcessIpc,
            links_ring_c_into_ring_b: false,
            mixes_licences_in_single_artefact: false,
            worker_depends_on_qualia_or_ring_b: false,
            dual_licence_installer_notice: true,
        }
    }

    pub fn validate(&self) -> Result<(), RingFenceError> {
        let host = self.host_artefact.trim();
        let worker = self.worker_artefact.trim();
        if host.is_empty() || worker.is_empty() {
            return Err(RingFenceError::EmptyArtefactName);
        }
        if self.boundary_mode != WorkerBoundaryMode::SiblingProcessIpc
            || self.links_ring_c_into_ring_b
        {
            return Err(RingFenceError::StaticLinkProhibited);
        }
        if self.mixes_licences_in_single_artefact || self.worker_depends_on_qualia_or_ring_b {
            return Err(RingFenceError::MixedLicenceOnSingleArtefact {
                artefact: self.worker_artefact.clone(),
            });
        }
        if host.eq_ignore_ascii_case(worker) {
            return Err(RingFenceError::MixedLicenceOnSingleArtefact {
                artefact: self.host_artefact.clone(),
            });
        }
        if declares_mixed_licences(&self.host_declared_licence) {
            return Err(RingFenceError::MixedLicenceOnSingleArtefact {
                artefact: self.host_artefact.clone(),
            });
        }
        if declares_mixed_licences(&self.worker_declared_licence) {
            return Err(RingFenceError::MixedLicenceOnSingleArtefact {
                artefact: self.worker_artefact.clone(),
            });
        }
        if self.worker_ring == LicenceRing::RingBUserAgentOverlayCcByNcNd4
            || claims_ring_b_licence(&self.worker_declared_licence)
        {
            return Err(RingFenceError::RingCRelabeledAsRingB);
        }
        if self.worker_ring != LicenceRing::RingCWwwEngineMpl20 {
            return Err(RingFenceError::InvalidWorkerRing(self.worker_ring));
        }
        if self.worker_declared_licence.trim() != "MPL-2.0" {
            return Err(RingFenceError::RingCRelabeledAsRingB);
        }
        let repo = self.worker_source_repo.trim().to_ascii_lowercase();
        if repo.is_empty() || repo.contains("qualia") || repo.contains("aether") {
            return Err(RingFenceError::RingCRelabeledAsRingB);
        }
        if self.host_ring != LicenceRing::RingBUserAgentOverlayCcByNcNd4 {
            return Err(RingFenceError::InvalidHostRing(self.host_ring));
        }
        if self.host_declared_licence.trim() != "CC-BY-NC-ND-4.0" {
            return Err(RingFenceError::InvalidHostRing(self.host_ring));
        }
        if !self.dual_licence_installer_notice {
            return Err(RingFenceError::MissingDualLicenceNotice);
        }
        Ok(())
    }
}

fn declares_mixed_licences(licence: &str) -> bool {
    let upper = licence.to_ascii_uppercase();
    upper.contains("MPL")
        && (upper.contains("CC-BY") || upper.contains("CC BY") || upper.contains("RING B"))
}

fn claims_ring_b_licence(licence: &str) -> bool {
    let lower = licence.to_ascii_lowercase();
    lower.contains("cc-by")
        || lower.contains("cc by")
        || lower.contains("ring b")
        || lower.contains("mediaprophet")
        || lower.contains("anti-slavery")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkerBinaryOrigin {
    CanonicalEnv,
    CanonicalSiblingDir,
    AuditedLegacyFallbackEnv,
    AuditedLegacyFallbackSiblingDir,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedWorkerBinary {
    pub path: PathBuf,
    pub origin: WorkerBinaryOrigin,
    pub used_legacy_fallback: bool,
    pub audit_note: String,
}

fn classify_worker_candidate(
    candidate: &Path,
    from_env: bool,
) -> Result<ResolvedWorkerBinary, WorkerPathError> {
    let name = candidate
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| WorkerPathError::InvalidWorkerFilename(candidate.to_path_buf()))?;
    let (origin, used_legacy_fallback, audit_note) = if name == CANONICAL_WORKER_BINARY_NAME {
        (
            if from_env {
                WorkerBinaryOrigin::CanonicalEnv
            } else {
                WorkerBinaryOrigin::CanonicalSiblingDir
            },
            false,
            format!(
                "Resolved canonical Ring C old-web engine worker: {}",
                candidate.display()
            ),
        )
    } else if name == LEGACY_TRANSITION_WORKER_BINARY_NAME {
        (
            if from_env {
                WorkerBinaryOrigin::AuditedLegacyFallbackEnv
            } else {
                WorkerBinaryOrigin::AuditedLegacyFallbackSiblingDir
            },
            true,
            format!(
                "Audited transition fallback to legacy {name} binary ({}) while WebCivics/chora -> webizen-www-engine rename completes",
                candidate.display()
            ),
        )
    } else {
        return Err(WorkerPathError::InvalidWorkerFilename(
            candidate.to_path_buf(),
        ));
    };
    Ok(ResolvedWorkerBinary {
        path: candidate.to_path_buf(),
        origin,
        used_legacy_fallback,
        audit_note,
    })
}

fn resolve_in_dir(
    dir: &Path,
    from_env: bool,
) -> Result<Option<ResolvedWorkerBinary>, WorkerPathError> {
    validate_secure_search_dir(dir)?;
    for name in [
        CANONICAL_WORKER_BINARY_NAME,
        LEGACY_TRANSITION_WORKER_BINARY_NAME,
    ] {
        let candidate = dir.join(name);
        match fs::symlink_metadata(&candidate) {
            Ok(_) => {
                validate_secure_worker_executable_path(&candidate)?;
                return classify_worker_candidate(&candidate, from_env).map(Some);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(WorkerPathError::Io {
                    path: candidate,
                    kind: error.kind(),
                });
            }
        }
    }
    Ok(None)
}

/// Resolves the Ring C sibling worker executable, preferring `{dir}/www-engine-worker`
/// and falling back to `{dir}/chora-worker` with an explicit audit record.
pub fn resolve_worker_binary_with(
    env_override: Option<&Path>,
    search_dirs: &[&Path],
) -> Result<ResolvedWorkerBinary, WorkerPathError> {
    if let Some(override_path) = env_override {
        validate_no_traversal_and_absolute(override_path)?;
        let meta = fs::symlink_metadata(override_path).map_err(|error| WorkerPathError::Io {
            path: override_path.to_path_buf(),
            kind: error.kind(),
        })?;
        if is_symlink_or_reparse(&meta) {
            return Err(WorkerPathError::SymlinkOrReparsePointProhibited(
                override_path.to_path_buf(),
            ));
        }
        if meta.is_dir() {
            if let Some(found) = resolve_in_dir(override_path, true)? {
                return Ok(found);
            }
            return Err(WorkerPathError::NotFound {
                searched_dirs: vec![override_path.to_path_buf()],
            });
        }
        validate_secure_worker_executable_path(override_path)?;
        return classify_worker_candidate(override_path, true);
    }

    let mut searched = Vec::with_capacity(search_dirs.len());
    for dir in search_dirs {
        searched.push(dir.to_path_buf());
        if let Some(found) = resolve_in_dir(dir, false)? {
            return Ok(found);
        }
    }
    Err(WorkerPathError::NotFound {
        searched_dirs: searched,
    })
}

/// Resolves the Ring C sibling worker executable from `WEBIZEN_WWW_ENGINE_WORKER` or
/// the current executable's sibling install directory.
pub fn resolve_worker_binary() -> Result<ResolvedWorkerBinary, WorkerPathError> {
    let env_val = std::env::var_os(WWW_ENGINE_WORKER_ENV).filter(|v| !v.is_empty());
    let env_path = env_val.map(PathBuf::from);
    let sibling_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()));
    let dirs: Vec<&Path> = sibling_dir.iter().map(PathBuf::as_path).collect();
    resolve_worker_binary_with(env_path.as_deref(), &dirs)
}
