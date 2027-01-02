// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0

//! Durable file-backed receipt journal sink for [`WebizenSentinelGate`] and
//! [`SentinelPolicyGate`], closing the RAM-only receipt slice limitation on the
//! Aether native host boundary.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use qualia_poet_host::vibe_sentinel::WebizenSentinelGate;
use vibescript_abi::{
    AdmissionRequest, AdmissionTicket, CompletionStatus, ExecutionMode, ExecutionReceiptHeader,
    NQuin48, RegistryGeneration, SentinelPolicyGate, StableFuncId, VibeOpCode, VibeTrap,
};

/// 8-byte file magic header for Qualia Receipt Journal v1 (`"QRCJ\0\x01\0\0"`).
pub const RECEIPT_JOURNAL_MAGIC_V1: [u8; 8] = *b"QRCJ\0\x01\0\0";
/// Fixed byte width of each framed journal record (`200` bytes).
pub const RECEIPT_JOURNAL_RECORD_BYTES: usize = 200;
/// Genesis hash seed anchoring record sequence `0`.
pub const RECEIPT_JOURNAL_GENESIS_HASH: u64 = 0x9E37_79B9_7F4A_7C15;

/// Fail-closed errors returned when opening, verifying, or appending to [`DurableReceiptJournal`].
#[derive(Debug)]
pub enum ReceiptJournalError {
    Io(std::io::Error),
    InvalidHeader,
    TruncatedRecord { trailing_bytes: u64 },
    SequenceMismatch { expected: u64, found: u64 },
    ChainHashMismatch { sequence: u64 },
    InvalidEnumTag { sequence: u64, field: &'static str, raw: u8 },
    InvalidNQuinParity { sequence: u64, lane: usize },
    AuditNQuinMismatch { sequence: u64 },
    FaultInjected,
}

impl fmt::Display for ReceiptJournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "receipt journal I/O error: {e}"),
            Self::InvalidHeader => write!(f, "invalid receipt journal magic header"),
            Self::TruncatedRecord { trailing_bytes } => {
                write!(f, "truncated receipt journal trailing bytes: {trailing_bytes}")
            }
            Self::SequenceMismatch { expected, found } => {
                write!(f, "receipt sequence mismatch: expected {expected}, found {found}")
            }
            Self::ChainHashMismatch { sequence } => {
                write!(f, "receipt chain hash mismatch at sequence {sequence}")
            }
            Self::InvalidEnumTag { sequence, field, raw } => {
                write!(f, "invalid {field} tag {raw} at sequence {sequence}")
            }
            Self::InvalidNQuinParity { sequence, lane } => {
                write!(f, "NQuin48 parity check failed at sequence {sequence} lane {lane}")
            }
            Self::AuditNQuinMismatch { sequence } => {
                write!(f, "stored audit NQuin48 pair does not match receipt header at {sequence}")
            }
            Self::FaultInjected => write!(f, "simulated receipt persistence failure"),
        }
    }
}

impl std::error::Error for ReceiptJournalError {}
impl From<std::io::Error> for ReceiptJournalError {
    fn from(value: std::io::Error) -> Self { Self::Io(value) }
}

/// Verified durable receipt journal record replayed from or committed to disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalReceiptRecord {
    pub sequence: u64,
    pub prev_chain_hash: u64,
    pub receipt: ExecutionReceiptHeader,
    pub audit_nquins: [NQuin48; 2],
    pub record_chain_hash: u64,
}

/// Append-only, `sync_data()`-acknowledged file-backed journal for governed
/// [`ExecutionReceiptHeader`] and parity-verified [`NQuin48`] audit pairs.
pub struct DurableReceiptJournal {
    path: PathBuf,
    file: File,
    next_sequence: u64,
    head_chain_hash: u64,
    fault_inject_write_failure: bool,
}

