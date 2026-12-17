//! Clean-room DOM/CSS/Layout document backing `aether-native-dom` via
//! `dom-core`, `css-cascade`, `layout-fc`, and `css-layout-bridge` (zero `blitz-dom` / `stylo`).

use std::any::Any;
use std::cell::{Ref, RefCell, RefMut};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context as TaskContext, Waker};

use anyrender::{RenderContext, Scene};
use blitz_traits::events::{
    BlitzBeforeInputEvent, BlitzImeEvent, BlitzInputEvent, BlitzPointerEvent, BlitzPointerId,
    BlitzResizeEvent, DomEvent, DomEventData, EventState, MouseEventButton, MouseEventButtons,
    Point, PointerCoords, PointerDetails, UiEvent,
};
use blitz_traits::navigation::NavigationProvider;
use blitz_traits::net::NetProvider;
use blitz_traits::shell::{DummyShellProvider, ShellProvider, Viewport};
use browser_abi::dom::{ElementState, NodeId as AbiNodeId};
use browser_abi::layout::{DisplayList, LayoutBox, LayoutPoint, LayoutRect, LayoutSize};
use css_cascade::computed::ResolvedStyle;
use css_cascade::media_supports::{ColorSchemePreference, MediaEnvironment};
use css_selectors::{MatchContext, parse_selector_list, query_selector_document};
use dom_core::{DocumentStyleHost, DocumentTree, NodeKind, parse_html_fragment};
use keyboard_types::Modifiers;
use layout_fc::text::ParleyTextMeasurer;

pub use blitz_traits::node_id::NodeId;

#[inline]
pub(crate) fn to_abi_node(id: NodeId) -> AbiNodeId {
    AbiNodeId(id.as_u64())
}

#[inline]
pub(crate) fn from_abi_node(id: AbiNodeId) -> NodeId {
    NodeId::from_u64(id.0)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LocalName(pub String);

impl LocalName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for LocalName {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl Deref for LocalName {
    type Target = str;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl PartialEq<str> for LocalName {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for LocalName {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Namespace(pub String);

impl From<&str> for Namespace {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl Deref for Namespace {
    type Target = str;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct QualName {
    pub prefix: Option<String>,
    pub ns: Namespace,
    pub local: LocalName,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub name: QualName,
    pub value: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollBehavior {
    #[default]
    Instant,
    Smooth,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollLogicalPosition {
    #[default]
    Nearest,
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClientBoundingRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitResult {
    pub node_id: NodeId,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IntrinsicSizes {
    pub min_content: f32,
    pub max_content: f32,
}

pub type ComputedStyles = ResolvedStyle;

/// Lightweight clean-room font context placeholder for API compatibility.
#[derive(Clone, Debug, Default)]
pub struct FontContext;

pub fn build_single_font_ctx(_font_bytes: &[u8]) -> FontContext {
    FontContext
}

/// Custom widget trait painted into `anyrender::Scene`.
pub trait Widget: 'static {
    fn can_create_surfaces(&mut self, _context: &mut dyn RenderContext) {}
    fn disconnected(&mut self) {}
    fn destroy_surfaces(&mut self) {}
    fn requires_redraw(&self) -> bool {
        false
    }
    fn handle_event(&mut self, _event: &UiEvent) {}
    fn focus_changed(&mut self, _focused: bool) {}
    fn intrinsic_sizes(&self) -> IntrinsicSizes {
        IntrinsicSizes::default()
    }
    fn paint(
        &mut self,
        context: &mut dyn RenderContext,
        styles: &ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Scene;
}

/// Configuration used to initialize a [`CleanRoomDocument`] (`BaseDocument`).
#[derive(Default)]
pub struct DocumentConfig {
    pub viewport: Option<Viewport>,
    pub base_url: Option<String>,
    pub net_provider: Option<Arc<dyn NetProvider>>,
    pub html_parser_provider: Option<Arc<dyn Any + Send + Sync>>,
    pub navigation_provider: Option<Arc<dyn NavigationProvider>>,
    pub font_ctx: Option<FontContext>,
    pub shell_provider: Option<Arc<dyn ShellProvider>>,
}

pub enum DocGuard<'a> {
    RefCell(Ref<'a, BaseDocument>),
}

impl<'a> DocGuard<'a> {
    pub fn from_ref(r: Ref<'a, BaseDocument>) -> Self {
        Self::RefCell(r)
    }
}

impl Deref for DocGuard<'_> {
    type Target = BaseDocument;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::RefCell(r) => r,
        }
    }
}

pub enum DocGuardMut<'a> {
    RefCell(RefMut<'a, BaseDocument>),
}

impl<'a> DocGuardMut<'a> {
    pub fn from_ref_mut(r: RefMut<'a, BaseDocument>) -> Self {
        Self::RefCell(r)
    }
}

impl Deref for DocGuardMut<'_> {
    type Target = BaseDocument;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::RefCell(r) => r,
        }
    }
}

impl DerefMut for DocGuardMut<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::RefCell(r) => r,
        }
    }
}

/// Clean-room equivalent of `blitz_dom::Document`.
pub trait Document: 'static {
    fn id(&self) -> usize;
    fn inner(&self) -> DocGuard<'_>;
    fn inner_mut(&mut self) -> DocGuardMut<'_>;
    fn poll(&mut self, cx: Option<TaskContext<'_>>) -> bool {
        let _ = cx;
        false
    }
    fn handle_ui_event(&mut self, event: UiEvent) {
        let _ = event;
    }
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: Document> Document for Box<T> {
    fn id(&self) -> usize {
        (**self).id()
    }
    fn inner(&self) -> DocGuard<'_> {
        (**self).inner()
    }
    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        (**self).inner_mut()
    }
    fn poll(&mut self, cx: Option<TaskContext<'_>>) -> bool {
        (**self).poll(cx)
    }
    fn handle_ui_event(&mut self, event: UiEvent) {
        (**self).handle_ui_event(event)
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        (**self).as_any_mut()
    }
}

