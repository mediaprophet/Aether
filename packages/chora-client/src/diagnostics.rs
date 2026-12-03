// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Bounded raw stderr diagnostics drained off the UI/control path.

use std::{io, sync::Mutex};

pub(crate) const DIAGNOSTIC_BYTES: usize = 16 * 1024;

/// Bounded raw worker stderr. Decode only at the diagnostic presentation boundary.
#[derive(Clone)]
pub struct WorkerDiagnostics {
    bytes: [u8; DIAGNOSTIC_BYTES],
    len: usize,
    pub truncated: bool,
    pub complete: bool,
    pub read_error: Option<io::ErrorKind>,
    pub lock_poisoned: bool,
}

impl Default for WorkerDiagnostics {
    fn default() -> Self {
        Self {
            bytes: [0; DIAGNOSTIC_BYTES],
            len: 0,
            truncated: false,
            complete: false,
            read_error: None,
            lock_poisoned: false,
        }
    }
}

impl WorkerDiagnostics {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub(crate) fn append(&mut self, incoming: &[u8]) {
        if incoming.len() >= DIAGNOSTIC_BYTES {
            self.truncated |= self.len != 0 || incoming.len() > DIAGNOSTIC_BYTES;
            self.bytes
                .copy_from_slice(&incoming[incoming.len() - DIAGNOSTIC_BYTES..]);
            self.len = DIAGNOSTIC_BYTES;
        } else {
            let discarded = (self.len + incoming.len()).saturating_sub(DIAGNOSTIC_BYTES);
            self.truncated |= discarded != 0;
            self.bytes.copy_within(discarded..self.len, 0);
            self.len -= discarded;
            self.bytes[self.len..self.len + incoming.len()].copy_from_slice(incoming);
            self.len += incoming.len();
        }
    }
}

pub(crate) fn drain_diagnostics(mut reader: impl io::Read, retained: &Mutex<WorkerDiagnostics>) {
    let mut buffer = [0; 2048];
    loop {
        let result = reader.read(&mut buffer);
        if matches!(&result, Err(error) if error.kind() == io::ErrorKind::Interrupted) {
            continue;
        }
        let mut tail = retained.lock().unwrap_or_else(|error| {
            let mut tail = error.into_inner();
            tail.lock_poisoned = true;
            tail
        });
        match result {
            Ok(0) => {
                tail.complete = true;
                break;
            }
            Ok(count) => tail.append(&buffer[..count]),
            Err(error) => {
                tail.read_error = Some(error.kind());
                break;
            }
        }
    }
}
