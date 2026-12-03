// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Unit tests for Three-Ring Licence Fence (`E0`), canonical worker discovery,
//! fail-closed bridge authorization, and deterministic move coalescing.

use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(1);

struct TempDirGuard(PathBuf);
impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn caller_with(origin: &str, private_browsing: bool) -> CallerContext {
    CallerContext {
        engine_instance: [1; 16],
        webview: "main-webview".into(),
        pipeline: "main-pipeline".into(),
        navigation_epoch: [2; 16],
        origin: origin.into(),
        private_browsing,
    }
}

#[test]
fn three_ring_licence_fence_rejects_static_link_mixing_and_relabeling() {
    let valid = SiblingWorkerRingFenceManifest::canonical("webizen-os-shell", "www-engine-worker");
    assert!(valid.validate().is_ok());

    let mut static_link = valid.clone();
    static_link.boundary_mode = WorkerBoundaryMode::StaticLibraryLink;
    assert_eq!(static_link.validate(), Err(RingFenceError::StaticLinkProhibited));

    let mut linked_flag = valid.clone();
    linked_flag.links_ring_c_into_ring_b = true;
    assert_eq!(linked_flag.validate(), Err(RingFenceError::StaticLinkProhibited));

    let mut mixed = valid.clone();
    mixed.mixes_licences_in_single_artefact = true;
    assert!(matches!(
        mixed.validate(),
        Err(RingFenceError::MixedLicenceOnSingleArtefact { .. })
    ));

    let mut dual_str = valid.clone();
    dual_str.host_declared_licence = "CC-BY-NC-ND-4.0 AND MPL-2.0".into();
    assert!(matches!(
        dual_str.validate(),
        Err(RingFenceError::MixedLicenceOnSingleArtefact { .. })
    ));

    let mut relabeled_ring = valid.clone();
    relabeled_ring.worker_ring = LicenceRing::RingBUserAgentOverlayCcByNcNd4;
    assert_eq!(
        relabeled_ring.validate(),
        Err(RingFenceError::RingCRelabeledAsRingB)
    );

    let mut relabeled_lic = valid;
    relabeled_lic.worker_declared_licence = "CC-BY-NC-ND-4.0".into();
    assert_eq!(
        relabeled_lic.validate(),
        Err(RingFenceError::RingCRelabeledAsRingB)
    );
}

#[test]
fn worker_discovery_prefers_canonical_www_engine_worker_and_falls_back_with_audit() {
    let dir = TempDirGuard::new("wp09-worker-discovery");
    let legacy_path = dir.path().join(LEGACY_TRANSITION_WORKER_BINARY_NAME);
    fs::write(&legacy_path, b"legacy").unwrap();

    let fallback = resolve_worker_binary_with(None, &[dir.path()]).unwrap();
    assert_eq!(fallback.path, legacy_path);
    assert!(fallback.used_legacy_fallback);
    assert_eq!(
        fallback.origin,
        WorkerBinaryOrigin::AuditedLegacyFallbackSiblingDir
    );
    assert!(fallback.audit_note.contains("Audited transition fallback"));

    let canonical_path = dir.path().join(CANONICAL_WORKER_BINARY_NAME);
    fs::write(&canonical_path, b"canonical").unwrap();

    let preferred = resolve_worker_binary_with(None, &[dir.path()]).unwrap();
    assert_eq!(preferred.path, canonical_path);
    assert!(!preferred.used_legacy_fallback);
    assert_eq!(preferred.origin, WorkerBinaryOrigin::CanonicalSiblingDir);

    let env_dir = TempDirGuard::new("wp09-worker-env");
    let env_bin = env_dir.path().join(CANONICAL_WORKER_BINARY_NAME);
    fs::write(&env_bin, b"env-canonical").unwrap();
    let from_env = resolve_worker_binary_with(Some(&env_bin), &[dir.path()]).unwrap();
    assert_eq!(from_env.path, env_bin);
    assert_eq!(from_env.origin, WorkerBinaryOrigin::CanonicalEnv);

    let env_fallback = env_dir.path().join(LEGACY_TRANSITION_WORKER_BINARY_NAME);
    fs::write(&env_fallback, b"env-legacy").unwrap();
    let from_env_dir = resolve_worker_binary_with(Some(env_dir.path()), &[]).unwrap();
    assert_eq!(from_env_dir.path, env_bin);
}

#[test]
fn worker_discovery_refuses_traversal_symlinks_and_world_writable_paths() {
    let dir = TempDirGuard::new("wp09-worker-sec");
    let traversal = dir.path().join("..").join(CANONICAL_WORKER_BINARY_NAME);
    assert!(matches!(
        resolve_worker_binary_with(Some(&traversal), &[]),
        Err(WorkerPathError::PathTraversalProhibited(_))
    ));
    assert!(matches!(
        resolve_worker_binary_with(Some(Path::new("www-engine-worker")), &[]),
        Err(WorkerPathError::RelativePathProhibited(_))
    ));

    let real_file = dir.path().join("real_target.bin");
    fs::write(&real_file, b"real").unwrap();
    let symlink_worker = dir.path().join(CANONICAL_WORKER_BINARY_NAME);
    #[cfg(unix)]
    let symlink_ok = std::os::unix::fs::symlink(&real_file, &symlink_worker).is_ok();
    #[cfg(windows)]
    let symlink_ok = std::os::windows::fs::symlink_file(&real_file, &symlink_worker).is_ok();
    if symlink_ok {
        assert!(matches!(
            resolve_worker_binary_with(None, &[dir.path()]),
            Err(WorkerPathError::SymlinkOrReparsePointProhibited(_))
        ));
        let _ = fs::remove_file(&symlink_worker);
    }

    let ww_dir = TempDirGuard::new("wp09-worker-ww");
    let ww_bin = ww_dir.path().join(CANONICAL_WORKER_BINARY_NAME);
    fs::write(&ww_bin, b"world-writable").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&ww_bin, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(
            validate_secure_worker_executable_path(&ww_bin),
            Err(WorkerPathError::WorldWritableProhibited(_))
        ));
    }
    #[cfg(windows)]
    {
        let status = std::process::Command::new("icacls")
            .arg(&ww_bin)
            .args(["/grant", "*S-1-1-0:(W)"])
            .output()
            .unwrap();
        assert!(status.status.success());
        assert!(matches!(
            validate_secure_worker_executable_path(&ww_bin),
            Err(WorkerPathError::WorldWritableProhibited(_))
        ));
    }
}

