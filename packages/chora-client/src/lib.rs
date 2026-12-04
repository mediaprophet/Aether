// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Parent-owned process transport; canonical host authorization remains separate.
//! UI methods only touch bounded state/queues. Drop requests shutdown without joining.

pub use protocol;
use protocol::*;
use std::{
    collections::VecDeque,
    io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    time::Instant,
};

mod bridge_auth;
mod diagnostics;
mod path_security;
pub mod ring_fence_and_discovery;
mod route_state;
#[cfg(windows)]
mod windows_acl;
mod worker_process;

pub use diagnostics::WorkerDiagnostics;
#[cfg(test)]
use diagnostics::{DIAGNOSTIC_BYTES, drain_diagnostics};
pub use ring_fence_and_discovery::{
    CANONICAL_WORKER_BINARY_NAME, LEGACY_TRANSITION_WORKER_BINARY_NAME, LicenceRing,
    ResolvedWorkerBinary, RingFenceError, SiblingWorkerRingFenceManifest, WWW_ENGINE_WORKER_ENV,
    WorkerBinaryOrigin, WorkerBoundaryMode, WorkerPathError, authorize_old_web_host_bridge,
    is_valid_https_web_origin, resolve_worker_binary, resolve_worker_binary_with,
    validate_secure_worker_executable_path,
};
pub use route_state::RouteTelemetry;
use route_state::{DEADLINE, ObservedTransport, Outbound, QUEUE, State};
use worker_process::spawn_worker_process;