impl DurableReceiptJournal {
    /// Opens or initializes a durable receipt journal at `path`, replaying and
    /// cryptographically/parity-verifying every existing record fail-closed.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ReceiptJournalError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let len = file.metadata()?.len();
        if len == 0 {
            file.write_all(&RECEIPT_JOURNAL_MAGIC_V1)?;
            file.sync_all()?;
            return Ok(Self {
                path,
                file,
                next_sequence: 0,
                head_chain_hash: RECEIPT_JOURNAL_GENESIS_HASH,
                fault_inject_write_failure: false,
            });
        }
        let records = read_and_verify_all(&mut file)?;
        let next_sequence = records.len() as u64;
        let head_chain_hash = records
            .last()
            .map(|r| r.record_chain_hash)
            .unwrap_or(RECEIPT_JOURNAL_GENESIS_HASH);
        file.seek(SeekFrom::End(0))?;
        Ok(Self {
            path,
            file,
            next_sequence,
            head_chain_hash,
            fault_inject_write_failure: false,
        })
    }

    /// Reads and verifies all committed receipt records from `path` without mutating it.
    pub fn replay_from_path(
        path: impl AsRef<Path>,
    ) -> Result<Vec<JournalReceiptRecord>, ReceiptJournalError> {
        let mut file = File::open(path)?;
        read_and_verify_all(&mut file)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub const fn committed_count(&self) -> u64 {
        self.next_sequence
    }

    pub const fn head_chain_hash(&self) -> u64 {
        self.head_chain_hash
    }

    /// Enables or clears deterministic persistence-failure injection for fail-closed trap tests.
    pub fn set_fault_inject_write_failure(&mut self, fail: bool) {
        self.fault_inject_write_failure = fail;
    }

    /// Appends and `sync_data()`-flushes a receipt and its two `NQuin48` audit records.
    pub fn append_receipt(
        &mut self,
        receipt: &ExecutionReceiptHeader,
        audit_nquins: &[NQuin48; 2],
    ) -> Result<JournalReceiptRecord, ReceiptJournalError> {
        if self.fault_inject_write_failure {
            return Err(ReceiptJournalError::FaultInjected);
        }
        let seq = self.next_sequence;
        if !audit_nquins[0].verify_parity() {
            return Err(ReceiptJournalError::InvalidNQuinParity {
                sequence: seq,
                lane: 0,
            });
        }
        if !audit_nquins[1].verify_parity() {
            return Err(ReceiptJournalError::InvalidNQuinParity {
                sequence: seq,
                lane: 1,
            });
        }
        if receipt.to_audit_nquins() != *audit_nquins {
            return Err(ReceiptJournalError::AuditNQuinMismatch { sequence: seq });
        }

        let prev_chain_hash = self.head_chain_hash;
        let (buf, record_chain_hash) = encode_record(seq, prev_chain_hash, receipt, audit_nquins);
        self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(&buf)?;
        self.file.sync_data()?;

        self.next_sequence = seq + 1;
        self.head_chain_hash = record_chain_hash;
        Ok(JournalReceiptRecord {
            sequence: seq,
            prev_chain_hash,
            receipt: *receipt,
            audit_nquins: *audit_nquins,
            record_chain_hash,
        })
    }
}

/// Sentinel policy gate wrapper pairing any inner [`SentinelPolicyGate`] (including
/// [`WebizenSentinelGate`]) with an optional file-backed [`DurableReceiptJournal`] sink.
pub struct JournalledSentinelGate<G> {
    inner: G,
    journal: Option<DurableReceiptJournal>,
}

/// Concrete [`WebizenSentinelGate`] equipped with an optional durable file-backed receipt sink.
pub type DurableWebizenSentinelGate<'policy> =
    JournalledSentinelGate<WebizenSentinelGate<'policy>>;

impl<G> JournalledSentinelGate<G> {
    /// Wraps `inner` with an active file-backed [`DurableReceiptJournal`].
    pub const fn with_journal(inner: G, journal: DurableReceiptJournal) -> Self {
        Self { inner, journal: Some(journal) }
    }

