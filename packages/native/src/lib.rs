// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0

#![cfg_attr(docsrs, feature(doc_cfg))]

//! Native window renderer for the **Aether toolkit**.
//!
//! Aether is a QualiaDB-native GUI toolkit (the Dioxus / Tauri analogue for
//! Webizen apps). This crate is not Webizen, not QualiaDB, and not a shipped
//! application. Host apps (`webizen-os-shell`, Synth operator UI, later Qaps)
//! consume it. Do not ship Aether window titles, tray items, or default icons
//! as product identity.
//!
//! Two webs: this crate paints **human-centric** native RSX (QualiaDB/VibeScript
//! hosts). **Chora** in Qualia is the spatial commons canvas, not this renderer.
//! Old-web https is the Webizen Web Browser Qap, using the Servo-derived MPL
//! engine as a copied-frame worker (`feature = "chora"` is a code id, B1b).
//! Not WebView, not Wry. B1a leaves that feature **off**. `Document::eval` may
//! remain `NoOpDocument`.
//!
//! ## Feature flags
//!  - `default`: Enables the features listed below.
//!  - `accessibility`: Enables [`accesskit`](https://docs.rs/accesskit/latest/accesskit/) accessibility support.
//!  - `hot-reload`: Enables hot-reloading of Aether RSX.
//!  - `menu`: Enables the [`muda`](https://docs.rs/muda/latest/muda/) menubar.
//!  - `tracing`: Enables tracing support.

mod aether_application;
mod aether_renderer;
mod assets;
#[cfg(all(feature = "chora", not(target_arch = "wasm32")))]
pub mod chora_frame;
mod config;
#[cfg(all(feature = "chora", not(target_arch = "wasm32")))]
pub use aether_chora_client;
mod contexts;
pub mod emf_hud_substrate;
mod event_handlers;
mod hooks;
mod link_handler;
pub mod live_polish;
pub mod native_shell;
pub mod paint_bridge;
pub mod viewport;
mod window_role;

#[cfg(feature = "prelude")]
pub mod prelude;

#[doc(inline)]
pub use aether_native_dom::*;
#[cfg(all(feature = "net", not(target_arch = "wasm32")))]
use blitz_traits::net::NetProvider;

pub use aether_application::{AetherNativeApplication, AetherNativeEvent};
#[cfg(all(feature = "gpu-cpu-fallback", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub use aether_renderer::FallbackScenePainter;
pub use aether_renderer::{
    AetherNativeWindowRenderer, RendererFallbackPolicy, RendererHealth, RendererOptions,
};
use assets::AetherNativeNetProvider;
pub use assets::AssetAccess;
pub use contexts::{NativeAppHandle, use_native_app};
pub use window_role::{WindowClosePolicy, WindowRole};
pub use aether_document::vibe_host::{
    UnconfiguredVibeScriptHost, VibeEntrypointCall, VibeModuleId, VibeModuleRegistration,
    VibeScriptHost, VibeScriptHostContext, VibeScriptHostError, provide_vibe_script_host,
    try_vibe_script_host, vibe_script_host,
};

#[doc(inline)]
pub use anyrender::CompositeAlphaMode;
#[doc(inline)]
pub use peniko::Color;

#[cfg(target_os = "android")]
#[cfg_attr(docsrs, doc(cfg(target_os = "android")))]
/// Set the current [`AndroidApp`](android_activity::AndroidApp).
pub fn set_android_app(app: android_activity::AndroidApp) {
    native_shell::set_android_app(app);
}

#[cfg(target_os = "android")]
#[cfg_attr(docsrs, doc(cfg(target_os = "android")))]
/// Get the current [`AndroidApp`](android_activity::AndroidApp).
/// This will panic if the android activity has not been setup with [`set_android_app`].
pub fn current_android_app() -> android_activity::AndroidApp {
    native_shell::current_android_app()
}

#[cfg(target_os = "android")]
#[cfg_attr(docsrs, doc(cfg(target_os = "android")))]
pub use android_activity::AndroidApp;

#[cfg(any(feature = "vello", feature = "vello-hybrid"))]
pub use {
    aether_renderer::{Features, Limits},
    etalon_context::DeviceHandle,
};

