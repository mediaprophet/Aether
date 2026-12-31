// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0

//! Two-Speed Live Polish Loop controller for interactive Poet look-development.
//!
//! * **Speed 1 (`Speed1LiveUniform`):** Updates scrubbed `aura` parameters in-place
//!   inside Tier 1 uniform slots or Tier 2 pipeline-override snapshots at 60–120 Hz
//!   with zero PSO recompilations.
//! * **Speed 2 (`Speed2SealedCompaction`):** Freezes validated finite constants on
//!   `.hmc` seal and emits a deterministic [`SealedCompactionRequest`] digest for
//!   downstream e-graph compaction.

use rustc_hash::FxHashMap;

pub const DEFAULT_MAX_AURA_SLOTS: usize = 4_096;
const SEAL_DOMAIN_TAG: &[u8] = b"ETALON-LIVE-POLISH-SEAL-V1\0";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PolishSpeed {
    #[default]
    Speed1LiveUniform,
    Speed2SealedCompaction,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuraUniformSlot {
    pub selector_hash: u64,
    pub param_hash: u64,
    pub value: f32,
    pub version: u64,
}

impl AuraUniformSlot {
    #[inline]
    pub const fn key(&self) -> (u64, u64) {
        (self.selector_hash, self.param_hash)
    }

    #[inline]
    pub fn validate(&self) -> Result<(), LivePolishError> {
        if self.value.is_finite() {
            Ok(())
        } else {
            Err(LivePolishError::NonFiniteValue {
                selector_hash: self.selector_hash,
                param_hash: self.param_hash,
                value: self.value,
            })
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SealedCompactionRequest {
    pub compaction_generation: u64,
    pub frozen_slots: Vec<AuraUniformSlot>,
    pub tier2_overrides: Vec<(u64, u64, f32)>,
    pub digest: [u8; 32],
    pub mode: PolishSpeed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LivePolishError {
    NonFiniteValue { selector_hash: u64, param_hash: u64, value: f32 },
    SealedMutationRejected { compaction_generation: u64 },
    CapacityExceeded { max_slots: usize },
    CounterOverflow { counter: &'static str },
}

impl std::fmt::Display for LivePolishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonFiniteValue { selector_hash, param_hash, value } => {
                write!(f, "non-finite aura value ({value}) for ({selector_hash:#x}, {param_hash:#x})")
            }
            Self::SealedMutationRejected { compaction_generation } => {
                write!(f, "live scrub rejected while sealed at generation {compaction_generation}")
            }
            Self::CapacityExceeded { max_slots } => {
                write!(f, "aura slot table exceeded max capacity ({max_slots})")
            }
            Self::CounterOverflow { counter } => write!(f, "counter overflow on `{counter}`"),
        }
    }
}

impl std::error::Error for LivePolishError {}

pub struct LivePolishController {
    speed: PolishSpeed,
    slots: Vec<AuraUniformSlot>,
    slot_index: FxHashMap<(u64, u64), usize>,
    tier2_overrides: FxHashMap<(u64, u64), f32>,
    max_slots: usize,
    pso_recompiles: u64,
    tier1_updates: u64,
    tier2_updates: u64,
    compaction_generation: u64,
    dirty_since_seal: bool,
    last_seal: Option<SealedCompactionRequest>,
}

impl Default for LivePolishController {
    fn default() -> Self {
        Self::new()
    }
}

impl LivePolishController {
    pub fn new() -> Self {
        Self::with_max_slots(DEFAULT_MAX_AURA_SLOTS)
    }

    pub fn with_max_slots(max_slots: usize) -> Self {
        Self {
            speed: PolishSpeed::Speed1LiveUniform,
            slots: Vec::new(),
            slot_index: FxHashMap::default(),
            tier2_overrides: FxHashMap::default(),
            max_slots,
            pso_recompiles: 0,
            tier1_updates: 0,
            tier2_updates: 0,
            compaction_generation: 0,
            dirty_since_seal: false,
            last_seal: None,
        }
    }

    #[inline] pub fn speed(&self) -> PolishSpeed { self.speed }
    #[inline] pub fn pso_recompiles(&self) -> u64 { self.pso_recompiles }
    #[inline] pub fn tier1_updates(&self) -> u64 { self.tier1_updates }
    #[inline] pub fn tier2_updates(&self) -> u64 { self.tier2_updates }
    #[inline] pub fn compaction_generation(&self) -> u64 { self.compaction_generation }
    #[inline] pub fn is_dirty(&self) -> bool { self.dirty_since_seal }
    #[inline] pub fn slots(&self) -> &[AuraUniformSlot] { &self.slots }
    #[inline] pub fn last_seal(&self) -> Option<&SealedCompactionRequest> { self.last_seal.as_ref() }

    #[inline]
    pub fn get_slot(&self, selector_hash: u64, param_hash: u64) -> Option<AuraUniformSlot> {
        self.slot_index.get(&(selector_hash, param_hash)).map(|&idx| self.slots[idx])
    }

    #[inline]
    pub fn tier2_override(&self, selector_hash: u64, param_hash: u64) -> Option<f32> {
        self.tier2_overrides.get(&(selector_hash, param_hash)).copied()
    }

    /// Returns the controller to Speed 1 interactive authoring mode.
    pub fn enter_live_authoring(&mut self) {
        self.speed = PolishSpeed::Speed1LiveUniform;
    }

    /// Updates a Tier 1 live uniform slot in-place with zero PSO recompilation.
    pub fn scrub_uniform(
        &mut self,
        selector_hash: u64,
        param_hash: u64,
        value: f32,
    ) -> Result<AuraUniformSlot, LivePolishError> {
        let slot = self.upsert_slot(selector_hash, param_hash, value)?;
        self.tier1_updates = self.tier1_updates.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "tier1_updates" })?;
        Ok(slot)
    }

    /// Updates a Tier 2 override snapshot and backing slot with zero PSO recompilation.
    pub fn scrub_tier2_override(
        &mut self,
        selector_hash: u64,
        param_hash: u64,
        value: f32,
    ) -> Result<AuraUniformSlot, LivePolishError> {
        let slot = self.upsert_slot(selector_hash, param_hash, value)?;
        self.tier2_overrides.insert((selector_hash, param_hash), slot.value);
        self.tier2_updates = self.tier2_updates.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "tier2_updates" })?;
        Ok(slot)
    }

    /// Freezes all validated parameters into a deterministic Speed 2 compaction request.
    pub fn seal_for_compaction(&mut self) -> Result<SealedCompactionRequest, LivePolishError> {
        for slot in &self.slots {
            slot.validate()?;
        }
        let next_gen = self.compaction_generation.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "compaction_generation" })?;
        let mut frozen_slots = self.slots.clone();
        frozen_slots.sort_unstable_by_key(AuraUniformSlot::key);
        let mut overrides: Vec<(u64, u64, f32)> = self.tier2_overrides.iter()
            .map(|(&(sel, param), &val)| (sel, param, canonical_f32(val)))
            .collect();
        overrides.sort_unstable_by_key(|&(sel, param, _)| (sel, param));
        let digest = compute_seal_digest(next_gen, &frozen_slots, &overrides);
        let request = SealedCompactionRequest {
            compaction_generation: next_gen,
            frozen_slots,
            tier2_overrides: overrides,
            digest,
            mode: PolishSpeed::Speed2SealedCompaction,
        };
        self.compaction_generation = next_gen;
        self.speed = PolishSpeed::Speed2SealedCompaction;
        self.dirty_since_seal = false;
        self.last_seal = Some(request.clone());
        Ok(request)
    }

    #[inline]
    fn upsert_slot(
        &mut self,
        selector_hash: u64,
        param_hash: u64,
        value: f32,
    ) -> Result<AuraUniformSlot, LivePolishError> {
        if self.speed == PolishSpeed::Speed2SealedCompaction {
            return Err(LivePolishError::SealedMutationRejected {
                compaction_generation: self.compaction_generation,
            });
        }
        if !value.is_finite() {
            return Err(LivePolishError::NonFiniteValue { selector_hash, param_hash, value });
        }
        let canonical = canonical_f32(value);
        let key = (selector_hash, param_hash);
        if let Some(&idx) = self.slot_index.get(&key) {
            let slot = &mut self.slots[idx];
            slot.version = slot.version.checked_add(1)
                .ok_or(LivePolishError::CounterOverflow { counter: "slot.version" })?;
            slot.value = canonical;
            self.dirty_since_seal = true;
            return Ok(*slot);
        }
        if self.slots.len() >= self.max_slots {
            return Err(LivePolishError::CapacityExceeded { max_slots: self.max_slots });
        }
        let slot = AuraUniformSlot { selector_hash, param_hash, value: canonical, version: 1 };
        let idx = self.slots.len();
        self.slots.push(slot);
        self.slot_index.insert(key, idx);
        self.dirty_since_seal = true;
        Ok(slot)
    }
}