#[derive(Clone, Debug, Default)]
pub struct TextEditor {
    text: String,
}

impl TextEditor {
    pub fn set_text(&mut self, value: &str) {
        self.text = value.to_string();
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

#[derive(Clone, Debug, Default)]
pub struct TextInputData {
    pub is_multiline: bool,
    pub editor: TextEditor,
}

impl TextInputData {
    pub fn new(is_multiline: bool) -> Self {
        Self {
            is_multiline,
            editor: TextEditor::default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum SpecialElementData {
    #[default]
    None,
    TextInput(TextInputData),
}

#[derive(Clone, Debug)]
pub struct ElementDataView {
    pub name: QualName,
    pub attrs: Vec<Attribute>,
    pub special_data: SpecialElementData,
}

impl ElementDataView {
    pub fn attr(&self, local: LocalName) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name.local.0.eq_ignore_ascii_case(&local.0))
            .map(|a| a.value.as_str())
    }

    pub fn text_input_data(&self) -> Option<&TextInputData> {
        match &self.special_data {
            SpecialElementData::TextInput(data) => Some(data),
            SpecialElementData::None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FinalLayoutMetrics {
    pub rect: LayoutRect,
    pub scroll_w: f32,
    pub scroll_h: f32,
}

impl FinalLayoutMetrics {
    pub fn scroll_width(&self) -> f32 {
        self.scroll_w
    }

    pub fn scroll_height(&self) -> f32 {
        self.scroll_h
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub element: Option<ElementDataView>,
    pub text: Option<String>,
    pub scroll_offset: Point<f64>,
    pub final_layout_metrics: FinalLayoutMetrics,
}

#[derive(Clone, Copy, Debug)]
pub struct TextNodeData<'a> {
    pub content: &'a str,
}

impl Node {
    pub fn text_data(&self) -> Option<TextNodeData<'_>> {
        self.text.as_deref().map(|content| TextNodeData { content })
    }

    pub fn element_data(&self) -> Option<&ElementDataView> {
        self.element.as_ref()
    }

    pub fn element_data_mut(&mut self) -> Option<&mut ElementDataView> {
        self.element.as_mut()
    }

    pub fn attr(&self, local: LocalName) -> Option<&str> {
        self.element.as_ref().and_then(|e| e.attr(local))
    }

    pub fn scroll_offset(&self) -> &Point<f64> {
        &self.scroll_offset
    }

    pub fn final_layout(&self) -> &FinalLayoutMetrics {
        &self.final_layout_metrics
    }

    pub fn synthetic_click_event_data(&self, modifiers: Modifiers) -> BlitzPointerEvent {
        let r = self.final_layout_metrics.rect;
        let cx = r.origin.x + r.size.width * 0.5;
        let cy = r.origin.y + r.size.height * 0.5;
        BlitzPointerEvent {
            id: BlitzPointerId::Mouse,
            is_primary: true,
            coords: PointerCoords {
                page_x: cx,
                page_y: cy,
                screen_x: cx,
                screen_y: cy,
                client_x: cx,
                client_y: cy,
            },
            button: MouseEventButton::Main,
            buttons: MouseEventButtons::None,
            mods: modifiers,
            details: PointerDetails::default(),
            element: Point::default(),
            active_pointers: Default::default(),
        }
    }
}

static DOC_ID_SEQ: AtomicUsize = AtomicUsize::new(1);

/// Clean-room document owning `dom_core::DocumentTree`, `dom_core::DocumentStyleHost`,
/// and `css_layout_bridge` layout/paint outputs. Aliased as `BaseDocument`.
pub struct CleanRoomDocument {
    doc_id: usize,
    pub tree: DocumentTree,
    pub style_host: DocumentStyleHost,
    pub measurer: ParleyTextMeasurer,
    pub viewport: Viewport,
    pub base_url: Option<String>,
    pub shell_provider: Arc<dyn ShellProvider>,
    pub net_provider: Option<Arc<dyn NetProvider>>,
    pub navigation_provider: Option<Arc<dyn NavigationProvider>>,
    pub last_frame: Option<css_layout_bridge::LayoutFrameOutput>,
    pub box_rects: HashMap<NodeId, LayoutRect>,
    pub paint_order: Vec<NodeId>,
    inline_styles: HashMap<NodeId, Vec<(String, String)>>,
    scroll_offsets: HashMap<NodeId, Point<f64>>,
    node_cache: HashMap<NodeId, Node>,
    widgets: HashMap<NodeId, Box<dyn Widget>>,
    sub_documents: HashMap<NodeId, Box<dyn Document>>,
    focused_node: Option<NodeId>,
    hover_node: Option<NodeId>,
    window_focused: bool,
    style_dirty: bool,
    pending_events: Vec<DomEvent>,
    last_viewport_logical: Option<(f32, f32)>,
}

pub type BaseDocument = CleanRoomDocument;

impl CleanRoomDocument {
    pub fn new(config: DocumentConfig) -> Self {
        let viewport = config.viewport.unwrap_or_default();
        let media = media_from_viewport(&viewport);
        let tree = DocumentTree::new();
        let mut doc = Self {
            doc_id: DOC_ID_SEQ.fetch_add(1, Ordering::Relaxed),
            tree,
            style_host: DocumentStyleHost::with_media(media),
            measurer: ParleyTextMeasurer::new(),
            viewport,
            base_url: config.base_url,
            shell_provider: config
                .shell_provider
                .unwrap_or_else(|| Arc::new(DummyShellProvider)),
            net_provider: config.net_provider,
            navigation_provider: config.navigation_provider,
            last_frame: None,
            box_rects: HashMap::new(),
            paint_order: Vec::new(),
            inline_styles: HashMap::new(),
            scroll_offsets: HashMap::new(),
            node_cache: HashMap::new(),
            widgets: HashMap::new(),
            sub_documents: HashMap::new(),
            focused_node: None,
            hover_node: None,
            window_focused: true,
            style_dirty: true,
            pending_events: Vec::new(),
            last_viewport_logical: None,
        };
        let root_id = from_abi_node(doc.tree.root_node_id());
        doc.sync_node_view(root_id);
        doc
    }

    pub fn id(&self) -> usize {
        self.doc_id
    }

    pub fn root_node(&self) -> &Node {
        let root_id = from_abi_node(self.tree.root_node_id());
        self.node_cache
            .get(&root_id)
            .expect("root node must exist in node cache")
    }

    pub fn viewport(&self) -> &Viewport {
        &self.viewport
    }

    pub fn viewport_mut(&mut self) -> &mut Viewport {
        self.style_dirty = true;
        &mut self.viewport
    }

    pub fn set_viewport(&mut self, viewport: Viewport) {
        if self.viewport != viewport {
            let (nw, nh) = viewport.logical_size();
            self.viewport = viewport;
            self.style_host.set_media(media_from_viewport(&self.viewport));
            self.style_dirty = true;
            if self.last_viewport_logical != Some((nw, nh)) {
                self.last_viewport_logical = Some((nw, nh));
                let target_abi = self
                    .tree
                    .document_element()
                    .unwrap_or_else(|| self.tree.root_node_id());
                self.pending_events.push(DomEvent::new(
                    from_abi_node(target_abi),
                    DomEventData::Resize(BlitzResizeEvent {
                        border_box_width: f64::from(nw),
                        border_box_height: f64::from(nh),
                        content_box_width: f64::from(nw),
                        content_box_height: f64::from(nh),
                    }),
                ));
            }
        }
    }

    pub fn set_shell_provider(&mut self, provider: Arc<dyn ShellProvider>) {
        self.shell_provider = provider;
    }

    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    pub fn reload_resource_by_href(&mut self, _href: &str) {
        self.style_dirty = true;
    }

    pub fn get_node(&self, id: NodeId) -> Option<&Node> {
        self.node_cache.get(&id)
    }

    pub fn get_node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.node_cache.get_mut(&id)
    }

    pub fn node_count(&self) -> usize {
        self.node_cache.len()
    }

    pub fn node_chain(&self, id: NodeId) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut cur = Some(to_abi_node(id));
        while let Some(nid) = cur {
            chain.push(from_abi_node(nid));
            cur = self.tree.parent(nid);
        }
        chain
    }

    pub fn iter_subtree_mut(&mut self, root: NodeId, mut f: impl FnMut(NodeId, &mut Self)) {
        let mut stack = vec![root];
        while let Some(nid) = stack.pop() {
            let children: Vec<NodeId> = self
                .tree
                .children(to_abi_node(nid))
                .iter()
                .copied()
                .map(from_abi_node)
                .collect();
            f(nid, self);
            for cid in children.into_iter().rev() {
                stack.push(cid);
            }
        }
    }

    pub fn query_selector(&self, selector: &str) -> Result<Option<NodeId>, String> {
        let list = parse_selector_list(selector)
            .map_err(|e| format!("invalid selector {selector:?}: {e:?}"))?;
        let ctx = MatchContext::new();
        Ok(query_selector_document(&self.tree, &list, &ctx).map(from_abi_node))
    }

    fn collect_descendant_text(&self, root: AbiNodeId) -> String {
        let mut out = String::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if let Some(node) = self.tree.node(id)
                && let NodeKind::Text(t) = &node.kind
            {
                out.push_str(t);
            }
            for &cid in self.tree.children(id).iter().rev() {
                stack.push(cid);
            }
        }
        out
    }

    fn init_form_editors(&mut self) {
        let ids: Vec<NodeId> = self.node_cache.keys().copied().collect();
        for id in ids {
            let Some((tag, has_editor, value_attr)) = self.node_cache.get(&id).and_then(|n| {
                n.element.as_ref().map(|e| {
                    (
                        e.name.local.0.clone(),
                        e.text_input_data().is_some(),
                        e.attr(LocalName::from("value")).map(str::to_owned),
                    )
                })
            }) else {
                continue;
            };
            if has_editor {
                continue;
            }
            if tag.eq_ignore_ascii_case("textarea") {
                let text = value_attr.unwrap_or_else(|| self.collect_descendant_text(to_abi_node(id)));
                let mut input = TextInputData::new(true);
                input.editor.set_text(&text);
                if let Some(node) = self.node_cache.get_mut(&id)
                    && let Some(el) = node.element.as_mut()
                {
                    el.special_data = SpecialElementData::TextInput(input);
                }
            } else if tag.eq_ignore_ascii_case("input") {
                let text = value_attr.unwrap_or_default();
                let mut input = TextInputData::new(false);
                input.editor.set_text(&text);
                if let Some(node) = self.node_cache.get_mut(&id)
                    && let Some(el) = node.element.as_mut()
                {
                    el.special_data = SpecialElementData::TextInput(input);
                }
            }
        }
    }

    pub fn resolve(&mut self, _animation_time: f64) {
        self.init_form_editors();
        self.style_host.set_media(media_from_viewport(&self.viewport));
        self.style_host.resolve_styles(&mut self.tree, &[]);
        let (vw, vh) = self.viewport.logical_size();
        let vp = LayoutSize {
            width: if vw.is_finite() && vw > 0.0 { vw } else { 800.0 },
            height: if vh.is_finite() && vh > 0.0 { vh } else { 600.0 },
        };
        let frame = css_layout_bridge::layout_and_paint_document(
            &self.tree,
            &self.style_host,
            vp,
            &mut self.measurer,
        );
        self.box_rects.clear();
        self.paint_order.clear();
        self.collect_layout_rects(&frame.root_box, LayoutPoint { x: 0.0, y: 0.0 });
        self.last_frame = Some(frame);
        self.style_dirty = false;
    }

    pub fn display_list(&self) -> Option<&DisplayList> {
        self.last_frame.as_ref().map(|f| &f.display_list)
    }

    pub fn widgets_mut(&mut self) -> impl Iterator<Item = (NodeId, &mut Box<dyn Widget>)> {
        self.widgets.iter_mut().map(|(k, v)| (*k, v))
    }

    pub fn widget_for_node(&mut self, id: NodeId) -> Option<(&mut Box<dyn Widget>, LayoutRect)> {
        let rect = self.box_rects.get(&id).copied().unwrap_or_default();
        self.widgets.get_mut(&id).map(|w| (w, rect))
    }

    pub fn resolved_style(&self, id: NodeId) -> Option<&ResolvedStyle> {
        self.style_host.resolved_style(to_abi_node(id))
    }

    fn collect_layout_rects(&mut self, lbox: &LayoutBox, parent_abs: LayoutPoint) {
        let abs = LayoutPoint {
            x: parent_abs.x + lbox.border_box.origin.x,
            y: parent_abs.y + lbox.border_box.origin.y,
        };
        let abs_rect = LayoutRect {
            origin: abs,
            size: lbox.border_box.size,
        };
        let nid = from_abi_node(lbox.node);
        self.box_rects.insert(nid, abs_rect);
        self.paint_order.push(nid);
        if let Some(node) = self.node_cache.get_mut(&nid) {
            node.final_layout_metrics = FinalLayoutMetrics {
                rect: abs_rect,
                scroll_w: lbox.content_size.width,
                scroll_h: lbox.content_size.height,
            };
        }
        for child in &lbox.children {
            self.collect_layout_rects(child, abs);
        }
    }

    pub fn get_client_bounding_rect(&self, node_id: NodeId) -> Option<ClientBoundingRect> {
        self.node_cache.get(&node_id)?;
        let rect = self
            .box_rects
            .get(&node_id)
            .copied()
            .or_else(|| self.node_cache.get(&node_id).map(|n| n.final_layout_metrics.rect))?;
        Some(ClientBoundingRect {
            x: f64::from(rect.origin.x),
            y: f64::from(rect.origin.y),
            width: f64::from(rect.size.width),
            height: f64::from(rect.size.height),
        })
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<HitResult> {
        for &nid in self.paint_order.iter().rev() {
            if let Some(rect) = self.box_rects.get(&nid)
                && x >= rect.origin.x
                && x <= rect.right()
                && y >= rect.origin.y
                && y <= rect.bottom()
            {
                return Some(HitResult {
                    node_id: nid,
                    x: x as i32,
                    y: y as i32,
                });
            }
        }
        None
    }

    pub fn scroll_into_view(
        &mut self,
        node_id: NodeId,
        _behavior: ScrollBehavior,
        _vertical: ScrollLogicalPosition,
        _horizontal: ScrollLogicalPosition,
    ) {
        if let Some(rect) = self.box_rects.get(&node_id).copied() {
            let offset = Point {
                x: f64::from(rect.origin.x),
                y: f64::from(rect.origin.y),
            };
            self.scroll_offsets.insert(node_id, offset);
            if let Some(node) = self.node_cache.get_mut(&node_id) {
                node.scroll_offset = offset;
            }
        }
    }

    pub fn scroll_to(
        &mut self,
        node_id: NodeId,
        x: f64,
        y: f64,
        _behavior: ScrollBehavior,
    ) {
        let offset = Point { x, y };
        self.scroll_offsets.insert(node_id, offset);
        if let Some(node) = self.node_cache.get_mut(&node_id) {
            node.scroll_offset = offset;
        }
    }

    pub fn set_focus_to(&mut self, node_id: NodeId) {
        if self.node_cache.get(&node_id).is_none() {
            return;
        }
        if let Some(prev) = self.focused_node.take()
            && prev != node_id
        {
            if let Some(mut st) = self
                .tree
                .node(to_abi_node(prev))
                .and_then(|n| match &n.kind {
                    NodeKind::Element(e) => Some(e.state),
                    _ => None,
                })
            {
                st.remove(ElementState::FOCUS | ElementState::FOCUS_VISIBLE);
                self.tree.set_element_state(to_abi_node(prev), st);
            }
            if let Some(w) = self.widgets.get_mut(&prev) {
                w.focus_changed(false);
            }
        }
        self.focused_node = Some(node_id);
        if let Some(mut st) = self
            .tree
            .node(to_abi_node(node_id))
            .and_then(|n| match &n.kind {
                NodeKind::Element(e) => Some(e.state),
                _ => None,
            })
        {
            st.insert(ElementState::FOCUS | ElementState::FOCUS_VISIBLE);
            self.tree.set_element_state(to_abi_node(node_id), st);
        }
        if let Some(w) = self.widgets.get_mut(&node_id) {
            w.focus_changed(true);
        }
    }

    pub fn clear_focus(&mut self) {
        if let Some(prev) = self.focused_node.take() {
            if let Some(mut st) = self
                .tree
                .node(to_abi_node(prev))
                .and_then(|n| match &n.kind {
                    NodeKind::Element(e) => Some(e.state),
                    _ => None,
                })
            {
                st.remove(ElementState::FOCUS | ElementState::FOCUS_VISIBLE);
                self.tree.set_element_state(to_abi_node(prev), st);
            }
            if let Some(w) = self.widgets.get_mut(&prev) {
                w.focus_changed(false);
            }
        }
    }

    pub fn get_focussed_node_id(&self) -> Option<NodeId> {
        self.focused_node
    }

    pub fn get_hover_node_id(&self) -> Option<NodeId> {
        self.hover_node
    }

    pub fn poll_subdocuments(&mut self, _cx: Option<&Waker>) -> bool {
        let mut changed = false;
        for doc in self.sub_documents.values_mut() {
            if doc.poll(None) {
                changed = true;
            }
        }
        changed
    }

    pub fn mutate(&mut self) -> DocumentMutator<'_> {
        DocumentMutator { doc: self }
    }

    pub(crate) fn sync_node_view(&mut self, id: NodeId) {
        let abi_id = to_abi_node(id);
        let Some(dom_node) = self.tree.node(abi_id) else {
            self.node_cache.remove(&id);
            return;
        };
        let parent = self.tree.parent(abi_id).map(from_abi_node);
        let children: Vec<NodeId> = self
            .tree
            .children(abi_id)
            .iter()
            .copied()
            .map(from_abi_node)
            .collect();
        let existing_special = self
            .node_cache
            .get(&id)
            .and_then(|n| n.element.as_ref())
            .map(|e| e.special_data.clone())
            .unwrap_or_default();
        let existing_layout = self
            .node_cache
            .get(&id)
            .map(|n| n.final_layout_metrics)
            .unwrap_or_default();
        let existing_scroll = self.scroll_offsets.get(&id).copied().unwrap_or_default();

        let (element, text) = match &dom_node.kind {
            NodeKind::Element(el) => {
                let attrs = el
                    .attrs
                    .iter()
                    .map(|a| Attribute {
                        name: QualName {
                            prefix: None,
                            ns: Namespace(a.namespace_uri.clone().unwrap_or_default()),
                            local: LocalName(a.local_name.clone()),
                        },
                        value: a.value.clone(),
                    })
                    .collect();
                (
                    Some(ElementDataView {
                        name: QualName {
                            prefix: el.prefix.clone(),
                            ns: Namespace(el.namespace_uri.clone()),
                            local: LocalName(el.tag_name.clone()),
                        },
                        attrs,
                        special_data: existing_special,
                    }),
                    None,
                )
            }
            NodeKind::Text(t) => (None, Some(t.clone())),
            _ => (None, None),
        };

        self.node_cache.insert(
            id,
            Node {
                id,
                parent,
                children,
                element,
                text,
                scroll_offset: existing_scroll,
                final_layout_metrics: existing_layout,
            },
        );
    }

    fn sync_inline_style_attr(&mut self, id: NodeId) {
        let serialized = self.inline_styles.get(&id).map(|props| {
            props
                .iter()
                .map(|(k, v)| format!("{k}: {v};"))
                .collect::<Vec<_>>()
                .join(" ")
        });
        let abi_id = to_abi_node(id);
        match serialized {
            Some(css) if !css.is_empty() => {
                self.tree.set_attribute(abi_id, "style", None, Some(&css));
            }
            _ => {
                self.tree.set_attribute(abi_id, "style", None, None);
            }
        }
        self.sync_node_view(id);
    }
}

fn media_from_viewport(vp: &Viewport) -> MediaEnvironment {
    let (w, h) = vp.logical_size();
    MediaEnvironment {
        viewport_width_px: if w.is_finite() && w > 0.0 { w } else { 1280.0 },
        viewport_height_px: if h.is_finite() && h > 0.0 { h } else { 720.0 },
        device_pixel_ratio: vp.scale(),
        prefers_color_scheme: match vp.color_scheme {
            blitz_traits::shell::ColorScheme::Light => ColorSchemePreference::Light,
            blitz_traits::shell::ColorScheme::Dark => ColorSchemePreference::Dark,
        },
        ..MediaEnvironment::default()
    }
}

pub struct DocumentMutator<'a> {
    pub doc: &'a mut CleanRoomDocument,
}

impl DocumentMutator<'_> {
    pub fn create_element(&mut self, name: QualName, attrs: Vec<Attribute>) -> NodeId {
        let ns = if name.ns.0.is_empty() {
            None
        } else {
            Some(name.ns.0.as_str())
        };
        let abi_id = self.doc.tree.create_element(&name.local.0, ns);
        for attr in attrs {
            let ans = if attr.name.ns.0.is_empty() {
                None
            } else {
                Some(attr.name.ns.0.as_str())
            };
            self.doc
                .tree
                .set_attribute(abi_id, &attr.name.local.0, ans, Some(&attr.value));
        }
        let nid = from_abi_node(abi_id);
        self.doc.sync_node_view(nid);
        self.doc.style_dirty = true;
        nid
    }

