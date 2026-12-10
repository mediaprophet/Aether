#![cfg_attr(docsrs, feature(doc_cfg))]

//! Core headless native renderer for Aether backed by clean-room
//! `dom-core`, `css-cascade`, `layout-fc`, and `css-layout-bridge`.

mod aether_document;
pub mod clean_room_doc;
mod events;
mod mutation_buffer;
mod mutation_writer;
mod write_once_attr;

pub use aether_document::AetherDocument;
pub use clean_room_doc::{
    Attribute, BaseDocument, CleanRoomDocument, ComputedStyles, DocGuard, DocGuardMut, Document,
    DocumentConfig, DocumentMutator, EventDriver, EventHandler, FontContext, IntrinsicSizes,
    LocalName, Namespace, Node, NodeId, QualName, ScrollBehavior, ScrollLogicalPosition,
    SpecialElementData, TextInputData, Widget, build_single_font_ctx,
};
pub use events::{
    NativeClipboardData, NativeToggleData, NodeHandle, UnsupportedNativeEvent,
    native_event_support, synthetic_click_event, synthetic_form_event,
};
pub use write_once_attr::{CustomWidgetAttr, SubDocumentAttr};

pub(crate) fn qual_name(local_name: &str, namespace: Option<&str>) -> QualName {
    QualName {
        prefix: None,
        ns: Namespace::from(namespace.unwrap_or("http://www.w3.org/1999/xhtml")),
        local: LocalName::from(local_name),
    }
}

// Syntax sugar to make tracing calls less noisy in function below
macro_rules! trace {
    ($pattern:literal) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern);
    }};
    ($pattern:literal, $item1:expr) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern, $item1);
    }};
    ($pattern:literal, $item1:expr, $item2:expr) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern, $item1, $item2);
    }};
    ($pattern:literal, $item1:expr, $item2:expr, $item3:expr) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern, $item1, $item2);
    }};
    ($pattern:literal, $item1:expr, $item2:expr, $item3:expr, $item4:expr) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern, $item1, $item2, $item3, $item4);
    }};
}
pub(crate) use trace;
