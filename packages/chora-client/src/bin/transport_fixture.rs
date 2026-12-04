// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Test-only peer for real private-pipe, interactive input, and deadline tests.
//! Not Ring C `webizen-WWW-engine`.

use protocol::*;
use std::{thread, time::Duration};

#[path = "../../../chora-worker/src/private_input.rs"]
mod private_input;
#[path = "../../../chora-worker/src/private_pipe.rs"]
mod private_pipe;

#[derive(Clone, Copy, Eq, PartialEq)]
enum FixtureMode {
    Default,
    InteractiveEcho,
    BridgeUntrustedOrigin,
    BridgeNullOrigin,
    BridgePrivateBrowsing,
}

fn fixture_caller(origin: &str, private_browsing: bool) -> CallerContext {
    CallerContext {
        engine_instance: [9; 16],
        webview: "fixture-webview".into(),
        pipeline: "fixture-pipeline".into(),
        navigation_epoch: [3; 16],
        origin: origin.into(),
        private_browsing,
    }
}

fn fill_rgba(rgba: &mut [u8], pixel: [u8; 4]) {
    for chunk in rgba.chunks_exact_mut(4) {
        chunk.copy_from_slice(&pixel);
    }
}

fn send_control(
    output: &mut impl std::io::Write,
    sequence: &mut Sequence,
    stamp: RouteStamp,
    message: Control,
) {
    write_message(
        output,
        &WireMessage::Control(ControlEnvelope {
            stamp,
            sequence: sequence.next().unwrap(),
            message,
        }),
    )
    .unwrap();
}