    /// Opens or creates a [`DurableReceiptJournal`] at `journal_path` and pairs it with `inner`.
    pub fn open_journal(inner: G, journal_path: impl AsRef<Path>) -> Result<Self, ReceiptJournalError> {
        Ok(Self::with_journal(inner, DurableReceiptJournal::open(journal_path)?))
    }

    /// Wraps `inner` without a file-backed journal (explicit RAM-only mode).
    pub const fn ram_only(inner: G) -> Self {
        Self { inner, journal: None }
    }

    pub const fn inner(&self) -> &G { &self.inner }
    pub fn inner_mut(&mut self) -> &mut G { &mut self.inner }
    pub const fn journal(&self) -> Option<&DurableReceiptJournal> { self.journal.as_ref() }
    pub fn journal_mut(&mut self) -> Option<&mut DurableReceiptJournal> { self.journal.as_mut() }
    pub fn into_parts(self) -> (G, Option<DurableReceiptJournal>) { (self.inner, self.journal) }
}

impl<G: SentinelPolicyGate> SentinelPolicyGate for JournalledSentinelGate<G> {
    fn is_controller_alive(&self) -> bool {
        self.inner.is_controller_alive()
    }

    fn current_policy_generation(&self) -> u64 {
        self.inner.current_policy_generation()
    }

    fn admit_call(&mut self, request: &AdmissionRequest) -> Result<AdmissionTicket, VibeTrap> {
        self.inner.admit_call(request)
    }

    fn validate_post_execution(
        &mut self,
        ticket: &AdmissionTicket,
        opcode: VibeOpCode,
        ticks_consumed: u64,
        output_bytes_written: usize,
        output_digest: u64,
    ) -> Result<(), VibeTrap> {
        self.inner.validate_post_execution(
            ticket,
            opcode,
            ticks_consumed,
            output_bytes_written,
            output_digest,
        )
    }

    fn commit_receipt(
        &mut self,
        receipt: &ExecutionReceiptHeader,
    ) -> Result<[NQuin48; 2], VibeTrap> {
        let audit = self.inner.commit_receipt(receipt)?;
        if let Some(journal) = &mut self.journal {
            journal
                .append_receipt(receipt, &audit)
                .map_err(|_| VibeTrap::ReceiptPersistenceFailed)?;
        }
        Ok(audit)
    }
}

fn chain_fold_digest(prev_chain_hash: u64, payload_192: &[u8]) -> u64 {
    let mut acc = prev_chain_hash ^ 0xCBF2_9CE4_8422_2325;
    for &b in payload_192 {
        acc ^= b as u64;
        acc = acc.wrapping_mul(0x0000_0100_0000_01B3);
    }
    // SplitMix64 finalizer for full avalanche across all 64 bits.
    acc ^= acc >> 30;
    acc = acc.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    acc ^= acc >> 27;
    acc = acc.wrapping_mul(0x94D0_49BB_1331_11EB);
    acc ^ (acc >> 31)
}

