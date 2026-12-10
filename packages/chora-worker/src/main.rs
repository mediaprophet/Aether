// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Private-pipe clean-room Chora worker (zero Servo / zero MPL-2.0).
//! Speaks `aether-chora-bridge-protocol` over the parent-owned pipe and renders
//! HTTP/HTTPS/about/qualia documents through the clean-room HTML/CSS/Layout/Etalon-Vello pipeline.

use browser_abi::layout::LayoutSize;
use css_cascade::media_supports::MediaEnvironment;
use css_layout_bridge::layout_and_paint_document;
use dom_core::{DocumentStyleHost, DocumentTree, parse_html_document};
use layout_fc::types::TextLayoutStyle;
use net_http3::client::{DEFAULT_WPT_DOCUMENT_ACCEPT, decode_response_text, send_http_request};
use net_http3::controller::{HttpState, NetworkProfileId};
use net_http3::tls::TlsConfiguration;
use peniko::{Blob, FontData};
use protocol::*;
use render_vello_etalon::{
    CompositorRenderer, GlyphRunShaper, RenderBackendPolicy, ShapedFontRun,
};
use std::{
    fs::File,
    sync::mpsc,
    thread,
    time::Duration,
};
use text_parley::ParleyShapeEngine;

mod private_input;
use private_input::input_thread;
mod private_pipe;
use private_pipe::private_output;

struct ParleyDisplayListShaper {
    engine: ParleyShapeEngine,
}

impl ParleyDisplayListShaper {
    fn new() -> Self {
        Self {
            engine: ParleyShapeEngine::new(),
        }
    }
}

impl GlyphRunShaper for ParleyDisplayListShaper {
    fn shape_run(&mut self, text: &str, font_size_px: f32) -> Vec<ShapedFontRun> {
        let style = TextLayoutStyle {
            font_size_px,
            line_height_px: (font_size_px * 1.25).max(font_size_px),
            ..Default::default()
        };
        let shaped = self.engine.shape_text(text, &style, None);
        let mut out = Vec::new();
        for line in shaped.lines {
            for run in line.runs {
                let blob: Blob<u8> = Blob::from(run.font_bytes.to_vec());
                let font = FontData::new(blob, run.font_index);
                let glyphs = run
                    .glyphs
                    .into_iter()
                    .map(|g| anyrender::Glyph {
                        id: g.glyph_id,
                        x: g.x,
                        y: g.y,
                    })
                    .collect();
                out.push(ShapedFontRun {
                    font,
                    font_size: run.font_size_px,
                    normalized_coords: run.normalized_coords,
                    glyphs,
                });
            }
        }
        out
    }
}

struct WorkerState {
    stamp: RouteStamp,
    sequence: Sequence,
    output: File,
    capture: Option<u64>,
    frame_available: bool,
    failed: bool,
    dimensions: (u32, u32),
    scroll_y: f32,
    focused: bool,
    current_html: String,
    tree: DocumentTree,
}

impl WorkerState {
    fn new(stamp: RouteStamp, output: File) -> Self {
        let initial_html = "<!doctype html><html><body style=\"margin:0;background:#ffffff;\"></body></html>".to_string();
        let tree = parse_html_document(&initial_html);
        Self {
            stamp,
            sequence: Sequence::default(),
            output,
            capture: None,
            frame_available: true,
            failed: false,
            dimensions: (1, 1),
            scroll_y: 0.0,
            focused: false,
            current_html: initial_html,
            tree,
        }
    }

    fn send(&mut self, message: Control) {
        let result = self.sequence.next().and_then(|sequence| {
            write_message(
                &mut self.output,
                &WireMessage::Control(ControlEnvelope {
                    stamp: self.stamp,
                    sequence,
                    message,
                }),
            )
        });
        if result.is_err() {
            self.failed = true;
        }
    }
}