fn main() {
    let mut output = private_pipe::private_output().unwrap();
    let input = private_input::input_thread();
    println!("transport fixture diagnostic: stdout is not the protocol pipe");
    let mut sequence = Sequence::default();
    let mut dimensions = (1, 1);
    let mut current_stamp: Option<RouteStamp> = None;
    let mut mode = FixtureMode::Default;
    let mut focused = false;
    let mut composing = false;
    let mut transcript: Vec<String> = Vec::new();
    let mut bridge_result: Option<bool> = None;

    while let Ok(Ok(WireMessage::Control(envelope))) = input.recv() {
        let mut stamp = envelope.stamp;
        let message = match envelope.message {
            Control::Initialize { .. } => {
                current_stamp = Some(stamp);
                Control::Ready {
                    profile: ExecutionProfile::TrustedEmbedding,
                }
            }
            Control::Resize { width, height } => {
                dimensions = (width, height);
                current_stamp = Some(stamp);
                Control::Invalidate {
                    reason: ReplyError::Cancelled,
                }
            }
            Control::Navigate { url } => {
                focused = false;
                composing = false;
                transcript.clear();
                bridge_result = None;
                mode = if url.ends_with("/interactive-echo") {
                    FixtureMode::InteractiveEcho
                } else if url.ends_with("/bridge-untrusted") {
                    FixtureMode::BridgeUntrustedOrigin
                } else if url.ends_with("/bridge-null-origin") {
                    FixtureMode::BridgeNullOrigin
                } else if url.ends_with("/bridge-private") {
                    FixtureMode::BridgePrivateBrowsing
                } else {
                    FixtureMode::Default
                };
                if url.ends_with("/diagnostic-burst") {
                    use std::io::Write;
                    // Exceeds a pipe's capacity: delivery must keep draining
                    // diagnostics while waiting for the next control response.
                    std::io::stderr().write_all(&[b'x'; 256 * 1024]).unwrap();
                }
                if url.ends_with("/wrong-session") {
                    stamp.session = [42; 16];
                }
                if url.ends_with("/stale-race") {
                    let stale_stamp = RouteStamp {
                        generation: stamp.generation.saturating_sub(1),
                        ..stamp
                    };
                    let layout = checked_frame_layout(dimensions.0, dimensions.1).unwrap();
                    write_message(
                        &mut output,
                        &WireMessage::Frame(Frame {
                            stamp: stale_stamp,
                            sequence: sequence.next().unwrap(),
                            capture_id: 1,
                            width: dimensions.0,
                            height: dimensions.1,
                            rgba: vec![200; layout.rgba_bytes],
                        }),
                    )
                    .unwrap();
                    send_control(
                        &mut output,
                        &mut sequence,
                        stale_stamp,
                        Control::PageRequest {
                            id: [0xA1; 16],
                            caller: fixture_caller("https://fixture.test", false),
                            channel: "qualia.graph.snapshot".into(),
                            payload: "{}".into(),
                        },
                    );
                    stamp.document += 1;
                    current_stamp = Some(stamp);
                    send_control(
                        &mut output,
                        &mut sequence,
                        stamp,
                        Control::Invalidate {
                            reason: ReplyError::Cancelled,
                        },
                    );
                    send_control(
                        &mut output,
                        &mut sequence,
                        stamp,
                        Control::PageRequest {
                            id: [0xB2; 16],
                            caller: fixture_caller("https://fixture.test", false),
                            channel: "qualia.graph.snapshot".into(),
                            payload: "{}".into(),
                        },
                    );
                    continue;
                }
                stamp.document += 1;
                current_stamp = Some(stamp);
                if url.ends_with("/crash-exit") {
                    send_control(
                        &mut output,
                        &mut sequence,
                        stamp,
                        Control::Invalidate {
                            reason: ReplyError::Cancelled,
                        },
                    );
                    std::process::exit(42);
                }
                Control::Invalidate {
                    reason: ReplyError::Cancelled,
                }
            }
            Control::SetFocus {
                focused: next_focus,
            } => {
                if mode == FixtureMode::InteractiveEcho && current_stamp == Some(stamp) {
                    if !next_focus && composing {
                        composing = false;
                        transcript.push("auto-ime:Dismiss".into());
                    }
                    focused = next_focus;
                    transcript.push(format!("focus:{next_focus}"));
                }
                continue;
            }
            Control::InputPointer(event) => {
                if mode == FixtureMode::InteractiveEcho && current_stamp == Some(stamp) {
                    transcript.push(format!(
                        "ptr:{:?}:{:?}:{:.1},{:.1}",
                        event.action, event.button, event.x_px, event.y_px
                    ));
                }
                continue;
            }
            Control::InputWheel(event) => {
                if mode == FixtureMode::InteractiveEcho && current_stamp == Some(stamp) {
                    transcript.push(format!(
                        "wheel:{:.1},{:.1}:{}",
                        event.delta_x, event.delta_y, event.delta_is_lines
                    ));
                }
                continue;
            }
            Control::InputKey(event) => {
                if mode == FixtureMode::InteractiveEcho && current_stamp == Some(stamp) && focused {
                    transcript.push(format!(
                        "key:{:?}:{}:{}:c={}",
                        event.state, event.key, event.code, event.is_composing
                    ));
                }
                continue;
            }
            Control::InputIme(event) => {
                if mode == FixtureMode::InteractiveEcho && current_stamp == Some(stamp) && focused {
                    match event {
                        WireImeEvent::Preedit {
                            text,
                            cursor_start,
                            cursor_end,
                        } => {
                            if !text.is_empty() || composing {
                                composing = true;
                            }
                            transcript.push(format!(
                                "ime:Preedit:{text}:{cursor_start:?}..{cursor_end:?}"
                            ));
                        }
                        WireImeEvent::Commit { text } => {
                            composing = false;
                            transcript.push(format!("ime:Commit:{text}"));
                        }
                        WireImeEvent::Dismiss => {
                            composing = false;
                            transcript.push("ime:Dismiss".into());
                        }
                    }
                }
                continue;
            }
            Control::PageReply { result, .. } => {
                bridge_result = Some(result.is_ok());
                continue;
            }
            Control::Capture { capture_id } => {
                if mode == FixtureMode::InteractiveEcho && !transcript.is_empty() {
                    let mut payload = transcript.join("\n");
                    payload.truncate(MAX_PAYLOAD_BYTES);
                    transcript.clear();
                    send_control(
                        &mut output,
                        &mut sequence,
                        stamp,
                        Control::PageRequest {
                            id: [0xE0; 16],
                            caller: fixture_caller("https://fixture.test", false),
                            channel: "fixture.input_transcript".into(),
                            payload,
                        },
                    );
                }
                let (width, height) = dimensions;
                let mut rgba = vec![127; checked_frame_layout(width, height).unwrap().rgba_bytes];
                match bridge_result {
                    Some(false) => fill_rgba(&mut rgba, [68, 85, 102, 255]),
                    Some(true) => fill_rgba(&mut rgba, [255, 0, 255, 255]),
                    None => {}
                }
                write_message(
                    &mut output,
                    &WireMessage::Frame(Frame {
                        stamp,
                        sequence: sequence.next().unwrap(),
                        capture_id,
                        width,
                        height,
                        rgba,
                    }),
                )
                .unwrap();
                continue;
            }
            // Deliberately uncooperative engine destruction: parent must kill/reap.
            Control::Shutdown => {
                thread::sleep(Duration::from_secs(60));
                break;
            }
            _ => continue,
        };
        send_control(&mut output, &mut sequence, stamp, message);
        match mode {
            FixtureMode::BridgeUntrustedOrigin => send_control(
                &mut output,
                &mut sequence,
                stamp,
                Control::PageRequest {
                    id: [0xC1; 16],
                    caller: fixture_caller("https://attacker.invalid", false),
                    channel: "qualia.sanctuary.read".into(),
                    payload: "{}".into(),
                },
            ),
            FixtureMode::BridgeNullOrigin => send_control(
                &mut output,
                &mut sequence,
                stamp,
                Control::PageRequest {
                    id: [0xC2; 16],
                    caller: fixture_caller("null", false),
                    channel: "qualia.sanctuary.read".into(),
                    payload: "{}".into(),
                },
            ),
            FixtureMode::BridgePrivateBrowsing => send_control(
                &mut output,
                &mut sequence,
                stamp,
                Control::PageRequest {
                    id: [0xC3; 16],
                    caller: fixture_caller("https://dev.civics.au", true),
                    channel: "qualia.sanctuary.read".into(),
                    payload: "{}".into(),
                },
            ),
            FixtureMode::Default | FixtureMode::InteractiveEcho => {}
        }
    }
}
