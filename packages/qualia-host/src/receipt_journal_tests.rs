// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0

//! Unit tests for [`DurableReceiptJournal`] and [`DurableWebizenSentinelGate`].

use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};

use qualia_core_db::NQuin;
use qualia_core_db::modalities::logic::deontic::OP_PERMIT;
use qualia_poet_host::{
    PoetSnapshot,
    vibe_sentinel::{WebizenSentinelGate, make_deontic_norm_quin},
};
use vibe::extension_registry::CallExecutionContext;
use vibescript_abi::{
    CompletionStatus, EffectSet, ExecutionMode, ExecutionReceiptHeader, RegistryGeneration,
    ResourceEnvelope, SentinelPolicyGate, StableFuncId, VibeTrap, q_hash_str,
};

use crate::receipt_journal::{
    DurableReceiptJournal, DurableWebizenSentinelGate, RECEIPT_JOURNAL_RECORD_BYTES,
    ReceiptJournalError,
};
use crate::{ExecutionLimits, scoped_durable_native_runtime, ui_channel};

fn sample_receipt(ticket_id: u64, lamport: u64, policy_gen: u64) -> ExecutionReceiptHeader {
    ExecutionReceiptHeader {
        ticket_id,
        actor_did_hash: 0xABCD_1234,
        provider_iri_hash: 0x1111_2222_3333_4444,
        func_iri_hash: 0x5555_6666_7777_8888,
        stable_id: StableFuncId::new(3, 19),
        mode: ExecutionMode::GovernedApplication,
        status: CompletionStatus::Committed,
        simulated: false,
        reserved: [0u8; 5],
        policy_generation: policy_gen,
        registry_generation: RegistryGeneration(7),
        ticks_consumed: 142,
        output_bytes_written: 64,
        trap_code: 0,
        failure_stage: 0,
        input_output_fold_hash: 0xCAFE_BABE_F00D_0001 ^ ticket_id,
        lamport_timestamp: lamport,
    }
}

#[test]
fn durable_webizen_sentinel_gate_persists_syncs_and_replays_verified_receipts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let journal_path = dir.path().join("sentinel-receipts.qrcj");

    let norm = make_deontic_norm_quin(
        0xABCD_1234,
        OP_PERMIT,
        false,
        0x5555_6666_7777_8888,
        0x1111_2222_3333_4444,
        0,
        0,
    );
    let policy_quins = [norm];
    let mut ram_sink = [NQuin::default(); 8];
    let inner_gate = WebizenSentinelGate::new(
        &policy_quins,
        &mut ram_sink,
        1,
        EffectSet::PURE_COMPUTE,
        ResourceEnvelope::hot_zero_heap(10_000, 1024),
    );

    let mut gate = DurableWebizenSentinelGate::open_journal(inner_gate, &journal_path)
        .expect("open durable receipt journal");
    let r1 = sample_receipt(101, 10, 1);
    let r2 = sample_receipt(102, 11, 1);

    let audit1 = gate.commit_receipt(&r1).expect("commit durable receipt 1");
    let audit2 = gate.commit_receipt(&r2).expect("commit durable receipt 2");
    assert!(audit1[0].verify_parity() && audit1[1].verify_parity());
    assert!(audit2[0].verify_parity() && audit2[1].verify_parity());
    assert_eq!(gate.inner().persisted_receipt_quin_count(), 4);
    assert_eq!(gate.journal().unwrap().committed_count(), 2);
    let expected_head = gate.journal().unwrap().head_chain_hash();
    drop(gate);

    // Reopen existing journal and verify unbroken chain + parity + append continuation.
    let reopened_records =
        DurableReceiptJournal::replay_from_path(&journal_path).expect("replay journal");
    assert_eq!(reopened_records.len(), 2);
    assert_eq!(reopened_records[0].sequence, 0);
    assert_eq!(reopened_records[0].receipt, r1);
    assert_eq!(reopened_records[0].audit_nquins, audit1);
    assert_eq!(reopened_records[1].sequence, 1);
    assert_eq!(
        reopened_records[1].prev_chain_hash,
        reopened_records[0].record_chain_hash
    );
    assert_eq!(reopened_records[1].receipt, r2);
    assert_eq!(reopened_records[1].record_chain_hash, expected_head);

    let mut reopened = DurableReceiptJournal::open(&journal_path).expect("reopen journal");
    assert_eq!(reopened.committed_count(), 2);
    assert_eq!(reopened.head_chain_hash(), expected_head);
    let r3 = sample_receipt(103, 12, 1);
    let rec3 = reopened
        .append_receipt(&r3, &r3.to_audit_nquins())
        .expect("append third receipt after reopen");
    assert_eq!(rec3.sequence, 2);
    assert_eq!(rec3.prev_chain_hash, expected_head);
}

