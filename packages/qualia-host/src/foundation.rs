// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Concrete required QualiaDB foundation for the supported native effect profile.
use std::path::Path;

use crate::receipt_journal::{DurableReceiptJournal, DurableWebizenSentinelGate};
use crate::{ExecutionLimits, HostError, QualiaRuntime, UiSender};
use qualia_poet_host::{
    PoetSnapshot, scoped_effects::ScopedEffects, vibe_sentinel::WebizenSentinelGate,
};

/// Real QualiaDB services, borrowing native owner-held state and policy buffers.
pub type NativeScopedRuntime<'host, 'policy> =
    QualiaRuntime<ScopedEffects<'host>, WebizenSentinelGate<'policy>>;

/// Real QualiaDB services paired with [`DurableWebizenSentinelGate`] so governed
/// extension receipts are durably flushed to a file-backed journal before publication.
pub type NativeDurableScopedRuntime<'host, 'policy> =
    QualiaRuntime<ScopedEffects<'host>, DurableWebizenSentinelGate<'policy>>;

/// Compose the canonical scoped host and Sentinel within a native admission scope.
///
/// The native owner must authenticate/admit the subject, retain this borrow inside
/// that transaction, and supply adopted policy/grants. Use `PoetSnapshot::from_daemon`
/// after actual daemon initialization. `PoetSnapshot::live` is unsuitable because
/// it can silently substitute demo data. A detached snapshot is rejected here.
///
/// The current canonical scoped profile supports pulse.publish, hid.poll,
/// crypto.generate_key and crypto.sign; it denies graph reads/writes and generic
/// capability invocation. This function does not broaden its grants.
///
/// `WebizenSentinelGate` receipts go to caller-owned RAM NQuins unless wrapped in
/// [`DurableWebizenSentinelGate`] via [`scoped_durable_native_runtime`].
pub fn scoped_native_runtime<'host, 'policy>(
    snapshot: &'host mut PoetSnapshot,
    grants: &'host [&'host str],
    gate: WebizenSentinelGate<'policy>,
    limits: ExecutionLimits,
    ui: UiSender,
) -> Result<NativeScopedRuntime<'host, 'policy>, HostError> {
    if !snapshot.attached {
        return Err(HostError::MissingQualiaFoundation);
    }
    let host = ScopedEffects::new(snapshot, grants).map_err(HostError::Diagnostic)?;
    QualiaRuntime::new(
        host,
        gate,
        grants.iter().map(|id| (*id).to_owned()).collect(),
        limits,
        ui,
    )
}

/// Compose the canonical scoped host and [`WebizenSentinelGate`] with an append-only,
/// `sync_data()`-flushed file-backed [`DurableReceiptJournal`] sink.
pub fn scoped_durable_native_runtime<'host, 'policy>(
    snapshot: &'host mut PoetSnapshot,
    grants: &'host [&'host str],
    gate: WebizenSentinelGate<'policy>,
    receipt_journal_path: impl AsRef<Path>,
    limits: ExecutionLimits,
    ui: UiSender,
) -> Result<NativeDurableScopedRuntime<'host, 'policy>, HostError> {
    if !snapshot.attached {
        return Err(HostError::MissingQualiaFoundation);
    }
    let journal = DurableReceiptJournal::open(receipt_journal_path)
        .map_err(|_| HostError::Trap(vibescript_abi::VibeTrap::ReceiptPersistenceFailed))?;
    let durable_gate = DurableWebizenSentinelGate::with_journal(gate, journal);
    let host = ScopedEffects::new(snapshot, grants).map_err(HostError::Diagnostic)?;
    QualiaRuntime::new(
        host,
        durable_gate,
        grants.iter().map(|id| (*id).to_owned()).collect(),
        limits,
        ui,
    )
}