    pub fn create_text_node(&mut self, value: &str) -> NodeId {
        let abi_id = self.doc.tree.create_text(value);
        let nid = from_abi_node(abi_id);
        self.doc.sync_node_view(nid);
        self.doc.style_dirty = true;
        nid
    }

    pub fn deep_clone_node(&mut self, node: NodeId) -> NodeId {
        let cloned_abi = self.doc.tree.deep_clone(to_abi_node(node));
        let cloned = from_abi_node(cloned_abi);
        self.sync_subtree(cloned);
        self.doc.style_dirty = true;
        cloned
    }

    fn sync_subtree(&mut self, root: NodeId) {
        let mut stack = vec![root];
        while let Some(nid) = stack.pop() {
            self.doc.sync_node_view(nid);
            for &cid in self.doc.tree.children(to_abi_node(nid)) {
                stack.push(from_abi_node(cid));
            }
        }
    }

    pub fn child_ids(&self, parent: NodeId) -> Vec<NodeId> {
        self.doc
            .tree
            .children(to_abi_node(parent))
            .iter()
            .copied()
            .map(from_abi_node)
            .collect()
    }

    pub fn append_children(&mut self, parent: NodeId, children: &[NodeId]) {
        let p_abi = to_abi_node(parent);
        for &ch in children {
            let _ = self.doc.tree.append_child(p_abi, to_abi_node(ch));
            self.doc.sync_node_view(ch);
        }
        self.doc.sync_node_view(parent);
        self.doc.style_dirty = true;
    }