#[test]
fn durable_receipt_journal_fails_closed_on_fault_tamper_and_truncation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let journal_path = dir.path().join("tamper-check.qrcj");

    let policy_quins: [NQuin; 0] = [];
    let mut ram_sink = [NQuin::default(); 8];
    let inner_gate = WebizenSentinelGate::new(
        &policy_quins,
        &mut ram_sink,
        3,
        EffectSet::PURE_COMPUTE,
        ResourceEnvelope::hot_zero_heap(10_000, 1024),
    );
    let mut gate = DurableWebizenSentinelGate::open_journal(inner_gate, &journal_path)
        .expect("open journal");

    let r1 = sample_receipt(501, 20, 3);
    gate.commit_receipt(&r1).expect("commit first receipt");

    // Persistence failure must trap fail-closed with VibeTrap::ReceiptPersistenceFailed.
    gate.journal_mut()
        .unwrap()
        .set_fault_inject_write_failure(true);
    let r2 = sample_receipt(502, 21, 3);
    assert_eq!(
        gate.commit_receipt(&r2),
        Err(VibeTrap::ReceiptPersistenceFailed)
    );
    assert_eq!(gate.journal().unwrap().committed_count(), 1);
    drop(gate);

    // Flipping a single bit inside the persisted NQuin48 / payload region must fail closed.
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&journal_path)
            .unwrap();
        f.seek(SeekFrom::Start(8 + 24)).unwrap();
        f.write_all(&[0xFF]).unwrap();
        f.sync_all().unwrap();
    }
    assert!(matches!(
        DurableReceiptJournal::open(&journal_path),
        Err(ReceiptJournalError::ChainHashMismatch { sequence: 0 })
    ));

    // Torn trailing bytes must fail closed with TruncatedRecord.
    let truncated_path = dir.path().join("truncated.qrcj");
    {
        let mut j = DurableReceiptJournal::open(&truncated_path).unwrap();
        j.append_receipt(&r1, &r1.to_audit_nquins()).unwrap();
    }
    {
        let mut f = OpenOptions::new()
            .append(true)
            .open(&truncated_path)
            .unwrap();
        f.write_all(&[0xAA; 17]).unwrap();
        f.sync_all().unwrap();
    }
    assert!(matches!(
        DurableReceiptJournal::open(&truncated_path),
        Err(ReceiptJournalError::TruncatedRecord { trailing_bytes: 17 })
    ));
    assert_eq!(RECEIPT_JOURNAL_RECORD_BYTES, 200);
}

#[test]
fn scoped_durable_native_runtime_flushes_real_extension_receipt_to_journal_before_ui_publish() {
    let dir = tempfile::tempdir().expect("tempdir");
    let journal_path = dir.path().join("native-runtime-receipts.qrcj");
    let mut snapshot = PoetSnapshot::from_daemon();
    let ctx = CallExecutionContext {
        actor_did_hash: 17,
        context_world_hash: 23,
        lamport_timestamp: 5,
        mode: ExecutionMode::GovernedApplication,
    };
    let provider = q_hash_str("https://qualiadb.org/ext/etalon/mechanics");
    let norms = [make_deontic_norm_quin(
        ctx.actor_did_hash,
        OP_PERMIT,
        false,
        provider,
        provider,
        ctx.context_world_hash,
        1000,
    )];
    let mut receipt_sink = [NQuin::default(); 2];
    let gate = WebizenSentinelGate::new(
        &norms,
        &mut receipt_sink,
        1,
        EffectSet::PURE_COMPUTE,
        ResourceEnvelope::hot_zero_heap(100_000, 4096),
    );
    let (tx, mut ui) = ui_channel(1, || {}).unwrap();
    let mut rt = scoped_durable_native_runtime(
        &mut snapshot,
        &[],
        gate,
        &journal_path,
        ExecutionLimits::default(),
        tx,
    )
    .expect("construct durable native runtime");

    let program = rt
        .prepare("mech.kinematics.kinetic_energy(2.0, [3.0, 4.0, 0.0]);")
        .unwrap();
    rt.execute(program, ctx).unwrap();

    let mut published = false;
    ui.drain(1, |delivery| {
        assert!(matches!(delivery.value, vibe::Value::F64(v) if v == 25.0));
        assert_eq!(delivery.receipts.len(), 1);
        published = true;
    });
    assert!(published);

    let (_host, durable_gate) = rt.into_services();
    assert_eq!(durable_gate.inner().persisted_receipt_quin_count(), 2);
    drop(durable_gate);

    let replayed = DurableReceiptJournal::replay_from_path(&journal_path)
        .expect("replay durable runtime receipt journal");
    assert_eq!(replayed.len(), 1);
    assert_eq!(replayed[0].receipt.actor_did_hash, ctx.actor_did_hash);
    assert!(
        replayed[0].audit_nquins[0].verify_parity()
            && replayed[0].audit_nquins[1].verify_parity()
    );
}