pub use config::Config;
pub use emf_hud_substrate::{
    EmfFieldCell, EtalonEmfUiSubstrate, HudEmfStandpoint, HudEpistemicClass, HudVertex,
    MAX_EMF_CELLS, MAX_UI_NODES, UiLayoutTree,
};
pub use event_handlers::WinitEventHandlerId;
pub use hooks::{document_zoom, set_document_zoom, use_back_button, use_window_event};
#[cfg(any(feature = "vello", feature = "vello-hybrid"))]
pub use viewport::EtalonFrameContext;
pub use viewport::{
    EtalonSurfaceDelegate, EtalonSurfaceError, EtalonSurfaceWidget, EtalonVectorDelegate,
    EtalonVectorFrame, EtalonVectorWidget, EtalonViewportState, RenderOutcome,
};
pub use winit;
pub use winit::dpi::{LogicalSize, PhysicalSize};
pub use winit::window::WindowAttributes;

use aether_core::{ComponentFunction, Element, VirtualDom, consume_context, use_hook};
use link_handler::AetherNativeNavigationProvider;
use native_shell::{BlitzShellEvent, BlitzShellProxy, HtmlProvider, WindowConfig};
use std::any::Any;
use std::sync::Arc;
use winit::{
    error::EventLoopError,
    event_loop::{ControlFlow, EventLoop},
    raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
    window::Window,
};

pub fn use_window() -> Arc<dyn Window> {
    use_hook(consume_context::<Arc<dyn Window>>)
}

pub fn use_raw_window_handle() -> RawWindowHandle {
    use_hook(|| {
        consume_context::<Arc<dyn Window>>()
            .window_handle()
            .unwrap()
            .as_raw()
    })
}

/// A returned failure while creating or running a native application.
///
/// These variants preserve the underlying error and the launch stage. They do
/// not represent panics inside application callbacks, window creation, or GPU
/// initialization; see [`try_launch_cfg_with_props`] for the remaining limits.
#[derive(Debug)]
#[non_exhaustive]
pub enum LaunchError {
    /// Failed to create the networking runtime (`net` on native targets).
    Runtime(std::io::Error),
    /// Winit returned an error while creating the event loop.
    EventLoopCreation(EventLoopError),
    /// Winit returned an error while running the application.
    EventLoopRun(EventLoopError),
}

impl std::fmt::Display for LaunchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Runtime(error) => {
                write!(f, "failed to create native networking runtime: {error}")
            }
            Self::EventLoopCreation(error) => {
                write!(f, "failed to create native event loop: {error}")
            }
            Self::EventLoopRun(error) => write!(f, "native event loop failed: {error}"),
        }
    }
}

impl std::error::Error for LaunchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Runtime(error) => Some(error),
            Self::EventLoopCreation(error) | Self::EventLoopRun(error) => Some(error),
        }
    }
}

// Equivalent to Blitz's default builder setup, with its build error preserved.
// Keep Android activity forwarding and Wait control flow aligned with Blitz.
fn try_create_default_event_loop() -> Result<EventLoop, LaunchError> {
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        builder.with_android_app(current_android_app());
    }
    let event_loop = builder.build().map_err(LaunchError::EventLoopCreation)?;
    event_loop.set_control_flow(ControlFlow::Wait);
    Ok(event_loop)
}

/// Launch an interactive HTML/CSS renderer driven by the Aether virtualdom.
///
/// Panics on returned launch errors. Use [`try_launch`] to handle those errors.
pub fn launch(app: fn() -> Element) {
    launch_cfg(app, vec![], vec![])
}

/// Launch an application, returning runtime and event-loop errors.
///
/// See [`try_launch_cfg_with_props`] for platform and panic limitations.
pub fn try_launch(app: fn() -> Element) -> Result<(), LaunchError> {
    try_launch_cfg(app, vec![], vec![])
}

/// Launch with contexts and configuration, panicking on returned launch errors.
pub fn launch_cfg(
    app: fn() -> Element,
    contexts: Vec<Box<dyn Fn() -> Box<dyn Any> + Send + Sync>>,
    cfg: Vec<Box<dyn Any>>,
) {
    launch_cfg_with_props(app, (), contexts, cfg)
}

