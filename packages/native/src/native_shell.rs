//! Clean-room `winit` shell, window lifecycle, data-URI net provider, and HTML provider
//! replacing `blitz-shell` and `blitz-html` with zero MPL-2.0 dependencies.

use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use aether_native_dom::Document;
use anyrender::{PaintScene, RenderContext, WindowHandle, WindowRenderer};
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent,
    KeyState, MouseEventButton, MouseEventButtons, PointerCoords, PointerDetails, UiEvent,
};
use blitz_traits::net::{NetError, NetHandler, NetProvider, NetWaker, Request};
use blitz_traits::shell::{ColorScheme, ShellProvider, Viewport};
use keyboard_types::{Code, Key, Location, Modifiers};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowAttributes, WindowId};

use crate::paint_bridge::paint_document_to_scene;

/// Clean-room shell event channel replacing `blitz_shell::BlitzShellEvent`.
pub enum NativeShellEvent {
    Embedder(Box<dyn Any + Send>),
    CloseWindow { window_id: WindowId },
    RedrawWindow { window_id: WindowId },
    WakeUp,
}

impl NativeShellEvent {
    pub fn embedder_event<T: Any + Send>(event: T) -> Self {
        Self::Embedder(Box::new(event))
    }
}

pub type BlitzShellEvent = NativeShellEvent;

/// Clean-room event-loop proxy replacing `blitz_shell::BlitzShellProxy`.
#[derive(Clone)]
pub struct NativeShellProxy {
    winit_proxy: EventLoopProxy,
    tx: Sender<NativeShellEvent>,
}

impl NativeShellProxy {
    pub fn new(winit_proxy: EventLoopProxy) -> (Self, Receiver<NativeShellEvent>) {
        let (tx, rx) = channel();
        (Self { winit_proxy, tx }, rx)
    }

    pub fn send_event(&self, event: NativeShellEvent) {
        let _ = self.tx.send(event);
        self.winit_proxy.wake_up();
    }

    pub fn wake_up(&self) {
        let _ = self.tx.send(NativeShellEvent::WakeUp);
        self.winit_proxy.wake_up();
    }
}

impl NetWaker for NativeShellProxy {
    fn wake(&self, _doc_id: usize) {
        self.wake_up();
    }
}

pub type BlitzShellProxy = NativeShellProxy;

pub struct WindowShellProvider {
    window: Arc<dyn Window>,
    proxy: NativeShellProxy,
}

impl ShellProvider for WindowShellProvider {
    fn request_redraw(&self) {
        self.window.request_redraw();
    }

    fn set_window_title(&self, title: String) {
        self.window.set_title(&title);
    }

    #[allow(deprecated)]
    fn set_ime_enabled(&self, is_enabled: bool) {
        self.window.set_ime_allowed(is_enabled);
    }

    fn request_window_close(&self) {
        self.proxy.send_event(NativeShellEvent::CloseWindow {
            window_id: self.window.id(),
        });
    }

    fn set_window_minimized(&self, minimized: bool) {
        self.window.set_minimized(minimized);
    }

    fn set_window_maximized(&self, maximized: bool) {
        self.window.set_maximized(maximized);
    }

    fn is_window_maximized(&self) -> bool {
        self.window.is_maximized()
    }

    fn set_window_decorations(&self, decorations: bool) {
        self.window.set_decorations(decorations);
    }

    fn drag_window(&self) {
        let _ = self.window.drag_window();
    }
}

struct WinitWindowHandleAdapter(Arc<dyn Window>);

impl winit::raw_window_handle::HasWindowHandle for WinitWindowHandleAdapter {
    fn window_handle(
        &self,
    ) -> Result<
        winit::raw_window_handle::WindowHandle<'_>,
        winit::raw_window_handle::HandleError,
    > {
        self.0.window_handle()
    }
}

impl winit::raw_window_handle::HasDisplayHandle for WinitWindowHandleAdapter {
    fn display_handle(
        &self,
    ) -> Result<
        winit::raw_window_handle::DisplayHandle<'_>,
        winit::raw_window_handle::HandleError,
    > {
        self.0.display_handle()
    }
}

pub struct WindowConfig<R: WindowRenderer> {
    pub doc: Box<dyn Document>,
    pub renderer: R,
    pub attributes: WindowAttributes,
}