fn encode_record(
    sequence: u64,
    prev_chain_hash: u64,
    receipt: &ExecutionReceiptHeader,
    audit_nquins: &[NQuin48; 2],
) -> ([u8; RECEIPT_JOURNAL_RECORD_BYTES], u64) {
    let mut buf = [0u8; RECEIPT_JOURNAL_RECORD_BYTES];
    buf[0..8].copy_from_slice(&sequence.to_le_bytes());
    buf[8..16].copy_from_slice(&prev_chain_hash.to_le_bytes());
    buf[16..24].copy_from_slice(&receipt.ticket_id.to_le_bytes());
    buf[24..32].copy_from_slice(&receipt.actor_did_hash.to_le_bytes());
    buf[32..40].copy_from_slice(&receipt.provider_iri_hash.to_le_bytes());
    buf[40..48].copy_from_slice(&receipt.func_iri_hash.to_le_bytes());
    buf[48..56].copy_from_slice(&receipt.policy_generation.to_le_bytes());
    buf[56..64].copy_from_slice(&receipt.input_output_fold_hash.to_le_bytes());
    buf[64..72].copy_from_slice(&receipt.lamport_timestamp.to_le_bytes());
    buf[72..76].copy_from_slice(&receipt.registry_generation.0.to_le_bytes());
    buf[76..80].copy_from_slice(&receipt.ticks_consumed.to_le_bytes());
    buf[80..84].copy_from_slice(&receipt.output_bytes_written.to_le_bytes());
    buf[84..86].copy_from_slice(&receipt.stable_id.sub_namespace_id.to_le_bytes());
    buf[86..88].copy_from_slice(&receipt.stable_id.func_id.to_le_bytes());
    buf[88..90].copy_from_slice(&receipt.trap_code.to_le_bytes());
    buf[90..92].copy_from_slice(&receipt.failure_stage.to_le_bytes());
    buf[92] = receipt.mode as u8;
    buf[93] = receipt.status as u8;
    buf[94] = u8::from(receipt.simulated);
    buf[95] = 0;

    for (q_idx, quin) in audit_nquins.iter().enumerate() {
        let base = 96 + q_idx * 48;
        for (lane_idx, lane) in quin.0.iter().enumerate() {
            let off = base + lane_idx * 8;
            buf[off..off + 8].copy_from_slice(&lane.to_le_bytes());
        }
    }

    let chain_hash = chain_fold_digest(prev_chain_hash, &buf[..192]);
    buf[192..200].copy_from_slice(&chain_hash.to_le_bytes());
    (buf, chain_hash)
}