/// Launch with contexts and configuration, returning runtime/event-loop errors.
///
/// See [`try_launch_cfg_with_props`] for platform and panic limitations.
pub fn try_launch_cfg(
    app: fn() -> Element,
    contexts: Vec<Box<dyn Fn() -> Box<dyn Any> + Send + Sync>>,
    cfg: Vec<Box<dyn Any>>,
) -> Result<(), LaunchError> {
    try_launch_cfg_with_props(app, (), contexts, cfg)
}

// todo: props shouldn't have the clone bound - should try and match aether-desktop behavior
/// Launch with component props, panicking on returned launch errors.
pub fn launch_cfg_with_props<P: Clone + 'static, M: 'static>(
    app: impl ComponentFunction<P, M>,
    props: P,
    contexts: Vec<Box<dyn Fn() -> Box<dyn Any> + Send + Sync>>,
    configs: Vec<Box<dyn Any>>,
) {
    try_launch_cfg_with_props(app, props, contexts, configs)
        .expect("failed to launch Aether native application")
}

/// Launch with component props, returning failures exposed by the underlying APIs.
///
/// Returns [`LaunchError`] for event-loop creation, native networking-runtime
/// creation, and event-loop execution errors. The normal return behavior follows
/// Winit's platform event loop; on some targets control never returns to the caller.
/// On the web, returning success only means the event handler was registered;
/// subsequent asynchronous window or rendering failures are not returned here.
///
/// # Panics
///
/// Winit's main-thread requirements still apply. Android callers must first set
/// the activity with `set_android_app` (available on Android). Upstream window
/// and GPU initialization APIs can panic rather than return errors, and component
/// or context callbacks can also panic. Those failures are not converted into
/// [`LaunchError`]. This API does not provide device recovery or report deferred
/// GPU initialization failures through its return value.
pub fn try_launch_cfg_with_props<P: Clone + 'static, M: 'static>(
    app: impl ComponentFunction<P, M>,
    props: P,
    contexts: Vec<Box<dyn Fn() -> Box<dyn Any> + Send + Sync>>,
    configs: Vec<Box<dyn Any>>,
) -> Result<(), LaunchError> {
    try_run_vdom(VirtualDom::new_with_props(app, props), contexts, configs)
}

/// Launch with a single-use startup closure and non-cloneable props.
///
/// The closure builds the root once. Put reactive rendering in the child
/// components it returns so their usual rerender lifecycle is preserved.
pub fn try_launch_cfg_once<P: 'static>(
    app: impl FnOnce(P) -> Element + 'static,
    props: P,
    contexts: Vec<Box<dyn Fn() -> Box<dyn Any> + Send + Sync>>,
    configs: Vec<Box<dyn Any>>,
) -> Result<(), LaunchError> {
    type Startup = std::rc::Rc<std::cell::RefCell<Option<Box<dyn FnOnce() -> Element>>>>;
    fn root() -> Element {
        let startup = consume_context::<Startup>();
        use_hook(|| {
            let render = startup.borrow_mut().take();
            render.map_or_else(aether_core::VNode::empty, |render| render())
        })
    }
    let vdom = VirtualDom::new(root);
    let startup: Startup =
        std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(move || app(props)))));
    vdom.provide_root_context(startup);
    try_run_vdom(vdom, contexts, configs)
}