impl<R: WindowRenderer> WindowConfig<R> {
    pub fn with_attributes(
        doc: Box<dyn Document>,
        renderer: R,
        attributes: WindowAttributes,
    ) -> Self {
        Self {
            doc,
            renderer,
            attributes,
        }
    }
}

pub struct NativeView<R: WindowRenderer> {
    pub doc: Box<dyn Document>,
    pub renderer: R,
    pub window: Arc<dyn Window>,
    pub is_visible: bool,
    proxy: NativeShellProxy,
    cursor_pos: (f32, f32),
    modifiers: Modifiers,
    buttons: MouseEventButtons,
    paint_cx: crate::paint_bridge::PaintTextCache,
    last_titlebar_click: Option<std::time::Instant>,
}

pub type View<R> = NativeView<R>;

impl<R: WindowRenderer + Clone> NativeView<R> {
    pub fn init(
        mut config: WindowConfig<R>,
        event_loop: &dyn ActiveEventLoop,
        proxy: &NativeShellProxy,
    ) -> Self {
        let window: Arc<dyn Window> = Arc::from(
            event_loop
                .create_window(config.attributes)
                .expect("failed to create native winit window"),
        );
        let shell: Arc<dyn ShellProvider> = Arc::new(WindowShellProvider {
            window: Arc::clone(&window),
            proxy: proxy.clone(),
        });
        let size = window.surface_size();
        let scale = window.scale_factor() as f32;
        {
            let mut doc_guard = config.doc.inner_mut();
            doc_guard.set_shell_provider(shell);
            doc_guard.set_viewport(Viewport::new(
                size.width.max(1),
                size.height.max(1),
                scale.max(0.5),
                ColorScheme::Light,
            ));
        }

        Self {
            doc: config.doc,
            renderer: config.renderer,
            window,
            is_visible: true,
            proxy: proxy.clone(),
            cursor_pos: (0.0, 0.0),
            modifiers: Modifiers::empty(),
            buttons: MouseEventButtons::None,
            paint_cx: crate::paint_bridge::PaintTextCache::new(),
            last_titlebar_click: None,
        }
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn downcast_doc_mut<T: Document>(&mut self) -> &mut T {
        self.doc
            .as_any_mut()
            .downcast_mut::<T>()
            .expect("document downcast failed")
    }

    pub fn resume(&mut self) {
        let size = self.window.surface_size();
        let w = size.width.max(1);
        let h = size.height.max(1);
        let handle: Arc<dyn WindowHandle> = Arc::new(WinitWindowHandleAdapter(Arc::clone(&self.window)));
        let proxy = self.proxy.clone();
        let window_id = self.window.id();
        self.renderer.resume(handle, w, h, move || {
            proxy.send_event(NativeShellEvent::RedrawWindow { window_id });
        });
        let _ = self.renderer.complete_resume();
        let mut guard = self.doc.inner_mut();
        for (_, widget) in guard.widgets_mut() {
            widget.can_create_surfaces(&mut self.renderer as &mut dyn RenderContext);
        }
    }

    pub fn suspend(&mut self) {
        {
            let mut guard = self.doc.inner_mut();
            for (_, widget) in guard.widgets_mut() {
                widget.destroy_surfaces();
            }
        }
        self.renderer.suspend();
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    pub fn poll(&mut self) -> bool {
        let changed = self.doc.poll(None);
        if changed {
            self.window.request_redraw();
        }
        changed
    }

    pub fn handle_window_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::SurfaceResized(PhysicalSize { width, height }) => {
                let w = width.max(1);
                let h = height.max(1);
                if self.renderer.is_active() {
                    self.renderer.set_size(w, h);
                }
                let scale = self.window.scale_factor() as f32;
                {
                    let mut guard = self.doc.inner_mut();
                    let scheme = guard.viewport().color_scheme;
                    guard.set_viewport(Viewport::new(w, h, scale.max(0.5), scheme));
                }
                for _ in 0..4 {
                    if !self.doc.poll(None) {
                        break;
                    }
                }
                self.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let size = self.window.surface_size();
                let mut guard = self.doc.inner_mut();
                let scheme = guard.viewport().color_scheme;
                guard.set_viewport(Viewport::new(
                    size.width.max(1),
                    size.height.max(1),
                    (scale_factor as f32).max(0.5),
                    scheme,
                ));
                self.window.request_redraw();
            }
            WindowEvent::PointerMoved { position, .. } => {
                let scale = self.window.scale_factor() as f32;
                let lx = position.x as f32 / scale.max(0.5);
                let ly = position.y as f32 / scale.max(0.5);
                self.cursor_pos = (lx, ly);
                let prev_hover = self.doc.inner().get_hover_node_id();
                self.doc
                    .handle_ui_event(UiEvent::PointerMove(self.make_pointer(
                        lx,
                        ly,
                        MouseEventButton::Main,
                    )));
                let next_hover = self.doc.inner().get_hover_node_id();
                if prev_hover != next_hover || !self.buttons.is_empty() {
                    self.doc.poll(None);
                    self.window.request_redraw();
                }
            }
            WindowEvent::PointerButton {
                state,
                button,
                position,
                ..
            } => {
                let scale = self.window.scale_factor() as f32;
                let lx = position.x as f32 / scale.max(0.5);
                let ly = position.y as f32 / scale.max(0.5);
                self.cursor_pos = (lx, ly);
                let btn = button
                    .mouse_button()
                    .map(map_mouse_button)
                    .unwrap_or(MouseEventButton::Main);
                let bit = match btn {
                    MouseEventButton::Main => MouseEventButtons::Primary,
                    MouseEventButton::Secondary => MouseEventButtons::Secondary,
                    MouseEventButton::Auxiliary => MouseEventButtons::Auxiliary,
                    MouseEventButton::Fourth => MouseEventButtons::Fourth,
                    MouseEventButton::Fifth => MouseEventButtons::Fifth,
                };
                match state {
                    ElementState::Pressed => {
                        self.buttons |= bit;
                        if btn == MouseEventButton::Main && ly <= 38.0 {
                            let hit_interactive = self
                                .doc
                                .inner()
                                .hit(lx, ly)
                                .and_then(|h| {
                                    self.doc
                                        .inner()
                                        .get_node(h.node_id)
                                        .and_then(|n| n.element_data())
                                        .map(|e| {
                                            matches!(
                                                e.name.local.as_ref(),
                                                "button" | "input" | "a" | "textarea"
                                            )
                                        })
                                })
                                .unwrap_or(false);
                            if !hit_interactive {
                                let now = std::time::Instant::now();
                                if let Some(prev) = self.last_titlebar_click
                                    && now.duration_since(prev).as_millis() <= 350
                                {
                                    self.window.set_maximized(!self.window.is_maximized());
                                    self.last_titlebar_click = None;
                                } else {
                                    self.last_titlebar_click = Some(now);
                                }
                            }
                        }
                        self.doc
                            .handle_ui_event(UiEvent::PointerDown(self.make_pointer(lx, ly, btn)));
                    }
                    ElementState::Released => {
                        self.buttons &= !bit;
                        self.doc
                            .handle_ui_event(UiEvent::PointerUp(self.make_pointer(lx, ly, btn)));
                    }
                }
                for _ in 0..4 {
                    if !self.doc.poll(None) {
                        break;
                    }
                }
                self.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (f64::from(x) * 20.0, f64::from(y) * 20.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y),
                    _ => (0.0, 0.0),
                };
                self.doc.handle_ui_event(UiEvent::Wheel(BlitzWheelEvent {
                    delta: BlitzWheelDelta::Pixels(dx, dy),
                    element: blitz_traits::events::Point::default(),
                    coords: PointerCoords {
                        page_x: self.cursor_pos.0,
                        page_y: self.cursor_pos.1,
                        screen_x: self.cursor_pos.0,
                        screen_y: self.cursor_pos.1,
                        client_x: self.cursor_pos.0,
                        client_y: self.cursor_pos.1,
                    },
                    buttons: self.buttons,
                    mods: self.modifiers,
                }));
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(new_mods) => {
                let st = new_mods.state();
                let mut m = Modifiers::empty();
                if st.shift_key() {
                    m |= Modifiers::SHIFT;
                }
                if st.control_key() {
                    m |= Modifiers::CONTROL;
                }
                if st.alt_key() {
                    m |= Modifiers::ALT;
                }
                if st.meta_key() {
                    m |= Modifiers::META;
                }
                self.modifiers = m;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let (mapped_key, mapped_code) = map_winit_key(&event.logical_key);
                let ke = BlitzKeyEvent {
                    key: mapped_key,
                    code: mapped_code,
                    modifiers: self.modifiers,
                    location: Location::Standard,
                    is_auto_repeating: event.repeat,
                    is_composing: false,
                    state: match event.state {
                        ElementState::Pressed => KeyState::Pressed,
                        ElementState::Released => KeyState::Released,
                    },
                    text: event.text.map(|t| t.as_str().into()),
                };
                let ui_ev = match event.state {
                    ElementState::Pressed => UiEvent::KeyDown(ke),
                    ElementState::Released => UiEvent::KeyUp(ke),
                };
                self.doc.handle_ui_event(ui_ev);
                for _ in 0..4 {
                    if !self.doc.poll(None) {
                        break;
                    }
                }
                self.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                for _ in 0..4 {
                    if !self.doc.poll(None) {
                        break;
                    }
                }
                if !self.renderer.is_active() {
                    let _ = self.renderer.complete_resume();
                }
                if self.renderer.is_active() {
                    {
                        let mut doc = self.doc.inner_mut();
                        doc.resolve(0.0);
                    }
                    let mut doc = self.doc.inner_mut();
                    let scale = f64::from(doc.viewport().scale());
                    let paint_cx = &mut self.paint_cx;
                    self.renderer.render(|scene| {
                        scene.reset();
                        paint_document_to_scene(scene, &mut doc, scale, paint_cx);
                    });
                }
            }
            _ => {}
        }
    }