fn read_and_verify_all(file: &mut File) -> Result<Vec<JournalReceiptRecord>, ReceiptJournalError> {
    file.seek(SeekFrom::Start(0))?;
    let total_len = file.metadata()?.len();
    if total_len < RECEIPT_JOURNAL_MAGIC_V1.len() as u64 {
        return Err(ReceiptJournalError::InvalidHeader);
    }
    let mut header = [0u8; 8];
    file.read_exact(&mut header)?;
    if header != RECEIPT_JOURNAL_MAGIC_V1 {
        return Err(ReceiptJournalError::InvalidHeader);
    }
    let body_len = total_len - 8;
    if body_len % (RECEIPT_JOURNAL_RECORD_BYTES as u64) != 0 {
        return Err(ReceiptJournalError::TruncatedRecord {
            trailing_bytes: body_len % (RECEIPT_JOURNAL_RECORD_BYTES as u64),
        });
    }
    let count = (body_len / (RECEIPT_JOURNAL_RECORD_BYTES as u64)) as usize;
    let mut out = Vec::with_capacity(count);
    let mut expected_prev = RECEIPT_JOURNAL_GENESIS_HASH;

    for idx in 0..count {
        let expected_seq = idx as u64;
        let mut buf = [0u8; RECEIPT_JOURNAL_RECORD_BYTES];
        file.read_exact(&mut buf)?;

        let seq = u64::from_le_bytes(buf[0..8].try_into().unwrap());
        if seq != expected_seq {
            return Err(ReceiptJournalError::SequenceMismatch {
                expected: expected_seq,
                found: seq,
            });
        }
        let prev_hash = u64::from_le_bytes(buf[8..16].try_into().unwrap());
        if prev_hash != expected_prev {
            return Err(ReceiptJournalError::ChainHashMismatch { sequence: seq });
        }
        let stored_hash = u64::from_le_bytes(buf[192..200].try_into().unwrap());
        let computed_hash = chain_fold_digest(prev_hash, &buf[..192]);
        if stored_hash != computed_hash {
            return Err(ReceiptJournalError::ChainHashMismatch { sequence: seq });
        }

        let mode = decode_mode(seq, buf[92])?;
        let status = decode_status(seq, buf[93])?;
        let simulated = match buf[94] {
            0 => false,
            1 => true,
            raw => {
                return Err(ReceiptJournalError::InvalidEnumTag {
                    sequence: seq,
                    field: "simulated",
                    raw,
                });
            }
        };

        let receipt = ExecutionReceiptHeader {
            ticket_id: u64::from_le_bytes(buf[16..24].try_into().unwrap()),
            actor_did_hash: u64::from_le_bytes(buf[24..32].try_into().unwrap()),
            provider_iri_hash: u64::from_le_bytes(buf[32..40].try_into().unwrap()),
            func_iri_hash: u64::from_le_bytes(buf[40..48].try_into().unwrap()),
            stable_id: StableFuncId::new(
                u16::from_le_bytes(buf[84..86].try_into().unwrap()),
                u16::from_le_bytes(buf[86..88].try_into().unwrap()),
            ),
            mode,
            status,
            simulated,
            reserved: [0u8; 5],
            policy_generation: u64::from_le_bytes(buf[48..56].try_into().unwrap()),
            registry_generation: RegistryGeneration(u32::from_le_bytes(
                buf[72..76].try_into().unwrap(),
            )),
            ticks_consumed: u32::from_le_bytes(buf[76..80].try_into().unwrap()),
            output_bytes_written: u32::from_le_bytes(buf[80..84].try_into().unwrap()),
            trap_code: u16::from_le_bytes(buf[88..90].try_into().unwrap()),
            failure_stage: u16::from_le_bytes(buf[90..92].try_into().unwrap()),
            input_output_fold_hash: u64::from_le_bytes(buf[56..64].try_into().unwrap()),
            lamport_timestamp: u64::from_le_bytes(buf[64..72].try_into().unwrap()),
        };

        let mut audit_nquins = [NQuin48([0; 6]); 2];
        for (q_idx, quin) in audit_nquins.iter_mut().enumerate() {
            let base = 96 + q_idx * 48;
            for (lane_idx, lane) in quin.0.iter_mut().enumerate() {
                let off = base + lane_idx * 8;
                *lane = u64::from_le_bytes(buf[off..off + 8].try_into().unwrap());
            }
            if !quin.verify_parity() {
                return Err(ReceiptJournalError::InvalidNQuinParity {
                    sequence: seq,
                    lane: q_idx,
                });
            }
        }
        if receipt.to_audit_nquins() != audit_nquins {
            return Err(ReceiptJournalError::AuditNQuinMismatch { sequence: seq });
        }

        expected_prev = stored_hash;
        out.push(JournalReceiptRecord {
            sequence: seq,
            prev_chain_hash: prev_hash,
            receipt,
            audit_nquins,
            record_chain_hash: stored_hash,
        });
    }

    Ok(out)
}

fn decode_mode(sequence: u64, raw: u8) -> Result<ExecutionMode, ReceiptJournalError> {
    match raw {
        x if x == ExecutionMode::GovernedApplication as u8 => Ok(ExecutionMode::GovernedApplication),
        x if x == ExecutionMode::SimulatedGovernanceTest as u8 => {
            Ok(ExecutionMode::SimulatedGovernanceTest)
        }
        x if x == ExecutionMode::StandaloneDeveloper as u8 => Ok(ExecutionMode::StandaloneDeveloper),
        _ => Err(ReceiptJournalError::InvalidEnumTag {
            sequence,
            field: "mode",
            raw,
        }),
    }
}

fn decode_status(sequence: u64, raw: u8) -> Result<CompletionStatus, ReceiptJournalError> {
    match raw {
        1 => Ok(CompletionStatus::Committed),
        2 => Ok(CompletionStatus::SimulatedCommitted),
        3 => Ok(CompletionStatus::StandaloneCompleted),
        4 => Ok(CompletionStatus::AbortedPolicyDenied),
        5 => Ok(CompletionStatus::AbortedValidationFailed),
        6 => Ok(CompletionStatus::AbortedReceiptFailed),
        7 => Ok(CompletionStatus::TrappedExecution),
        _ => Err(ReceiptJournalError::InvalidEnumTag {
            sequence,
            field: "status",
            raw,
        }),
    }
}