struct Owner {
    state: Arc<Mutex<State>>,
    diagnostics: Arc<Mutex<WorkerDiagnostics>>,
    observed: Arc<Mutex<ObservedTransport>>,
    output: SyncSender<Outbound>,
    stop: Arc<AtomicBool>,
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Clones share one process and one latest-frame slot. No worker credentials or
/// authority travel in the environment; session nonces bind only the private pipe.
#[derive(Clone)]
pub struct ChoraClient(Arc<Owner>);

impl ChoraClient {
    /// Caller explicitly opts into a trusted, unsandboxed compatibility process.
    /// Required sandbox and private modes are rejected before process creation.
    pub fn launch(
        executable: &Path,
        profile: ExecutionProfile,
        private_browsing: bool,
    ) -> io::Result<Self> {
        if profile != ExecutionProfile::TrustedEmbedding || private_browsing {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "worker containment/private profile is unavailable",
            ));
        }
        if !executable.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "worker path must be absolute",
            ));
        }
        let mut nonce = [0; 16];
        getrandom::getrandom(&mut nonce)
            .map_err(|_| io::Error::other("worker session entropy unavailable"))?;
        let stamp = RouteStamp {
            session: nonce,
            view: 1,
            generation: 0,
            document: 0,
            viewport: 0,
        };
        let state = Arc::new(Mutex::new(State {
            stamp,
            sequence: Sequence::default(),
            mailbox: FrameMailbox::new(stamp),
            events: VecDeque::new(),
            ready: false,
            closed: false,
            exited: false,
            dimensions: (1, 1),
            capture_deadline: None,
            startup_deadline: Instant::now() + DEADLINE,
            transition_deadline: None,
            pending_move: None,
        }));
        let channels = spawn_worker_process(executable, nonce, state.clone(), QUEUE)?;
        let client = Self(Arc::new(Owner {
            state,
            diagnostics: channels.diagnostics,
            observed: channels.observed,
            output: channels.output,
            stop: channels.stop,
        }));
        client.send_initial().map_err(io::Error::other)?;
        Ok(client)
    }

    /// Validates the Three-Ring Licence Fence (`E0`) manifest and path security of a
    /// resolved Ring C sibling worker before spawning it.
    pub fn launch_ring_fenced(
        manifest: &SiblingWorkerRingFenceManifest,
        resolved: &ResolvedWorkerBinary,
        profile: ExecutionProfile,
        private_browsing: bool,
    ) -> io::Result<Self> {
        manifest
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error.to_string()))?;
        validate_secure_worker_executable_path(&resolved.path)
            .map_err(|error| error.to_io_error())?;
        Self::launch(&resolved.path, profile, private_browsing)
    }

    fn send_initial(&self) -> Result<(), ProtocolError> {
        let mut state = self.0.state.lock().map_err(|_| ProtocolError::Closed)?;
        let stamp = state.stamp;
        self.send(
            &mut state,
            stamp,
            Control::Initialize {
                profile: ExecutionProfile::TrustedEmbedding,
                private_browsing: false,
            },
        )
    }

    fn send(
        &self,
        state: &mut State,
        stamp: RouteStamp,
        message: Control,
    ) -> Result<(), ProtocolError> {
        if state.closed || self.0.stop.load(Ordering::Acquire) {
            return Err(ProtocolError::Closed);
        }
        let envelope = ControlEnvelope {
            stamp,
            sequence: state.sequence.next()?,
            message,
        };
        envelope.validate()?;
        let wire = WireMessage::Control(envelope);
        // Reply escaping can exceed the wire cap despite its raw string bound.
        // Use the real bounded codec before enqueueing, never failing later in
        // the writer thread and taking down an otherwise healthy worker.
        if matches!(
            &wire,
            WireMessage::Control(ControlEnvelope {
                message: Control::PageReply { .. } | Control::InputIme(_),
                ..
            })
        ) {
            write_message(&mut io::sink(), &wire)?;
        }
        let latest_move = match &wire {
            WireMessage::Control(ControlEnvelope {
                message: Control::InputPointer(event),
                ..
            }) if event.action == PointerAction::Move => {
                if let Some(latest) = &state.pending_move {
                    let mut slot = latest.try_lock().map_err(|_| ProtocolError::Busy)?;
                    if let Some(pending) = slot.as_mut() {
                        *pending = *event;
                        return Ok(());
                    }
                }
                Some(Arc::new(Mutex::new(Some(*event))))
            }
            _ => None,
        };
        self.0
            .output
            .try_send(Outbound {
                wire,
                latest_move: latest_move.clone(),
            })
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => ProtocolError::Busy,
                mpsc::TrySendError::Disconnected(_) => ProtocolError::Closed,
            })?;
        state.pending_move = latest_move;
        Ok(())
    }

    fn send_input(&self, expected_stamp: RouteStamp, input: Control) -> Result<(), ProtocolError> {
        let mut state = self.ready_state()?;
        if state.exited {
            return Err(ProtocolError::Closed);
        }
        if state.stamp != expected_stamp {
            return Err(ProtocolError::StaleFrame);
        }
        self.send(&mut state, expected_stamp, input)
    }

    pub fn send_pointer(
        &self,
        expected_stamp: RouteStamp,
        event: WirePointerEvent,
    ) -> Result<(), ProtocolError> {
        self.send_input(expected_stamp, Control::InputPointer(event))
    }

    pub fn send_wheel(
        &self,
        expected_stamp: RouteStamp,
        event: WireWheelEvent,
    ) -> Result<(), ProtocolError> {
        self.send_input(expected_stamp, Control::InputWheel(event))
    }

    pub fn send_key(
        &self,
        expected_stamp: RouteStamp,
        event: WireKeyEvent,
    ) -> Result<(), ProtocolError> {
        self.send_input(expected_stamp, Control::InputKey(event))
    }

    pub fn send_ime(
        &self,
        expected_stamp: RouteStamp,
        event: WireImeEvent,
    ) -> Result<(), ProtocolError> {
        self.send_input(expected_stamp, Control::InputIme(event))
    }

    pub fn set_focus(
        &self,
        expected_stamp: RouteStamp,
        focused: bool,
    ) -> Result<(), ProtocolError> {
        self.send_input(expected_stamp, Control::SetFocus { focused })
    }

    pub fn stamp(&self) -> Result<RouteStamp, ProtocolError> {
        let state = self.0.state.try_lock().map_err(|_| ProtocolError::Busy)?;
        if state.closed || self.0.stop.load(Ordering::Acquire) {
            return Err(ProtocolError::Closed);
        }
        Ok(state.stamp)
    }

    /// Counts input messages successfully written to the worker pipe. Coalesced
    /// moves count once, and closing the transport never exposes stale pixels.
    pub fn route_telemetry(&self) -> Result<RouteTelemetry, ProtocolError> {
        let state = self.0.state.try_lock().map_err(|_| ProtocolError::Busy)?;
        if state.closed || self.0.stop.load(Ordering::Acquire) {
            return Err(ProtocolError::Closed);
        }
        let observed = self
            .0
            .observed
            .try_lock()
            .map_err(|_| ProtocolError::Busy)?;
        let stamp = state.stamp;
        Ok(RouteTelemetry {
            stamp,
            last_frame_sequence: observed
                .frame
                .filter(|(owner, _)| *owner == stamp)
                .map(|(_, sequence)| sequence),
            queued_page_requests: state
                .events
                .iter()
                .filter(|envelope| matches!(envelope.message, Control::PageRequest { .. }))
                .count(),
            forwarded_pointer_events: observed.pointer_events,
            forwarded_wheel_events: observed.wheel_events,
            forwarded_key_events: observed.key_events,
            forwarded_ime_events: observed.ime_events,
            focus_active: observed.focus == Some((stamp, true)),
        })
    }

    pub fn is_ready(&self) -> bool {
        if self.0.stop.load(Ordering::Acquire) {
            return false;
        }
        self.0.state.try_lock().is_ok_and(|s| s.ready && !s.closed)
    }

    pub fn has_exited(&self) -> bool {
        self.0.state.try_lock().is_ok_and(|s| s.exited)
    }

    /// Never waits for the diagnostic drainer or writes to a parent console.
    pub fn diagnostics(&self) -> Result<WorkerDiagnostics, ProtocolError> {
        match self.0.diagnostics.try_lock() {
            Ok(tail) => Ok(tail.clone()),
            Err(std::sync::TryLockError::WouldBlock) => Err(ProtocolError::Busy),
            Err(std::sync::TryLockError::Poisoned(error)) => {
                let mut tail = error.into_inner().clone();
                tail.lock_poisoned = true;
                Ok(tail)
            }
        }
    }

    pub fn take_event(&self) -> Option<ControlEnvelope> {
        self.0.state.try_lock().ok()?.events.pop_front()
    }

    pub fn take_frame(&self) -> Option<Frame> {
        if self.0.stop.load(Ordering::Acquire) {
            return None;
        }
        self.0.state.try_lock().ok()?.mailbox.take()
    }

    fn ready_state(&self) -> Result<std::sync::MutexGuard<'_, State>, ProtocolError> {
        let state = self.0.state.try_lock().map_err(|_| ProtocolError::Busy)?;
        if state.closed || self.0.stop.load(Ordering::Acquire) {
            return Err(ProtocolError::Closed);
        }
        if !state.ready {
            return Err(ProtocolError::Busy);
        }
        Ok(state)
    }

    pub fn navigate(&self, url: String) -> Result<RouteStamp, ProtocolError> {
        let mut state = self.ready_state()?;
        let stamp = state.stamp.next_generation()?;
        self.send(&mut state, stamp, Control::Navigate { url })?;
        state.invalidate(stamp);
        state.transition_deadline = Some(Instant::now() + DEADLINE);
        Ok(stamp)
    }

    pub fn resize(&self, width: u32, height: u32) -> Result<RouteStamp, ProtocolError> {
        checked_frame_layout(width, height)?;
        let mut state = self.ready_state()?;
        if state.dimensions == (width, height) {
            return Ok(state.stamp);
        }
        let stamp = state.stamp.next_viewport()?;
        self.send(&mut state, stamp, Control::Resize { width, height })?;
        state.invalidate(stamp);
        state.dimensions = (width, height);
        state.transition_deadline = Some(Instant::now() + DEADLINE);
        Ok(stamp)
    }

    pub fn capture(&self, id: u64) -> Result<(), ProtocolError> {
        let mut state = self.ready_state()?;
        state.mailbox.begin_capture(id)?;
        let stamp = state.stamp;
        if let Err(error) = self.send(&mut state, stamp, Control::Capture { capture_id: id }) {
            state.mailbox.cancel_capture();
            return Err(error);
        }
        state.capture_deadline = Some(Instant::now() + DEADLINE);
        Ok(())
    }

    pub fn reply(
        &self,
        stamp: RouteStamp,
        id: Nonce,
        result: Result<String, ReplyError>,
    ) -> Result<(), ProtocolError> {
        let mut state = self.0.state.try_lock().map_err(|_| ProtocolError::Busy)?;
        if stamp != state.stamp {
            return Err(ProtocolError::StaleFrame);
        }
        self.send(&mut state, stamp, Control::PageReply { id, result })
    }

    pub fn cancel(&self, stamp: RouteStamp, id: Nonce) -> Result<(), ProtocolError> {
        let mut state = self.0.state.try_lock().map_err(|_| ProtocolError::Busy)?;
        if stamp != state.stamp {
            return Err(ProtocolError::StaleFrame);
        }
        self.send(
            &mut state,
            stamp,
            Control::Cancel {
                id,
                reason: ReplyError::Cancelled,
            },
        )
    }

    /// Does not wait. A background owner enforces the shutdown deadline and reaps.
    pub fn shutdown(&self) {
        self.0.stop.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod interactive_qualification_tests;
#[cfg(all(test, feature = "test-fixture"))]
mod pipe_qualification_tests;
#[cfg(test)]
mod tests;