    fn make_pointer(&self, x: f32, y: f32, button: MouseEventButton) -> BlitzPointerEvent {
        BlitzPointerEvent {
            id: BlitzPointerId::Mouse,
            is_primary: true,
            coords: PointerCoords {
                page_x: x,
                page_y: y,
                screen_x: x,
                screen_y: y,
                client_x: x,
                client_y: y,
            },
            button,
            buttons: self.buttons,
            mods: self.modifiers,
            details: PointerDetails::default(),
            element: blitz_traits::events::Point::default(),
            active_pointers: Default::default(),
        }
    }
}

fn map_winit_key(logical: &winit::keyboard::Key) -> (Key, Code) {
    use keyboard_types::NamedKey as KtNamed;
    use winit::keyboard::{Key as WKey, NamedKey as WNamed};
    match logical {
        WKey::Named(WNamed::Enter) => (Key::Named(KtNamed::Enter), Code::Enter),
        WKey::Named(WNamed::Backspace) => (Key::Named(KtNamed::Backspace), Code::Backspace),
        WKey::Named(WNamed::Delete) => (Key::Named(KtNamed::Delete), Code::Delete),
        WKey::Named(WNamed::Tab) => (Key::Named(KtNamed::Tab), Code::Tab),
        WKey::Named(WNamed::Escape) => (Key::Named(KtNamed::Escape), Code::Escape),
        WKey::Character(s) if s.as_str() == " " => (Key::Character(" ".into()), Code::Space),
        WKey::Named(WNamed::ArrowLeft) => (Key::Named(KtNamed::ArrowLeft), Code::ArrowLeft),
        WKey::Named(WNamed::ArrowRight) => (Key::Named(KtNamed::ArrowRight), Code::ArrowRight),
        WKey::Named(WNamed::ArrowUp) => (Key::Named(KtNamed::ArrowUp), Code::ArrowUp),
        WKey::Named(WNamed::ArrowDown) => (Key::Named(KtNamed::ArrowDown), Code::ArrowDown),
        WKey::Named(WNamed::Home) => (Key::Named(KtNamed::Home), Code::Home),
        WKey::Named(WNamed::End) => (Key::Named(KtNamed::End), Code::End),
        WKey::Character(s) => (Key::Character(s.as_str().into()), Code::Unidentified),
        _ => (Key::Named(KtNamed::Unidentified), Code::Unidentified),
    }
}

