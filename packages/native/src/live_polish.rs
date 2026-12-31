// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0

//! Two-Speed Live Polish Loop controller for interactive Poet look-development.
//!
//! * **Speed 1 (`Speed1LiveUniform`):** Dispatches scrubbed `aura` parameters into
//!   Tier 1 dynamic uniform slots or Tier 2 override snapshots in-place without
//!   triggering Tier 4 pipeline recompilations.
//! * **Speed 2 (`Speed2SealedCompaction`):** Freezes validated finite constants on
//!   `.hmc` seal and emits a content-addressed [`SealedCompactionRequest`] digest
//!   over the frozen constant state (excluding edit `version` and
//!   `compaction_generation` so identical constant states share one cache key).

use rustc_hash::FxHashMap;

pub const DEFAULT_MAX_AURA_SLOTS: usize = 4_096;
const SEAL_DOMAIN_TAG: &[u8] = b"ETALON-LIVE-POLISH-SEAL-V2\0";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PolishSpeed { #[default] Speed1LiveUniform, Speed2SealedCompaction }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpecializationTier { Tier1DynamicUniform, Tier2OverrideConst, Tier4StructuralRebuild }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PolishDispatchEvent { pub tier: SpecializationTier, pub selector_hash: u64, pub param_hash: u64 }

/// Hook invoked on tier dispatch; returns `Ok(true)` if a PSO recompilation occurred.
pub type PolishDispatchHook = Box<dyn FnMut(PolishDispatchEvent) -> Result<bool, LivePolishError>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuraUniformSlot { pub selector_hash: u64, pub param_hash: u64, pub value: f32, pub version: u64 }

impl AuraUniformSlot {
    #[inline] pub const fn key(&self) -> (u64, u64) { (self.selector_hash, self.param_hash) }
    #[inline]
    pub fn validate(&self) -> Result<(), LivePolishError> {
        if self.value.is_finite() { Ok(()) } else {
            Err(LivePolishError::NonFiniteValue { selector_hash: self.selector_hash, param_hash: self.param_hash, value: self.value })
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SealedCompactionRequest {
    pub compaction_generation: u64,
    pub frozen_slots: Vec<AuraUniformSlot>,
    pub tier2_overrides: Vec<(u64, u64, f32)>,
    /// Content-addressed SHA-256 digest of frozen constant values only.
    pub digest: [u8; 32],
    pub mode: PolishSpeed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LivePolishError {
    NonFiniteValue { selector_hash: u64, param_hash: u64, value: f32 },
    SealedMutationRejected { compaction_generation: u64 },
    CapacityExceeded { max_slots: usize },
    CounterOverflow { counter: &'static str },
    DispatchFailed { tier: SpecializationTier, reason: String },
}

impl std::fmt::Display for LivePolishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonFiniteValue { selector_hash, param_hash, value } => {
                write!(f, "non-finite aura value ({value}) for ({selector_hash:#x}, {param_hash:#x})")
            }
            Self::SealedMutationRejected { compaction_generation } => {
                write!(f, "mutation rejected while sealed at generation {compaction_generation}")
            }
            Self::CapacityExceeded { max_slots } => write!(f, "aura slot table exceeded max capacity ({max_slots})"),
            Self::CounterOverflow { counter } => write!(f, "counter overflow on `{counter}`"),
            Self::DispatchFailed { tier, reason } => write!(f, "dispatch failed on {tier:?}: {reason}"),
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
    tier4_rebuilds: u64,
    compaction_generation: u64,
    dirty_since_seal: bool,
    last_seal: Option<SealedCompactionRequest>,
    dispatch_hook: Option<PolishDispatchHook>,
}

impl Default for LivePolishController {
    fn default() -> Self { Self::new() }
}

impl LivePolishController {
    pub fn new() -> Self { Self::with_max_slots(DEFAULT_MAX_AURA_SLOTS) }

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
            tier4_rebuilds: 0,
            compaction_generation: 0,
            dirty_since_seal: false,
            last_seal: None,
            dispatch_hook: None,
        }
    }

    pub fn with_dispatch_hook(mut self, hook: PolishDispatchHook) -> Self { self.dispatch_hook = Some(hook); self }
    pub fn set_dispatch_hook(&mut self, hook: Option<PolishDispatchHook>) { self.dispatch_hook = hook; }
    #[inline] pub fn speed(&self) -> PolishSpeed { self.speed }
    #[inline] pub fn pso_recompiles(&self) -> u64 { self.pso_recompiles }
    #[inline] pub fn tier1_updates(&self) -> u64 { self.tier1_updates }
    #[inline] pub fn tier2_updates(&self) -> u64 { self.tier2_updates }
    #[inline] pub fn tier4_rebuilds(&self) -> u64 { self.tier4_rebuilds }
    #[inline] pub fn compaction_generation(&self) -> u64 { self.compaction_generation }
    #[inline] pub fn is_dirty(&self) -> bool { self.dirty_since_seal }
    #[inline] pub fn slots(&self) -> &[AuraUniformSlot] { &self.slots }
    #[inline] pub fn last_seal(&self) -> Option<&SealedCompactionRequest> { self.last_seal.as_ref() }
    #[inline] pub fn get_slot(&self, sel: u64, param: u64) -> Option<AuraUniformSlot> {
        self.slot_index.get(&(sel, param)).map(|&idx| self.slots[idx])
    }
    #[inline] pub fn tier2_override(&self, sel: u64, param: u64) -> Option<f32> {
        self.tier2_overrides.get(&(sel, param)).copied()
    }
    pub fn enter_live_authoring(&mut self) { self.speed = PolishSpeed::Speed1LiveUniform; }

    /// Updates a Tier 1 live uniform slot in-place; checks overflows before mutating state.
    pub fn scrub_uniform(&mut self, sel: u64, param: u64, value: f32) -> Result<AuraUniformSlot, LivePolishError> {
        let next = self.tier1_updates.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "tier1_updates" })?;
        let slot = self.commit_slot(SpecializationTier::Tier1DynamicUniform, sel, param, value, false)?;
        self.tier1_updates = next;
        Ok(slot)
    }

    /// Updates a Tier 2 override snapshot and backing slot; checks overflows before mutating.
    pub fn scrub_tier2_override(&mut self, sel: u64, param: u64, value: f32) -> Result<AuraUniformSlot, LivePolishError> {
        let next = self.tier2_updates.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "tier2_updates" })?;
        let slot = self.commit_slot(SpecializationTier::Tier2OverrideConst, sel, param, value, true)?;
        self.tier2_updates = next;
        Ok(slot)
    }

    /// Dispatches a Tier 4 structural rebuild and records the resulting PSO recompilation.
    pub fn trigger_structural_rebuild(&mut self, sel: u64, param: u64) -> Result<bool, LivePolishError> {
        if self.speed == PolishSpeed::Speed2SealedCompaction {
            return Err(LivePolishError::SealedMutationRejected { compaction_generation: self.compaction_generation });
        }
        let next_t4 = self.tier4_rebuilds.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "tier4_rebuilds" })?;
        let next_pso = self.pso_recompiles.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "pso_recompiles" })?;
        let recompiled = self.invoke_dispatch(SpecializationTier::Tier4StructuralRebuild, sel, param)?;
        self.tier4_rebuilds = next_t4;
        if recompiled { self.pso_recompiles = next_pso; }
        self.dirty_since_seal = true;
        Ok(recompiled)
    }

    /// Freezes all validated constants into a deterministic Speed 2 compaction request.
    pub fn seal_for_compaction(&mut self) -> Result<SealedCompactionRequest, LivePolishError> {
        for slot in &self.slots { slot.validate()?; }
        let next_gen = self.compaction_generation.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "compaction_generation" })?;
        let mut frozen_slots = self.slots.clone();
        frozen_slots.sort_unstable_by_key(AuraUniformSlot::key);
        let mut overrides: Vec<(u64, u64, f32)> = self.tier2_overrides.iter()
            .map(|(&(sel, param), &val)| (sel, param, canonical_f32(val)))
            .collect();
        overrides.sort_unstable_by_key(|&(sel, param, _)| (sel, param));
        let digest = compute_seal_digest(&frozen_slots, &overrides);
        let request = SealedCompactionRequest {
            compaction_generation: next_gen, frozen_slots, tier2_overrides: overrides,
            digest, mode: PolishSpeed::Speed2SealedCompaction,
        };
        self.compaction_generation = next_gen;
        self.speed = PolishSpeed::Speed2SealedCompaction;
        self.dirty_since_seal = false;
        self.last_seal = Some(request.clone());
        Ok(request)
    }

    fn commit_slot(&mut self, tier: SpecializationTier, sel: u64, param: u64, value: f32, update_t2: bool) -> Result<AuraUniformSlot, LivePolishError> {
        if self.speed == PolishSpeed::Speed2SealedCompaction {
            return Err(LivePolishError::SealedMutationRejected { compaction_generation: self.compaction_generation });
        }
        if !value.is_finite() {
            return Err(LivePolishError::NonFiniteValue { selector_hash: sel, param_hash: param, value });
        }
        let key = (sel, param);
        let existing = self.slot_index.get(&key).copied();
        let next_ver = match existing {
            Some(idx) => self.slots[idx].version.checked_add(1)
                .ok_or(LivePolishError::CounterOverflow { counter: "slot.version" })?,
            None if self.slots.len() >= self.max_slots => {
                return Err(LivePolishError::CapacityExceeded { max_slots: self.max_slots });
            }
            None => 1,
        };
        let next_pso = self.pso_recompiles.checked_add(1)
            .ok_or(LivePolishError::CounterOverflow { counter: "pso_recompiles" })?;
        let recompiled = self.invoke_dispatch(tier, sel, param)?;
        let canonical = canonical_f32(value);
        let slot = match existing {
            Some(idx) => { let s = &mut self.slots[idx]; s.value = canonical; s.version = next_ver; *s }
            None => {
                let s = AuraUniformSlot { selector_hash: sel, param_hash: param, value: canonical, version: next_ver };
                self.slot_index.insert(key, self.slots.len());
                self.slots.push(s);
                s
            }
        };
        if update_t2 { self.tier2_overrides.insert(key, canonical); }
        if recompiled { self.pso_recompiles = next_pso; }
        self.dirty_since_seal = true;
        Ok(slot)
    }

    fn invoke_dispatch(&mut self, tier: SpecializationTier, selector_hash: u64, param_hash: u64) -> Result<bool, LivePolishError> {
        match self.dispatch_hook.as_mut() {
            Some(hook) => hook(PolishDispatchEvent { tier, selector_hash, param_hash }),
            None => Ok(tier == SpecializationTier::Tier4StructuralRebuild),
        }
    }
}

