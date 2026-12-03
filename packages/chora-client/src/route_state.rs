// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Bounded route-stamped client state, pointer-move coalescing, and telemetry.

use protocol::*;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(crate) const QUEUE: usize = MAX_PENDING + 8;
pub(crate) const DEADLINE: Duration = Duration::from_secs(MAX_DEADLINE_SECS);

pub(crate) struct State {
    pub(crate) stamp: RouteStamp,
    pub(crate) sequence: Sequence,
    pub(crate) mailbox: FrameMailbox,
    pub(crate) events: VecDeque<ControlEnvelope>,
    pub(crate) ready: bool,
    pub(crate) closed: bool,
    pub(crate) exited: bool,
    pub(crate) dimensions: (u32, u32),
    pub(crate) capture_deadline: Option<Instant>,
    pub(crate) startup_deadline: Instant,
    pub(crate) transition_deadline: Option<Instant>,
    pub(crate) pending_move: Option<Arc<Mutex<Option<WirePointerEvent>>>>,
}

impl State {
    pub(crate) fn invalidate(&mut self, stamp: RouteStamp) {
        self.stamp = stamp;
        self.pending_move = None;
        self.mailbox.invalidate(stamp);
        self.capture_deadline = None;
        self.events.clear();
    }

    pub(crate) fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.pending_move = None;
        self.ready = false;
        self.mailbox.close();
        self.events.clear();
    }

    pub(crate) fn receive(&mut self, message: WireMessage) -> Result<(), ProtocolError> {
        if self.closed {
            return Err(ProtocolError::Closed);
        }
        let stamp = message.stamp();
        if stamp.view != self.stamp.view {
            return Err(ProtocolError::InvalidMessage);
        }
        match message {
            WireMessage::Frame(frame) => {
                if stamp != self.stamp {
                    return Ok(());
                }
                if (frame.width, frame.height) != self.dimensions {
                    return Err(ProtocolError::InvalidDimensions);
                }
                self.mailbox.publish(frame)?;
                self.capture_deadline = None;
            }
            WireMessage::Control(envelope) => {
                match &envelope.message {
                    Control::Ready {
                        profile: ExecutionProfile::TrustedEmbedding,
                    } if !self.ready && stamp == self.stamp => {
                        self.ready = true;
                    }
                    Control::Invalidate { .. }
                        if self.stamp.accepts_worker_invalidation(stamp) =>
                    {
                        if stamp != self.stamp {
                            self.invalidate(stamp);
                        }
                        self.transition_deadline = None;
                    }
                    Control::Stopped | Control::Failed { .. } => {
                        self.close();
                    }
                    Control::PageRequest { .. } | Control::Cancel { .. }
                        if stamp == self.stamp && self.ready => {}
                    // Messages written before a parent transition can still be in the pipe.
                    _ if stamp != self.stamp => return Ok(()),
                    _ => return Err(ProtocolError::InvalidMessage),
                }
                if self.events.len() == QUEUE
                    || (matches!(&envelope.message, Control::PageRequest { .. })
                        && self
                            .events
                            .iter()
                            .filter(|event| matches!(&event.message, Control::PageRequest { .. }))
                            .count()
                            >= MAX_PENDING)
                {
                    return Err(ProtocolError::Busy);
                }
                self.events.push_back(envelope);
            }
        }
        Ok(())
    }
}

pub(crate) struct Outbound {
    pub(crate) wire: WireMessage,
    pub(crate) latest_move: Option<Arc<Mutex<Option<WirePointerEvent>>>>,
}

impl Outbound {
    pub(crate) fn into_wire(mut self) -> WireMessage {
        if let Some(latest) = self.latest_move {
            if let Ok(mut latest) = latest.lock() {
                if let (Some(event), WireMessage::Control(envelope)) =
                    (latest.take(), &mut self.wire)
                {
                    envelope.message = Control::InputPointer(event);
                }
            }
        }
        self.wire
    }
}

/// Nonblocking, observational diagnostics for the current validated route.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RouteTelemetry {
    pub stamp: RouteStamp,
    pub last_frame_sequence: Option<u64>,
    pub queued_page_requests: usize,
    pub forwarded_pointer_events: u64,
    pub forwarded_wheel_events: u64,
    pub forwarded_key_events: u64,
    pub forwarded_ime_events: u64,
    pub focus_active: bool,
}

#[derive(Default)]
pub(crate) struct ObservedTransport {
    pub(crate) frame: Option<(RouteStamp, u64)>,
    pub(crate) focus: Option<(RouteStamp, bool)>,
    pub(crate) pointer_events: u64,
    pub(crate) wheel_events: u64,
    pub(crate) key_events: u64,
    pub(crate) ime_events: u64,
}

impl ObservedTransport {
    pub(crate) fn record_write(&mut self, message: &WireMessage) {
        let WireMessage::Control(envelope) = message else {
            return;
        };
        match &envelope.message {
            Control::InputPointer(_) => self.pointer_events = self.pointer_events.saturating_add(1),
            Control::InputWheel(_) => self.wheel_events = self.wheel_events.saturating_add(1),
            Control::InputKey(_) => self.key_events = self.key_events.saturating_add(1),
            Control::InputIme(_) => self.ime_events = self.ime_events.saturating_add(1),
            Control::SetFocus { focused } => self.focus = Some((envelope.stamp, *focused)),
            _ => {}
        }
    }
}