fn map_mouse_button(b: MouseButton) -> MouseEventButton {
    match b {
        MouseButton::Left => MouseEventButton::Main,
        MouseButton::Right => MouseEventButton::Secondary,
        MouseButton::Middle => MouseEventButton::Auxiliary,
        MouseButton::Back => MouseEventButton::Fourth,
        MouseButton::Forward => MouseEventButton::Fifth,
        _ => MouseEventButton::Main,
    }
}

pub struct NativeApplication<R: WindowRenderer> {
    pub proxy: NativeShellProxy,
    pub event_queue: Receiver<NativeShellEvent>,
    pub pending_windows: Vec<WindowConfig<R>>,
    pub windows: HashMap<WindowId, NativeView<R>>,
}

pub type BlitzApplication<R> = NativeApplication<R>;

impl<R: WindowRenderer + Clone> NativeApplication<R> {
    pub fn new(proxy: NativeShellProxy, event_queue: Receiver<NativeShellEvent>) -> Self {
        Self {
            proxy,
            event_queue,
            pending_windows: Vec::new(),
            windows: HashMap::new(),
        }
    }

    pub fn add_window(&mut self, config: WindowConfig<R>) {
        self.pending_windows.push(config);
    }

    #[cfg(target_os = "macos")]
    pub fn macos_handler(
        &mut self,
    ) -> Option<&mut dyn winit::platform::macos::ApplicationHandlerExtMacOS> {
        None
    }