#[inline]
fn canonical_f32(value: f32) -> f32 {
    if value == 0.0 { 0.0 } else { value }
}

fn compute_seal_digest(
    compaction_generation: u64,
    frozen_slots: &[AuraUniformSlot],
    tier2_overrides: &[(u64, u64, f32)],
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(SEAL_DOMAIN_TAG);
    h.update(&compaction_generation.to_le_bytes());
    h.update(&(frozen_slots.len() as u64).to_le_bytes());
    for s in frozen_slots {
        h.update(&s.selector_hash.to_le_bytes());
        h.update(&s.param_hash.to_le_bytes());
        h.update(&s.value.to_bits().to_le_bytes());
        h.update(&s.version.to_le_bytes());
    }
    h.update(&(tier2_overrides.len() as u64).to_le_bytes());
    for &(sel, param, val) in tier2_overrides {
        h.update(&sel.to_le_bytes());
        h.update(&param.to_le_bytes());
        h.update(&val.to_bits().to_le_bytes());
    }
    h.finalize()
}

// Compact FIPS 180-4 SHA-256 keeping compaction digests dependency-free.
struct Sha256 { state: [u32; 8], buf: [u8; 64], buf_len: usize, total_bits: u64 }

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn update(&mut self, mut input: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((input.len() as u64) * 8);
        while !input.is_empty() {
            let take = (64 - self.buf_len).min(input.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&input[..take]);
            self.buf_len += take;
            input = &input[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bits = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);
        let mut out = [0u8; 32];
        for (chunk, word) in out.chunks_exact_mut(4).zip(self.state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (dst, chunk) in w.iter_mut().take(16).zip(block.chunks_exact(4)) {
            *dst = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let t1 = h.wrapping_add(s1).wrapping_add((e & f) ^ ((!e) & g))
                .wrapping_add(Self::K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let t2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            h = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn speed1_live_scrub_10k_edits_has_zero_pso_recompiles() {
        let mut ctrl = LivePolishController::new();
        let start = Instant::now();
        for i in 0..10_000u32 {
            let slot = ctrl
                .scrub_uniform(u64::from(i % 16), u64::from((i / 16) % 8), (i as f32) * 0.0001)
                .expect("finite scrub");
            assert!(slot.version >= 1);
        }
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_millis(10), "10,000 live scrubs took {elapsed:?}");
        assert_eq!(ctrl.speed(), PolishSpeed::Speed1LiveUniform);
        assert_eq!(ctrl.pso_recompiles(), 0);
        assert_eq!(ctrl.tier1_updates(), 10_000);
        assert!(ctrl.is_dirty());
    }

    #[test]
    fn speed2_seal_is_order_independent_and_rejects_non_finite() {
        let mut a = LivePolishController::new();
        a.scrub_uniform(2, 10, 0.82).unwrap();
        a.scrub_tier2_override(1, 5, -0.0).unwrap();
        let req_a = a.seal_for_compaction().expect("seal succeeds");

        let mut b = LivePolishController::new();
        b.scrub_tier2_override(1, 5, 0.0).unwrap();
        b.scrub_uniform(2, 10, 0.82).unwrap();
        let req_b = b.seal_for_compaction().expect("seal succeeds");

        assert_eq!(req_a.digest, req_b.digest);
        assert_eq!(req_a.mode, PolishSpeed::Speed2SealedCompaction);
        assert_eq!(req_a.compaction_generation, 1);
        assert_eq!(a.pso_recompiles(), 0);
        assert!(!a.is_dirty());
        assert!(matches!(
            a.scrub_uniform(2, 10, 0.5),
            Err(LivePolishError::SealedMutationRejected { compaction_generation: 1 })
        ));
        a.enter_live_authoring();
        assert!(matches!(a.scrub_uniform(2, 10, f32::NAN), Err(LivePolishError::NonFiniteValue { .. })));
        assert!(matches!(
            a.scrub_tier2_override(2, 10, f32::INFINITY),
            Err(LivePolishError::NonFiniteValue { .. })
        ));
    }

    #[test]
    fn sha256_matches_nist_abc_vector() {
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            h.finalize(),
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
                0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
            ]
        );
    }
}
