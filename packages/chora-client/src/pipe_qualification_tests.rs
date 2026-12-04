// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Multi-process child-pipe qualification tests (`--features test-fixture`).

use super::*;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn fixture_executable() -> PathBuf {
    if let Some(path) = option_env!("CARGO_BIN_EXE_transport_fixture") {
        return PathBuf::from(path);
    }
    if let Some(path) = std::env::var_os("CARGO_BIN_EXE_transport_fixture") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().unwrap();
    let name = if cfg!(windows) {
        "transport_fixture.exe"
    } else {
        "transport_fixture"
    };
    let candidate = exe.parent().unwrap().parent().unwrap().join(name);
    assert!(
        candidate.is_file(),
        "missing fixture binary at {candidate:?}"
    );
    candidate
}

fn wait_until(mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !cond() {
        assert!(Instant::now() < deadline, "qualification deadline elapsed");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn launch_fixture() -> ChoraClient {
    let client = ChoraClient::launch(
        &fixture_executable(),
        ExecutionProfile::TrustedEmbedding,
        false,
    )
    .unwrap();
    wait_until(|| client.is_ready());
    client
}

#[test]
fn real_pipe_interactive_pointer_key_focus_ime_and_navigation_invalidation() {
    let client = launch_fixture();
    let resized = client.resize(4, 4).unwrap();
    assert_eq!(resized.viewport, 1);
    let nav_stamp = client
        .navigate("https://fixture.test/interactive-echo".into())
        .unwrap();
    wait_until(|| {
        client
            .stamp()
            .is_ok_and(|s| s.generation == nav_stamp.generation && s.document >= 1)
    });
    let stamp = client.stamp().unwrap();

    client.set_focus(stamp, true).unwrap();
    for step in 1..=25 {
        client
            .send_pointer(
                stamp,
                WirePointerEvent {
                    action: PointerAction::Move,
                    x_px: step as f32,
                    y_px: step as f32,
                    button: None,
                    buttons: 0,
                    modifiers: InputModifiers::default(),
                },
            )
            .unwrap();
    }
    client
        .send_pointer(
            stamp,
            WirePointerEvent {
                action: PointerAction::Down,
                x_px: 25.0,
                y_px: 25.0,
                button: Some(PointerButton::Main),
                buttons: 1,
                modifiers: InputModifiers::default(),
            },
        )
        .unwrap();
    client
        .send_pointer(
            stamp,
            WirePointerEvent {
                action: PointerAction::Up,
                x_px: 25.0,
                y_px: 25.0,
                button: Some(PointerButton::Main),
                buttons: 0,
                modifiers: InputModifiers::default(),
            },
        )
        .unwrap();
    client
        .send_wheel(
            stamp,
            WireWheelEvent {
                delta_x: 0.0,
                delta_y: 2.0,
                delta_is_lines: true,
                x_px: 25.0,
                y_px: 25.0,
            },
        )
        .unwrap();
    for (state, repeat) in [(WireKeyState::Down, false), (WireKeyState::Up, false)] {
        client
            .send_key(
                stamp,
                WireKeyEvent {
                    state,
                    key: "a".into(),
                    code: "KeyA".into(),
                    location: 0,
                    modifiers: InputModifiers::default(),
                    repeat,
                    is_composing: false,
                },
            )
            .unwrap();
    }
    client
        .send_ime(
            stamp,
            WireImeEvent::Preedit {
                text: "に".into(),
                cursor_start: Some(0),
                cursor_end: Some(3),
            },
        )
        .unwrap();
    client
        .send_ime(stamp, WireImeEvent::Commit { text: "日".into() })
        .unwrap();
    client
        .send_ime(
            stamp,
            WireImeEvent::Preedit {
                text: "ほ".into(),
                cursor_start: Some(0),
                cursor_end: Some(3),
            },
        )
        .unwrap();
    client.set_focus(stamp, false).unwrap();
    client
        .send_key(
            stamp,
            WireKeyEvent {
                state: WireKeyState::Down,
                key: "x".into(),
                code: "KeyX".into(),
                location: 0,
                modifiers: InputModifiers::default(),
                repeat: false,
                is_composing: false,
            },
        )
        .unwrap();

    wait_until(|| client.capture(1).is_ok());
    let mut transcript = None;
    let mut frame = None;
    wait_until(|| {
        while let Some(ev) = client.take_event() {
            if let Control::PageRequest {
                channel, payload, ..
            } = ev.message
            {
                if channel == "fixture.input_transcript" {
                    transcript = Some(payload);
                }
            }
        }
        if frame.is_none() {
            frame = client.take_frame();
        }
        transcript.is_some() && frame.is_some()
    });

    let lines: Vec<&str> = transcript.as_deref().unwrap().lines().collect();
    assert_eq!(lines.first().copied(), Some("focus:true"));
    let down_idx = lines
        .iter()
        .position(|l| *l == "ptr:Down:Some(Main):25.0,25.0")
        .unwrap();
    let moves = &lines[1..down_idx];
    assert!(!moves.is_empty() && moves.len() <= 25);
    assert_eq!(moves.last().copied(), Some("ptr:Move:None:25.0,25.0"));
    assert_eq!(
        &lines[down_idx..],
        &[
            "ptr:Down:Some(Main):25.0,25.0",
            "ptr:Up:Some(Main):25.0,25.0",
            "wheel:0.0,2.0:true",
            "key:Down:a:KeyA:c=false",
            "key:Up:a:KeyA:c=false",
            "ime:Preedit:に:Some(0)..Some(3)",
            "ime:Commit:日",
            "ime:Preedit:ほ:Some(0)..Some(3)",
            "auto-ime:Dismiss",
            "focus:false",
        ]
    );
    let telemetry = client.route_telemetry().unwrap();
    assert!(!telemetry.focus_active);
    assert_eq!(telemetry.forwarded_wheel_events, 1);
    assert_eq!(telemetry.forwarded_key_events, 3);
    assert_eq!(telemetry.forwarded_ime_events, 3);

    // Viewport resize invalidates previous stamp; stale stamp input fails closed.
    let vp2 = client.resize(6, 6).unwrap();
    assert_eq!(vp2.viewport, resized.viewport + 1);
    assert!(matches!(
        client.set_focus(stamp, true),
        Err(ProtocolError::StaleFrame)
    ));

    // Navigation invalidation drops stale pre-navigation frame and stale PageRequest.
    let race_stamp = client
        .navigate("https://fixture.test/stale-race".into())
        .unwrap();
    assert!(matches!(
        client.send_pointer(
            vp2,
            WirePointerEvent {
                action: PointerAction::Move,
                x_px: 1.0,
                y_px: 1.0,
                button: None,
                buttons: 0,
                modifiers: InputModifiers::default(),
            },
        ),
        Err(ProtocolError::StaleFrame)
    ));
    assert!(matches!(
        client.reply(vp2, [0xA1; 16], Err(ReplyError::Denied)),
        Err(ProtocolError::StaleFrame)
    ));

    let mut seen_post_nav_req = None;
    wait_until(|| {
        while let Some(ev) = client.take_event() {
            if let Control::PageRequest { id, .. } = ev.message {
                assert_ne!(id, [0xA1; 16], "stale pre-navigation PageRequest leaked");
                assert_eq!(ev.stamp.generation, race_stamp.generation);
                seen_post_nav_req = Some(ev.stamp);
            }
        }
        seen_post_nav_req.is_some()
    });
    assert!(client.take_frame().is_none(), "stale frame leaked");
    wait_until(|| client.capture(2).is_ok());
    wait_until(|| client.take_frame().is_some());

    // Dropping ChoraClient cleanly requests shutdown and reaps child without blocking.
    drop(client);
}

#[test]
fn real_pipe_denies_untrusted_origins_and_reaps_crashed_child() {
    let client = launch_fixture();
    client.resize(2, 2).unwrap();
    let approved = ["https://dev.civics.au"];
    for (idx, route) in [
        "/bridge-untrusted",
        "/bridge-null-origin",
        "/bridge-private",
    ]
    .iter()
    .enumerate()
    {
        let target = format!("https://fixture.test{route}");
        let nav = client.navigate(target).unwrap();
        let mut req = None;
        wait_until(|| {
            while let Some(ev) = client.take_event() {
                if let Control::PageRequest {
                    id,
                    caller,
                    channel,
                    ..
                } = ev.message
                {
                    assert_eq!(ev.stamp.generation, nav.generation);
                    req = Some((ev.stamp, id, caller, channel));
                }
            }
            req.is_some()
        });
        let (stamp, id, caller, channel) = req.unwrap();
        let auth = authorize_old_web_host_bridge(&caller, &channel, &approved);
        assert_eq!(auth, Err(ReplyError::Denied));
        client.reply(stamp, id, Err(ReplyError::Denied)).unwrap();
        let capture_id = (idx + 10) as u64;
        wait_until(|| client.capture(capture_id).is_ok());
        let mut frame = None;
        wait_until(|| {
            frame = client.take_frame();
            frame.is_some()
        });
        let frame = frame.unwrap();
        assert_eq!(frame.stamp, stamp);
        assert!(
            frame
                .rgba
                .chunks_exact(4)
                .all(|px| px == [68, 85, 102, 255])
        );
    }

    client
        .navigate("https://fixture.test/crash-exit".into())
        .unwrap();
    wait_until(|| client.has_exited());
    assert!(!client.is_ready());
    assert!(client.take_frame().is_none());
}