    pub fn insert_nodes_after(&mut self, anchor: NodeId, nodes: &[NodeId]) {
        let a_abi = to_abi_node(anchor);
        let Some(p_abi) = self.doc.tree.parent(a_abi) else {
            return;
        };
        let next_sibling = {
            let siblings = self.doc.tree.children(p_abi);
            siblings
                .iter()
                .position(|&x| x == a_abi)
                .and_then(|pos| siblings.get(pos + 1).copied())
        };
        for &n in nodes {
            let _ = self
                .doc
                .tree
                .insert_before(p_abi, to_abi_node(n), next_sibling);
            self.doc.sync_node_view(n);
        }
        self.doc.sync_node_view(from_abi_node(p_abi));
        self.doc.style_dirty = true;
    }

    pub fn insert_nodes_before(&mut self, anchor: NodeId, nodes: &[NodeId]) {
        let a_abi = to_abi_node(anchor);
        let Some(p_abi) = self.doc.tree.parent(a_abi) else {
            return;
        };
        for &n in nodes {
            let _ = self
                .doc
                .tree
                .insert_before(p_abi, to_abi_node(n), Some(a_abi));
            self.doc.sync_node_view(n);
        }
        self.doc.sync_node_view(from_abi_node(p_abi));
        self.doc.style_dirty = true;
    }