fn fetch_document_html(rt: &tokio::runtime::Runtime, http: &HttpState, target: &str) -> Result<String, String> {
    if target == "about:blank" {
        return Ok("<!doctype html><html><body style=\"margin:0;background:#ffffff;\"></body></html>".to_string());
    }
    if target.starts_with("qualia://") {
        return Ok(format!(
            "<!doctype html><html><body style=\"margin:0;background:#0f172a;color:#e2e8f0;padding:24px;\"><h1>Chora Clean-Room Worker</h1><p>Route: {target}</p></body></html>"
        ));
    }
    let snapshot = http.snapshot();
    let req_headers = vec![
        ("accept".to_string(), DEFAULT_WPT_DOCUMENT_ACCEPT.to_string()),
        (
            "user-agent".to_string(),
            "ChoraWorker/0.1 (Clean-Room Rust; Etalon; +qualia)".to_string(),
        ),
    ];
    rt.block_on(async {
        let mut current = target.to_string();
        for _ in 0..5 {
            let resp = send_http_request(&snapshot, &current, "GET", &req_headers, None)
                .await
                .map_err(|e| format!("HTTP fetch '{current}' failed: {e}"))?;
            if matches!(resp.status, 301 | 302 | 303 | 307 | 308)
                && let Some((_, loc)) = resp
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("location"))
            {
                let base = url::Url::parse(&current).map_err(|e| format!("bad base URL: {e}"))?;
                current = base
                    .join(loc)
                    .map_err(|e| format!("bad redirect '{loc}': {e}"))?
                    .to_string();
                continue;
            }
            let ct = resp
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                .map(|(_, v)| v.as_str());
            let (text, _) = decode_response_text(ct, &resp.body);
            return Ok(text);
        }
        Err(format!("too many redirects fetching '{target}'"))
    })
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let output = private_output()?;
    let input = input_thread();
    let first = input.recv()??;
    let stamp = first.stamp();
    let mut guard = PeerGuard::new(PeerRole::Worker, stamp.session);
    let WireMessage::Control(first) = guard.verify(first)?.into_inner() else {
        return Err(ProtocolError::WrongDirection.into());
    };
    let Control::Initialize {
        profile,
        private_browsing,
    } = first.message
    else {
        return Err(ProtocolError::InvalidMessage.into());
    };
    if stamp.view == 0 || stamp.generation != 0 || stamp.document != 0 || stamp.viewport != 0 {
        return Err(ProtocolError::InvalidMessage.into());
    }

    let mut state = WorkerState::new(stamp, output);
    if profile != ExecutionProfile::TrustedEmbedding || private_browsing {
        state.send(Control::Failed {
            reason: if private_browsing {
                WorkerFailure::Initialization
            } else {
                WorkerFailure::UnsupportedSandbox
            },
        });
        return Ok(());
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let tls = TlsConfiguration::default();
    let http = match HttpState::try_new(NetworkProfileId::Public, &tls) {
        Ok(h) => h,
        Err(_) => {
            state.send(Control::Failed {
                reason: WorkerFailure::Initialization,
            });
            return Ok(());
        }
    };

    let mut measurer = ParleyShapeEngine::new();
    let mut shaper = ParleyDisplayListShaper::new();
    let mut compositor = CompositorRenderer::new(RenderBackendPolicy::CpuOnly);

    state.send(Control::Ready { profile });

    'running: loop {
        for _ in 0..8 {
            let message = match input.try_recv() {
                Ok(message) => message?,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break 'running,
            };
            let WireMessage::Control(envelope) = guard.verify(message)?.into_inner() else {
                return Err(ProtocolError::WrongDirection.into());
            };
            let current = state.stamp;
            let next = envelope.stamp;
            if next.view != current.view {
                return Err(ProtocolError::InvalidMessage.into());
            }
            match envelope.message {
                Control::Shutdown => break 'running,
                Control::Navigate { url }
                    if next.generation
                        == current
                            .generation
                            .checked_add(1)
                            .ok_or(ProtocolError::SequenceExhausted)?
                        && next.viewport == current.viewport
                        && next.document <= current.document =>
                {
                    let parsed = url::Url::parse(&url)?;
                    if !matches!(parsed.scheme(), "https" | "http" | "about" | "qualia") {
                        return Err(ProtocolError::InvalidMessage.into());
                    }
                    state.capture = None;
                    state.scroll_y = 0.0;
                    state.focused = false;
                    let next_doc = current
                        .document
                        .checked_add(1)
                        .ok_or(ProtocolError::SequenceExhausted)?;
                    state.stamp = RouteStamp {
                        document: next_doc,
                        ..next
                    };
                    match fetch_document_html(&rt, &http, parsed.as_str()) {
                        Ok(html) => {
                            state.tree = parse_html_document(&html);
                            state.current_html = html;
                            state.frame_available = true;
                            state.send(Control::Invalidate {
                                reason: ReplyError::Cancelled,
                            });
                        }
                        Err(err) => {
                            let err_html = format!(
                                "<!doctype html><html><body style=\"margin:0;background:#1e1b2e;color:#fca5a5;padding:24px;\"><h1>Navigation Error</h1><p>{err}</p></body></html>"
                            );
                            state.tree = parse_html_document(&err_html);
                            state.current_html = err_html;
                            state.frame_available = true;
                            state.send(Control::Invalidate {
                                reason: ReplyError::Unavailable,
                            });
                        }
                    }
                }
                Control::Resize { width, height }
                    if next.generation == current.generation
                        && next.viewport
                            == current
                                .viewport
                                .checked_add(1)
                                .ok_or(ProtocolError::SequenceExhausted)?
                        && next.document <= current.document =>
                {
                    checked_frame_layout(width, height)?;
                    state.capture = None;
                    state.stamp = RouteStamp {
                        document: current.document,
                        ..next
                    };
                    state.dimensions = (width, height);
                    state.frame_available = true;
                    state.send(Control::Invalidate {
                        reason: ReplyError::Cancelled,
                    });
                }
                Control::Capture { capture_id } if next == current => {
                    if state.capture.replace(capture_id).is_some() {
                        return Err(ProtocolError::Busy.into());
                    }
                }
                Control::InputWheel(event) if next == current => {
                    let dy = if event.delta_is_lines {
                        (event.delta_y as f32) * 32.0
                    } else {
                        event.delta_y as f32
                    };
                    state.scroll_y = (state.scroll_y - dy).max(0.0);
                    state.frame_available = true;
                }
                Control::SetFocus { focused } if next == current => {
                    state.focused = focused;
                }
                Control::InputPointer(_)
                | Control::InputKey(_)
                | Control::InputIme(_)
                | Control::InputWheel(_)
                | Control::SetFocus { .. }
                | Control::Capture { .. }
                | Control::PageReply { .. }
                | Control::Cancel { .. } => {}
                _ => return Err(ProtocolError::InvalidMessage.into()),
            }
        }

        if state.failed {
            break;
        }

        if state.frame_available
            && let Some(capture_id) = state.capture
        {
            let (width, height) = state.dimensions;
            let layout = checked_frame_layout(width, height)?;
            if layout.readback_reservation_bytes > MAX_FRAME_BYTES * 4 {
                return Err(ProtocolError::TooLarge.into());
            }

            let mut styles = DocumentStyleHost::with_media(MediaEnvironment {
                viewport_width_px: width as f32,
                viewport_height_px: height as f32,
                ..MediaEnvironment::default()
            });
            styles.resolve_styles(&mut state.tree, &[]);
            let viewport = LayoutSize {
                width: width as f32,
                height: height as f32,
            };
            let frame_out = layout_and_paint_document(&state.tree, &styles, viewport, &mut measurer);
            let rendered = compositor
                .render_display_list(&frame_out.display_list, Some(&mut shaper), None)
                .map_err(|_| ProtocolError::InvalidDimensions)?;
            if rendered.rgba.len() != layout.rgba_bytes {
                return Err(ProtocolError::InvalidDimensions.into());
            }

            let frame = Frame {
                stamp: state.stamp,
                sequence: state.sequence.next()?,
                capture_id,
                width,
                height,
                rgba: rendered.rgba,
            };
            write_message(&mut state.output, &WireMessage::Frame(frame))?;
            state.capture = None;
            state.frame_available = false;
        }

        thread::park_timeout(Duration::from_millis(10));
    }

    state.send(Control::Stopped);
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Chora clean-room worker stopped: {error}");
        std::process::exit(1);
    }
}