#[test]
fn authorize_old_web_host_bridge_fails_closed_for_untrusted_opaque_and_private() {
    let approved = ["https://dev.civics.au", "https://web.civics.au:8443"];

    assert_eq!(
        authorize_old_web_host_bridge(
            &caller_with("https://dev.civics.au", false),
            "qualia.graph.snapshot",
            &approved,
        ),
        Ok(())
    );
    assert_eq!(
        authorize_old_web_host_bridge(
            &caller_with("https://web.civics.au:8443", false),
            "qualia.identity.contextual_did",
            &approved,
        ),
        Ok(())
    );
    for (origin, private) in [
        ("https://attacker.invalid", false),
        ("http://dev.civics.au", false),
        ("https://dev.civics.au:443", false),
        ("https://dev.civics.au/sub", false),
        ("null", false),
        ("opaque", false),
        ("*", false),
        ("file:///etc/passwd", false),
        ("https://dev.civics.au", true),
    ] {
        assert_eq!(
            authorize_old_web_host_bridge(
                &caller_with(origin, private),
                "qualia.sanctuary.vault",
                &approved,
            ),
            Err(ReplyError::Denied),
            "origin={origin} private={private} must fail closed"
        );
    }
    assert_eq!(
        authorize_old_web_host_bridge(
            &caller_with("null", false),
            "qualia.graph.snapshot",
            &["null", "*"],
        ),
        Err(ReplyError::Denied)
    );
}

#[test]
fn pointer_move_coalescing_preserves_down_up_key_focus_ime_ordering() {
    let (output, rx) = mpsc::sync_channel(4);
    let mut s = tests::state();
    let stamp = s.stamp;
    s.ready = true;
    let client = ChoraClient(Arc::new(Owner {
        diagnostics: Arc::new(Mutex::new(WorkerDiagnostics::default())),
        observed: Arc::new(Mutex::new(ObservedTransport::default())),
        state: Arc::new(Mutex::new(s)),
        output,
        stop: Arc::new(AtomicBool::new(false)),
    }));
    let mk_ptr = |action, x, button| WirePointerEvent {
        action,
        x_px: x,
        y_px: 10.0,
        button,
        buttons: 0,
        modifiers: InputModifiers::default(),
    };
    client.set_focus(stamp, true).unwrap();
    for step in 1..=50 {
        client
            .send_pointer(stamp, mk_ptr(PointerAction::Move, step as f32, None))
            .unwrap();
    }
    client
        .send_pointer(
            stamp,
            mk_ptr(PointerAction::Down, 50.0, Some(PointerButton::Main)),
        )
        .unwrap();
    client
        .send_pointer(stamp, mk_ptr(PointerAction::Move, 60.0, None))
        .unwrap();
    client
        .send_pointer(stamp, mk_ptr(PointerAction::Move, 75.0, None))
        .unwrap();
    assert!(matches!(
        client.send_pointer(
            stamp,
            mk_ptr(PointerAction::Up, 75.0, Some(PointerButton::Main)),
        ),
        Err(ProtocolError::Busy)
    ));
    assert!(matches!(
        rx.try_recv().unwrap().into_wire(),
        WireMessage::Control(ControlEnvelope {
            message: Control::SetFocus { focused: true },
            ..
        })
    ));
    client
        .send_ime(
            stamp,
            WireImeEvent::Commit {
                text: "日".into(),
            },
        )
        .unwrap();
    assert!(matches!(
        rx.try_recv().unwrap().into_wire(),
        WireMessage::Control(ControlEnvelope {
            message: Control::InputPointer(ev),
            ..
        }) if ev.action == PointerAction::Move && ev.x_px == 50.0
    ));
    assert!(matches!(
        rx.try_recv().unwrap().into_wire(),
        WireMessage::Control(ControlEnvelope {
            message: Control::InputPointer(ev),
            ..
        }) if ev.action == PointerAction::Down && ev.button == Some(PointerButton::Main)
    ));
    assert!(matches!(
        rx.try_recv().unwrap().into_wire(),
        WireMessage::Control(ControlEnvelope {
            message: Control::InputPointer(ev),
            ..
        }) if ev.action == PointerAction::Move && ev.x_px == 75.0
    ));
    assert!(matches!(
        rx.try_recv().unwrap().into_wire(),
        WireMessage::Control(ControlEnvelope {
            message: Control::InputIme(WireImeEvent::Commit { text }),
            ..
        }) if text == "日"
    ));
}