    pub fn remove_and_drop_node(&mut self, node: NodeId) {
        let mut subtree = Vec::new();
        let mut stack = vec![node];
        while let Some(cur) = stack.pop() {
            subtree.push(cur);
            for &cid in self.doc.tree.children(to_abi_node(cur)) {
                stack.push(from_abi_node(cid));
            }
        }
        let n_abi = to_abi_node(node);
        if let Some(p_abi) = self.doc.tree.parent(n_abi) {
            let _ = self.doc.tree.remove_child(p_abi, n_abi);
            self.doc.sync_node_view(from_abi_node(p_abi));
        }
        for id in subtree {
            if let Some(mut w) = self.doc.widgets.remove(&id) {
                w.disconnected();
            }
            self.doc.sub_documents.remove(&id);
            self.doc.inline_styles.remove(&id);
            self.doc.node_cache.remove(&id);
            self.doc.box_rects.remove(&id);
            self.doc.scroll_offsets.remove(&id);
            if self.doc.focused_node == Some(id) {
                self.doc.focused_node = None;
            }
            if self.doc.hover_node == Some(id) {
                self.doc.hover_node = None;
            }
        }
        self.doc.style_dirty = true;
    }

    pub fn element_name(&self, node: NodeId) -> Option<QualName> {
        self.doc
            .node_cache
            .get(&node)
            .and_then(|n| n.element.as_ref())
            .map(|e| e.name.clone())
    }