#[inline] fn canonical_f32(value: f32) -> f32 { if value == 0.0 { 0.0 } else { value } }

// Hashes pure constant state only so identical sealed constants share one cache digest.
fn compute_seal_digest(frozen_slots: &[AuraUniformSlot], tier2_overrides: &[(u64, u64, f32)]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(SEAL_DOMAIN_TAG);
    h.update(&(frozen_slots.len() as u64).to_le_bytes());
    for s in frozen_slots {
        h.update(&s.selector_hash.to_le_bytes());
        h.update(&s.param_hash.to_le_bytes());
        h.update(&s.value.to_bits().to_le_bytes());
    }
    h.update(&(tier2_overrides.len() as u64).to_le_bytes());
    for &(sel, param, val) in tier2_overrides {
        h.update(&sel.to_le_bytes());
        h.update(&param.to_le_bytes());
        h.update(&val.to_bits().to_le_bytes());
    }
    h.finalize()
}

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
        Self { state: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19], buf: [0; 64], buf_len: 0, total_bits: 0 }
    }
    fn update(&mut self, mut input: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((input.len() as u64) * 8);
        while !input.is_empty() {
            let take = (64 - self.buf_len).min(input.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&input[..take]);
            self.buf_len += take;
            input = &input[take..];
            if self.buf_len == 64 { let b = self.buf; self.compress(&b); self.buf_len = 0; }
        }
    }
    fn finalize(mut self) -> [u8; 32] {
        let bits = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 { self.buf[self.buf_len..].fill(0); let b = self.buf; self.compress(&b); self.buf_len = 0; }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bits.to_be_bytes());
        let b = self.buf;
        self.compress(&b);
        let mut out = [0u8; 32];
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) { *chunk = word.to_be_bytes(); }
        out
    }
    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (dst, ch) in w.iter_mut().take(16).zip(block.as_chunks::<4>().0.iter()) { *dst = u32::from_be_bytes(*ch); }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (k, wi) in Self::K.into_iter().zip(w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let t1 = h.wrapping_add(s1).wrapping_add((e & f) ^ ((!e) & g)).wrapping_add(k).wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let t2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            h = g; g = f; f = e; e = d.wrapping_add(t1); d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) { *s = s.wrapping_add(v); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn speed1_live_scrub_10k_edits_reuses_slots_without_pso_recompiles() {
        let dispatched = Rc::new(Cell::new(0u64));
        let d = Rc::clone(&dispatched);
        let mut ctrl = LivePolishController::new().with_dispatch_hook(Box::new(move |ev| {
            assert_eq!(ev.tier, SpecializationTier::Tier1DynamicUniform);
            d.set(d.get() + 1);
            Ok(false)
        }));
        for i in 0..10_000u32 {
            assert!(ctrl.scrub_uniform(u64::from(i % 16), u64::from((i / 16) % 8), (i as f32) * 0.0001).unwrap().version >= 1);
        }
        assert_eq!((dispatched.get(), ctrl.slots().len(), ctrl.pso_recompiles(), ctrl.tier1_updates()), (10_000, 128, 0, 10_000));
        assert_eq!(ctrl.slots().iter().map(|s| s.version).sum::<u64>(), 10_000);
        assert!(ctrl.is_dirty());
    }

    #[test]
    fn tier4_structural_rebuild_increments_pso_recompiles_while_speed1_does_not() {
        let mut ctrl = LivePolishController::new();
        ctrl.scrub_uniform(1, 2, 0.25).unwrap();
        ctrl.scrub_tier2_override(1, 3, 0.75).unwrap();
        assert_eq!((ctrl.pso_recompiles(), ctrl.tier4_rebuilds()), (0, 0));
        assert!(ctrl.trigger_structural_rebuild(1, 9).unwrap());
        assert_eq!((ctrl.pso_recompiles(), ctrl.tier4_rebuilds()), (1, 1));
        ctrl.scrub_uniform(1, 2, 0.5).unwrap();
        ctrl.scrub_tier2_override(1, 3, 0.9).unwrap();
        assert_eq!(ctrl.pso_recompiles(), 1);
        ctrl.set_dispatch_hook(Some(Box::new(|ev| Ok(ev.param_hash == 42))));
        ctrl.scrub_uniform(1, 42, 0.1).unwrap();
        assert_eq!(ctrl.pso_recompiles(), 2);
        ctrl.tier1_updates = u64::MAX;
        assert!(matches!(ctrl.scrub_uniform(1, 2, 0.99), Err(LivePolishError::CounterOverflow { counter: "tier1_updates" })));
        assert_eq!(ctrl.get_slot(1, 2).unwrap().value, 0.5);
    }

    #[test]
    fn speed2_seal_is_content_addressed_and_rejects_non_finite() {
        let mut a = LivePolishController::new();
        a.scrub_uniform(2, 10, 0.5).unwrap();
        a.scrub_uniform(2, 10, 0.82).unwrap();
        a.scrub_tier2_override(1, 5, -0.0).unwrap();
        let req_a = a.seal_for_compaction().unwrap();
        let mut b = LivePolishController::new();
        b.scrub_tier2_override(1, 5, 0.0).unwrap();
        b.scrub_uniform(2, 10, 0.82).unwrap();
        let _ = b.seal_for_compaction().unwrap();
        b.enter_live_authoring();
        let req_b = b.seal_for_compaction().unwrap();
        assert_eq!(req_a.digest, req_b.digest);
        assert_ne!(req_a.compaction_generation, req_b.compaction_generation);
        assert_eq!(req_a.mode, PolishSpeed::Speed2SealedCompaction);
        assert!(matches!(a.trigger_structural_rebuild(2, 10), Err(LivePolishError::SealedMutationRejected { compaction_generation: 1 })));
        a.enter_live_authoring();
        assert!(matches!(a.scrub_uniform(2, 10, f32::NAN), Err(LivePolishError::NonFiniteValue { .. })));
        assert!(matches!(a.scrub_tier2_override(2, 10, f32::INFINITY), Err(LivePolishError::NonFiniteValue { .. })));
    }

    #[test]
    fn sha256_matches_nist_single_and_multiblock_vectors() {
        let seq = |n: usize| (0..n).map(|i| b'a' + (i % 26) as u8).collect::<Vec<_>>();
        let cases: &[(&[u8], [u8; 32])] = &[
            (b"abc", [0xba,0x78,0x16,0xbf,0x8f,0x01,0xcf,0xea,0x41,0x41,0x40,0xde,0x5d,0xae,0x22,0x23,0xb0,0x03,0x61,0xa3,0x96,0x17,0x7a,0x9c,0xb4,0x10,0xff,0x61,0xf2,0x00,0x15,0xad]),
            (&[], [0xe3,0xb0,0xc4,0x42,0x98,0xfc,0x1c,0x14,0x9a,0xfb,0xf4,0xc8,0x99,0x6f,0xb9,0x24,0x27,0xae,0x41,0xe4,0x64,0x9b,0x93,0x4c,0xa4,0x95,0x99,0x1b,0x78,0x52,0xb8,0x55]),
        ];
        for (input, exp) in cases { let mut h = Sha256::new(); h.update(input); assert_eq!(&h.finalize(), exp); }
        let multi: &[(usize, [u8; 32])] = &[
            (55, [0x59,0x56,0x15,0xdb,0xe4,0xf0,0xf4,0x07,0xae,0x39,0x7d,0x08,0xb4,0xc2,0xcb,0x87,0x0c,0xb9,0xb0,0xe1,0x19,0x37,0x41,0x6f,0x95,0x0c,0x51,0x60,0xac,0xf9,0xc0,0x05]),
            (56, [0x78,0x4f,0x62,0x3b,0x78,0x74,0x95,0x07,0x8e,0x93,0xff,0x28,0xa2,0x5b,0x58,0x1d,0xf0,0x58,0x40,0x55,0xa7,0xe7,0x1d,0x8c,0xd9,0x0c,0x45,0x47,0x16,0xb9,0x2f,0x51]),
            (64, [0x2f,0xcd,0x5a,0x0d,0x60,0xe4,0xc9,0x41,0x38,0x1f,0xcc,0x4e,0x00,0xa4,0xbf,0x8b,0xe4,0x22,0xc3,0xdd,0xfa,0xfb,0x93,0xc8,0x09,0xe8,0xd1,0xe2,0xbf,0xff,0xae,0x8e]),
            (128, [0x6c,0x05,0xbe,0x2c,0x42,0x68,0x84,0x3a,0xe4,0x7e,0x68,0xe6,0x11,0x27,0x7c,0xe6,0x2c,0x02,0x15,0x3f,0x2f,0x4d,0x2e,0x1e,0x2a,0x1a,0x4b,0x44,0xf7,0x66,0xcf,0x74]),
        ];
        for (len, exp) in multi { let d = seq(*len); let mut h = Sha256::new(); h.update(&d); assert_eq!(&h.finalize(), exp, "len={len}"); }
    }
}
