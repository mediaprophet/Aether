// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Sibling worker process spawn, bounded I/O pump threads, and deadline reaper.

use crate::{
    diagnostics::{WorkerDiagnostics, drain_diagnostics},
    route_state::{ObservedTransport, Outbound, State},
};
use protocol::*;
use std::{
    io,
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

pub(crate) struct ProcessChannels {
    pub(crate) diagnostics: Arc<Mutex<WorkerDiagnostics>>,
    pub(crate) observed: Arc<Mutex<ObservedTransport>>,
    pub(crate) output: SyncSender<Outbound>,
    pub(crate) stop: Arc<AtomicBool>,
}

pub(crate) fn spawn_worker_process(
    executable: &Path,
    nonce: Nonce,
    state: Arc<Mutex<State>>,
    queue_capacity: usize,
) -> io::Result<ProcessChannels> {
    let stop = Arc::new(AtomicBool::new(false));
    let mut command = Command::new(executable);
    command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "TEMP",
        "TMP",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW: worker is never an interactive console.
    }
    let mut child = command.spawn()?;
    let input = child.stdin.take().expect("piped child stdin");
    let output = child.stdout.take().expect("piped child stdout");
    let diagnostics = child.stderr.take().expect("piped child stderr");
    // GUI parents may have no stderr handle. Always give the worker a valid
    // destination for its redirected stdout, and drain without retaining
    // unbounded diagnostics or blocking on the parent's console/log sink.
    let retained_diagnostics = Arc::new(Mutex::new(WorkerDiagnostics::default()));
    let drain_tail = retained_diagnostics.clone();
    thread::spawn(move || drain_diagnostics(diagnostics, &drain_tail));

    let (tx, rx) = mpsc::sync_channel(queue_capacity);
    let observed = Arc::new(Mutex::new(ObservedTransport::default()));
    spawn_writer(input, rx, state.clone(), observed.clone(), stop.clone());
    spawn_reader(output, nonce, state.clone(), observed.clone(), stop.clone());
    spawn_monitor(child, state, stop.clone(), tx.clone());

    Ok(ProcessChannels {
        diagnostics: retained_diagnostics,
        observed,
        output: tx,
        stop,
    })
}

fn spawn_writer(
    mut input: std::process::ChildStdin,
    rx: Receiver<Outbound>,
    state: Arc<Mutex<State>>,
    observed: Arc<Mutex<ObservedTransport>>,
    stop: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(message) => {
                    let message = Outbound::into_wire(message);
                    if write_message(&mut input, &message).is_err() {
                        stop.store(true, Ordering::Release);
                        break;
                    }
                    if let Ok(mut obs) = observed.lock() {
                        obs.record_write(&message);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if state.lock().map_or(true, |s| s.exited) {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
}

fn spawn_reader(
    mut output: std::process::ChildStdout,
    nonce: Nonce,
    state: Arc<Mutex<State>>,
    observed: Arc<Mutex<ObservedTransport>>,
    stop: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let mut guard = PeerGuard::new(PeerRole::Parent, nonce);
        loop {
            let message = read_message(&mut output).and_then(|msg| guard.verify(msg));
            let Ok(message) = message else {
                stop.store(true, Ordering::Release);
                break;
            };
            let Ok(mut st) = state.lock() else {
                stop.store(true, Ordering::Release);
                break;
            };
            let message = message.into_inner();
            let frame = match &message {
                WireMessage::Frame(frame) if frame.stamp == st.stamp => {
                    Some((frame.stamp, frame.sequence))
                }
                _ => None,
            };
            if st.receive(message).is_err() {
                st.close();
                stop.store(true, Ordering::Release);
                break;
            }
            if let Some(frame) = frame {
                if let Ok(mut obs) = observed.lock() {
                    obs.frame = Some(frame);
                }
            }
            if st.closed {
                stop.store(true, Ordering::Release);
                break;
            }
        }
    });
}

fn spawn_monitor(
    mut child: std::process::Child,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    tx: SyncSender<Outbound>,
) {
    thread::spawn(move || {
        let mut stopping = None;
        loop {
            let now = Instant::now();
            let mut st = match state.lock() {
                Ok(st) => st,
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            };
            if (!st.ready && now >= st.startup_deadline)
                || st.capture_deadline.is_some_and(|deadline| now >= deadline)
                || st
                    .transition_deadline
                    .is_some_and(|deadline| now >= deadline)
                || st.closed
            {
                stop.store(true, Ordering::Release);
            }
            if stop.load(Ordering::Acquire) && stopping.is_none() {
                if let Ok(sequence) = st.sequence.next() {
                    let _ = tx.try_send(Outbound {
                        wire: WireMessage::Control(ControlEnvelope {
                            stamp: st.stamp,
                            sequence,
                            message: Control::Shutdown,
                        }),
                        latest_move: None,
                    });
                }
                st.close();
                stopping = Some(now + SHUTDOWN_GRACE);
            }
            drop(st);
            let done = match child.try_wait() {
                Ok(Some(_)) => true,
                Ok(None) => false,
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    true
                }
            };
            if done || stopping.is_some_and(|deadline| now >= deadline) {
                if !done {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                if let Ok(mut st) = state.lock() {
                    st.close();
                    st.exited = true;
                }
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    });
}