    pub fn set_attribute(&mut self, node: NodeId, name: QualName, value: &str) {
        let ns = if name.ns.0.is_empty() {
            None
        } else {
            Some(name.ns.0.as_str())
        };
        self.doc
            .tree
            .set_attribute(to_abi_node(node), &name.local.0, ns, Some(value));
        self.doc.sync_node_view(node);
        if name.local.0 == "value"
            && let Some(cached) = self.doc.node_cache.get_mut(&node)
            && let Some(el) = cached.element.as_mut()
            && matches!(el.name.local.0.as_str(), "textarea" | "input")
            && let SpecialElementData::TextInput(ref mut ti) = el.special_data
        {
            ti.editor.set_text(value);
        }
        self.doc.style_dirty = true;
    }

    pub fn clear_attribute(&mut self, node: NodeId, name: QualName) {
        let ns = if name.ns.0.is_empty() {
            None
        } else {
            Some(name.ns.0.as_str())
        };
        self.doc
            .tree
            .set_attribute(to_abi_node(node), &name.local.0, ns, None);
        self.doc.sync_node_view(node);
        self.doc.style_dirty = true;
    }

    pub fn set_style_property(&mut self, node: NodeId, prop: &str, value: &str) {
        let entry = self.doc.inline_styles.entry(node).or_default();
        if let Some(pair) = entry.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(prop)) {
            pair.1 = value.to_string();
        } else {
            entry.push((prop.to_string(), value.to_string()));
        }
        self.doc.sync_inline_style_attr(node);
        self.doc.style_dirty = true;
    }

    pub fn remove_style_property(&mut self, node: NodeId, prop: &str) {
        if let Some(entry) = self.doc.inline_styles.get_mut(&node) {
            entry.retain(|(k, _)| !k.eq_ignore_ascii_case(prop));
        }
        self.doc.sync_inline_style_attr(node);
        self.doc.style_dirty = true;
    }

    pub fn set_inner_html(&mut self, node: NodeId, html: &str) {
        let target_abi = to_abi_node(node);
        let existing: Vec<AbiNodeId> = self.doc.tree.children(target_abi).to_vec();
        for ch in existing {
            self.remove_and_drop_node(from_abi_node(ch));
        }
        let frag = parse_html_fragment(html, "div");
        if let Some(frag_root) = frag.document_element() {
            for &ch in frag.children(frag_root) {
                let imported = self.import_from_tree(&frag, ch);
                let _ = self.doc.tree.append_child(target_abi, imported);
                self.sync_subtree(from_abi_node(imported));
            }
        }
        self.doc.sync_node_view(node);
        self.doc.style_dirty = true;
    }

    fn import_from_tree(&mut self, src: &DocumentTree, src_node: AbiNodeId) -> AbiNodeId {
        match src.node(src_node).map(|n| &n.kind) {
            Some(NodeKind::Element(el)) => {
                let ns = if el.namespace_uri.is_empty() {
                    None
                } else {
                    Some(el.namespace_uri.as_str())
                };
                let dst_id = self.doc.tree.create_element(&el.tag_name, ns);
                for attr in &el.attrs {
                    self.doc.tree.set_attribute(
                        dst_id,
                        &attr.local_name,
                        attr.namespace_uri.as_deref(),
                        Some(&attr.value),
                    );
                }
                for &cid in src.children(src_node) {
                    let child_dst = self.import_from_tree(src, cid);
                    let _ = self.doc.tree.append_child(dst_id, child_dst);
                }
                dst_id
            }
            Some(NodeKind::Text(t)) => self.doc.tree.create_text(t),
            _ => self.doc.tree.create_text(""),
        }
    }

    pub fn set_node_text(&mut self, node: NodeId, value: &str) {
        self.doc.tree.set_text(to_abi_node(node), value);
        self.doc.sync_node_view(node);
        self.doc.style_dirty = true;
    }

    pub fn set_custom_widget(&mut self, node: NodeId, widget: Box<dyn Widget>) {
        if let Some(mut old) = self.doc.widgets.insert(node, widget) {
            old.disconnected();
        }
    }

    pub fn remove_custom_widget(&mut self, node: NodeId) {
        if let Some(mut old) = self.doc.widgets.remove(&node) {
            old.disconnected();
        }
    }

    pub fn set_sub_document(&mut self, node: NodeId, sub_doc: Box<dyn Document>) {
        self.doc.sub_documents.insert(node, sub_doc);
    }

    pub fn remove_sub_document(&mut self, node: NodeId) {
        self.doc.sub_documents.remove(&node);
    }
}