    pub fn resumed(&mut self, _event_loop: &dyn ActiveEventLoop) {}

    pub fn suspended(&mut self, _event_loop: &dyn ActiveEventLoop) {
        for view in self.windows.values_mut() {
            view.suspend();
        }
    }

    pub fn destroy_surfaces(&mut self, _event_loop: &dyn ActiveEventLoop) {
        for view in self.windows.values_mut() {
            view.suspend();
        }
    }

    pub fn about_to_wait(&mut self, _event_loop: &dyn ActiveEventLoop) {
        for view in self.windows.values_mut() {
            view.poll();
        }
    }

    pub fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        for view in self.windows.values_mut() {
            view.resume();
        }
        let pending = std::mem::take(&mut self.pending_windows);
        for config in pending {
            let mut view = NativeView::init(config, event_loop, &self.proxy);
            view.resume();
            view.request_redraw();
            self.windows.insert(view.window_id(), view);
        }
    }

    pub fn new_events(&mut self, _event_loop: &dyn ActiveEventLoop, _cause: winit::event::StartCause) {}

    pub fn window_event(
        &mut self,
        _event_loop: &dyn ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if let Some(view) = self.windows.get_mut(&window_id) {
            view.handle_window_event(event);
        }
    }

    pub fn handle_blitz_shell_event(
        &mut self,
        _event_loop: &dyn ActiveEventLoop,
        event: NativeShellEvent,
    ) {
        match event {
            NativeShellEvent::RedrawWindow { window_id } => {
                if let Some(view) = self.windows.get_mut(&window_id) {
                    view.request_redraw();
                }
            }
            NativeShellEvent::WakeUp
            | NativeShellEvent::CloseWindow { .. }
            | NativeShellEvent::Embedder(_) => {}
        }
    }
}

/// Clean-room `data:` URI provider backed by `data-url` (`MIT OR Apache-2.0`).
pub struct DataUriNetProvider;

impl DataUriNetProvider {
    pub fn shared(_waker: Option<Arc<dyn NetWaker>>) -> Arc<dyn NetProvider> {
        Arc::new(Self)
    }
}

impl NetProvider for DataUriNetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url_str = request.url.to_string();
        if request.url.scheme() != "data" {
            handler.failed(url_str, NetError::Unavailable);
            return;
        }
        match data_url::DataUrl::process(&url_str)
            .ok()
            .and_then(|du| du.decode_to_vec().ok())
        {
            Some((bytes, _fragment)) => handler.bytes(url_str, bytes.into()),
            None => handler.failed(url_str, NetError::Transport("invalid data URL".into())),
        }
    }
}

/// Clean-room HTML parser marker backed by `dom-core` (`html5ever`).
pub struct HtmlProvider;

#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::OnceLock<android_activity::AndroidApp> =
    std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub fn set_android_app(app: android_activity::AndroidApp) {
    let _ = ANDROID_APP.set(app);
}

#[cfg(target_os = "android")]
pub fn current_android_app() -> android_activity::AndroidApp {
    ANDROID_APP
        .get()
        .expect("AndroidApp has not been set via set_android_app")
        .clone()
}