fn try_run_vdom(
    mut vdom: VirtualDom,
    contexts: Vec<Box<dyn Fn() -> Box<dyn Any> + Send + Sync>>,
    configs: Vec<Box<dyn Any>>,
) -> Result<(), LaunchError> {
    // Macro to attempt to downcast a type out of a Box<dyn Any>
    macro_rules! try_read_config {
        ($input:ident, $store:ident, $kind:ty) => {
            // Try to downcast the Box<dyn Any> to type $kind
            match $input.downcast::<$kind>() {
                // If the type matches then write downcast value to variable $store
                Ok(value) => {
                    $store = Some(*value);
                    continue;
                }
                // Else extract the original Box<dyn Any> value out of the error type
                // and return it so that we can try again with a different type.
                Err(cfg) => cfg,
            }
        };
    }

    // Read config values
    #[cfg(any(feature = "vello", feature = "vello-hybrid"))]
    let (mut features, mut limits) = (None, None);
    let mut window_attributes = None;
    let mut config = None;
    for mut cfg in configs {
        #[cfg(any(feature = "vello", feature = "vello-hybrid"))]
        {
            cfg = try_read_config!(cfg, features, Features);
            cfg = try_read_config!(cfg, limits, Limits);
        }
        cfg = try_read_config!(cfg, window_attributes, WindowAttributes);
        cfg = try_read_config!(cfg, config, Config);
        let _ = cfg;
    }

    let mut config = config.unwrap_or_default();
    if let Some(window_attributes) = window_attributes {
        config.window_attributes = window_attributes;
    }
    let event_loop = try_create_default_event_loop()?;
    let winit_proxy = event_loop.create_proxy();
    let (proxy, event_queue) = BlitzShellProxy::new(winit_proxy);

    // Turn on the runtime and enter it
    #[cfg(feature = "net")]
    #[cfg(not(target_arch = "wasm32"))]
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(LaunchError::Runtime)?;
    #[cfg(feature = "net")]
    #[cfg(not(target_arch = "wasm32"))]
    let _guard = rt.enter();

    // Setup hot-reloading if enabled.
    #[cfg(all(feature = "hot-reload", debug_assertions))]
    #[cfg(not(target_arch = "wasm32"))]
    {
        let proxy = proxy.clone();
        aether_devtools::connect(move |event| {
            let dxn_event = AetherNativeEvent::DevserverEvent(event);
            proxy.send_event(BlitzShellEvent::embedder_event(dxn_event));
        })
    }

    for context in contexts {
        vdom.insert_any_root_context(context());
    }

    let options = RendererOptions {
        #[cfg(any(feature = "vello", feature = "vello-hybrid"))]
        features,
        #[cfg(any(feature = "vello", feature = "vello-hybrid"))]
        limits,
        ..RendererOptions::default()
    };
    let config = build_window(vdom, config, &proxy, options);
    let application = AetherNativeApplication::new(proxy, event_queue, config);
    event_loop
        .run_app(application)
        .map_err(LaunchError::EventLoopRun)
}

pub(crate) fn build_window(
    vdom: VirtualDom,
    config: Config,
    proxy: &BlitzShellProxy,
    mut options: RendererOptions,
) -> WindowConfig<AetherNativeWindowRenderer> {
    let (attributes, alpha_mode, base_color) =
        config.role.apply_to_attributes(config.window_attributes);
    options.alpha_mode = config.alpha_mode.or(alpha_mode);
    options.base_color = config.base_color.or(base_color);
    options.fallback_policy = config.fallback_policy;
    vdom.provide_root_context(config.close_policy);

    #[cfg(all(feature = "net", not(target_arch = "wasm32")))]
    let net_provider = {
        let net_waker = Some(Arc::new(proxy.clone()) as _);
        let inner_net_provider = Arc::new(blitz_net::Provider::new(net_waker));
        vdom.provide_root_context(Arc::clone(&inner_net_provider));

        Arc::new(
            AetherNativeNetProvider::with_inner(proxy.clone(), inner_net_provider as _)
                .with_asset_access(config.asset_access)
                .with_asset_max_bytes(config.asset_max_bytes),
        ) as Arc<dyn NetProvider>
    };

    #[cfg(any(not(feature = "net"), target_arch = "wasm32"))]
    let net_provider = AetherNativeNetProvider::shared_with_access(
        proxy.clone(),
        config.asset_access,
        config.asset_max_bytes,
    );

    vdom.provide_root_context(Arc::clone(&net_provider));

    #[cfg(feature = "html")]
    let html_parser_provider = {
        let html_parser = Arc::new(HtmlProvider) as Arc<dyn Any + Send + Sync>;
        vdom.provide_root_context(Arc::clone(&html_parser));
        Some(html_parser)
    };
    #[cfg(not(feature = "html"))]
    let html_parser_provider = None;

    let navigation_provider = Some(Arc::new(AetherNativeNavigationProvider) as _);

    // Create document + window from the baked virtualdom
    let doc = AetherDocument::new(
        vdom,
        DocumentConfig {
            net_provider: Some(net_provider),
            html_parser_provider,
            navigation_provider,
            font_ctx: config.font_ctx,
            ..Default::default()
        },
    );
    let renderer = AetherNativeWindowRenderer::with_options(options);
    WindowConfig::with_attributes(Box::new(doc), renderer, attributes)
}