/// Clean-room event handler trait matching Aether's native event boundary.
pub trait EventHandler {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        doc: &mut dyn Document,
        event_state: &mut EventState,
    );
}

struct InnerDocWrapper {
    inner: Rc<RefCell<BaseDocument>>,
}

impl Document for InnerDocWrapper {
    fn id(&self) -> usize {
        self.inner.borrow().id()
    }
    fn inner(&self) -> DocGuard<'_> {
        DocGuard::from_ref(self.inner.borrow())
    }
    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        DocGuardMut::from_ref_mut(self.inner.borrow_mut())
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Clean-room W3C-style UI/DOM event driver replacing `blitz_dom::EventDriver`.
pub struct EventDriver<'a, H: EventHandler> {
    doc: &'a mut Rc<RefCell<BaseDocument>>,
    handler: H,
}

impl<'a, H: EventHandler> EventDriver<'a, H> {
    pub fn new(doc: &'a mut Rc<RefCell<BaseDocument>>, handler: H) -> Self {
        Self { doc, handler }
    }

    pub fn flush_pending_events(&mut self) -> bool {
        let pending = std::mem::take(&mut self.doc.borrow_mut().pending_events);
        if pending.is_empty() {
            return false;
        }
        for ev in pending {
            self.handle_dom_event(ev);
        }
        true
    }

    pub fn handle_ui_event(&mut self, event: UiEvent) -> EventState {
        let (target, dom_data) = match &event {
            UiEvent::PointerMove(p) => {
                let target = {
                    let mut d = self.doc.borrow_mut();
                    let hit = d.hit(p.coords.client_x, p.coords.client_y).map(|h| h.node_id);
                    if d.hover_node != hit {
                        if let Some(prev) = d.hover_node {
                            if let Some(mut st) = d.tree.node(to_abi_node(prev)).and_then(|n| match &n.kind {
                                NodeKind::Element(e) => Some(e.state),
                                _ => None,
                            }) {
                                st.remove(ElementState::HOVER);
                                d.tree.set_element_state(to_abi_node(prev), st);
                            }
                        }
                        if let Some(next) = hit {
                            if let Some(mut st) = d.tree.node(to_abi_node(next)).and_then(|n| match &n.kind {
                                NodeKind::Element(e) => Some(e.state),
                                _ => None,
                            }) {
                                st.insert(ElementState::HOVER);
                                d.tree.set_element_state(to_abi_node(next), st);
                            }
                        }
                        d.hover_node = hit;
                    }
                    hit
                };
                (target, DomEventData::PointerMove(p.clone()))
            }
            UiEvent::PointerDown(p) => {
                let target = {
                    let mut d = self.doc.borrow_mut();
                    let hit = d.hit(p.coords.client_x, p.coords.client_y).map(|h| h.node_id);
                    if let Some(t) = hit {
                        d.set_focus_to(t);
                    }
                    d.hover_node = hit;
                    hit
                };
                (target, DomEventData::PointerDown(p.clone()))
            }
            UiEvent::PointerUp(p) => {
                let target = self
                    .doc
                    .borrow()
                    .hit(p.coords.client_x, p.coords.client_y)
                    .map(|h| h.node_id);
                let mut state = EventState::default();
                if let Some(t) = target {
                    let mut up_ev = DomEvent::new(t, DomEventData::PointerUp(p.clone()));
                    state = self.handle_dom_event(up_ev.clone());
                    let mut click_ev = DomEvent::new(t, DomEventData::Click(p.clone()));
                    let click_state = self.handle_dom_event(click_ev.clone());
                    let _ = (&mut up_ev, &mut click_ev);
                    state = state.merge(&click_state);
                }
                if let Some(t) = target
                    && let Some((w, _)) = self.doc.borrow_mut().widget_for_node(t)
                {
                    w.handle_event(&event);
                }
                return state;
            }
            UiEvent::PointerCancel(p) => {
                let target = self.doc.borrow().hover_node;
                (target, DomEventData::PointerCancel(p.clone()))
            }
            UiEvent::PointerLeave(p) => {
                let target = self.doc.borrow_mut().hover_node.take();
                (target, DomEventData::PointerLeave(p.clone()))
            }
            UiEvent::Wheel(w) => {
                let target = self
                    .doc
                    .borrow()
                    .hit(w.coords.client_x, w.coords.client_y)
                    .map(|h| h.node_id)
                    .or_else(|| self.doc.borrow().get_focussed_node_id());
                (target, DomEventData::Wheel(w.clone()))
            }
            UiEvent::KeyDown(k) => {
                let target = self
                    .doc
                    .borrow()
                    .get_focussed_node_id()
                    .or_else(|| self.doc.borrow().tree.document_element().map(from_abi_node));
                (target, DomEventData::KeyDown(k.clone()))
            }
            UiEvent::KeyUp(k) => {
                let target = self
                    .doc
                    .borrow()
                    .get_focussed_node_id()
                    .or_else(|| self.doc.borrow().tree.document_element().map(from_abi_node));
                (target, DomEventData::KeyUp(k.clone()))
            }
            UiEvent::Ime(ime) => {
                let target = self
                    .doc
                    .borrow()
                    .get_focussed_node_id()
                    .or_else(|| self.doc.borrow().tree.document_element().map(from_abi_node));
                (target, DomEventData::Ime(ime.clone()))
            }
            UiEvent::AppleStandardKeybinding(cmd) => {
                let target = self.doc.borrow().get_focussed_node_id();
                (target, DomEventData::AppleStandardKeybinding(cmd.clone()))
            }
        };

        let Some(target_id) = target else {
            return EventState::default();
        };

        if let Some((w, _)) = self.doc.borrow_mut().widget_for_node(target_id) {
            w.handle_event(&event);
        }

        let dom_event = DomEvent::new(target_id, dom_data);
        let mut state = self.handle_dom_event(dom_event);

        if let UiEvent::Ime(ime) = &event {
            let ime_state = match ime {
                BlitzImeEvent::Commit(committed) => {
                    let current_val = self
                        .doc
                        .borrow()
                        .get_node(target_id)
                        .and_then(|n| n.element_data())
                        .and_then(|e| e.text_input_data())
                        .map(|t| t.editor.text().to_string())
                        .unwrap_or_default();
                    let before_ev = DomEvent::new(
                        target_id,
                        DomEventData::BeforeInput(BlitzBeforeInputEvent {
                            input_type: "insertText".into(),
                            data: Some(committed.clone()),
                            is_composing: false,
                            value: current_val,
                        }),
                    );
                    let before_state = self.handle_dom_event(before_ev);
                    if !before_state.is_cancelled() {
                        let new_val = {
                            let mut d = self.doc.borrow_mut();
                            d.node_cache
                                .get_mut(&target_id)
                                .and_then(|n| n.element.as_mut())
                                .and_then(|e| match &mut e.special_data {
                                    SpecialElementData::TextInput(ti) => {
                                        let mut updated = ti.editor.text().to_string();
                                        updated.push_str(committed);
                                        ti.editor.set_text(&updated);
                                        Some(updated)
                                    }
                                    SpecialElementData::None => None,
                                })
                        };
                        if let Some(value) = new_val {
                            let input_ev = DomEvent::new(
                                target_id,
                                DomEventData::Input(BlitzInputEvent { value }),
                            );
                            before_state.merge(&self.handle_dom_event(input_ev))
                        } else {
                            before_state
                        }
                    } else {
                        before_state
                    }
                }
                BlitzImeEvent::DeleteSurrounding {
                    before_bytes,
                    after_bytes: _,
                } if *before_bytes > 0 => {
                    let new_val = {
                        let mut d = self.doc.borrow_mut();
                        d.node_cache
                            .get_mut(&target_id)
                            .and_then(|n| n.element.as_mut())
                            .and_then(|e| match &mut e.special_data {
                                SpecialElementData::TextInput(ti) => {
                                    let current = ti.editor.text().to_string();
                                    if *before_bytes <= current.len() {
                                        let cut = current.len() - *before_bytes;
                                        if current.is_char_boundary(cut) {
                                            let updated = current[..cut].to_string();
                                            ti.editor.set_text(&updated);
                                            Some(updated)
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    }
                                }
                                SpecialElementData::None => None,
                            })
                    };
                    if let Some(value) = new_val {
                        let input_ev = DomEvent::new(
                            target_id,
                            DomEventData::Input(BlitzInputEvent { value }),
                        );
                        self.handle_dom_event(input_ev)
                    } else {
                        EventState::default()
                    }
                }
                _ => EventState::default(),
            };
            state = state.merge(&ime_state);
        }

        state
    }

    pub fn handle_dom_event(&mut self, mut event: DomEvent) -> EventState {
        let chain = self.doc.borrow().node_chain(event.target);
        let mut state = EventState::default();
        let mut wrapper = InnerDocWrapper {
            inner: Rc::clone(self.doc),
        };
        self.handler
            .handle_event(&chain, &mut event, &mut wrapper, &mut state);
        state
    }
}
