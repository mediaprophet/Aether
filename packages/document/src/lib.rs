use std::rc::Rc;

mod document;
mod elements;
mod error;
mod eval;
pub mod vibe_host;

pub use document::*;
pub use elements::*;
pub use error::*;
pub use eval::*;
pub use vibe_host::{
    UnconfiguredVibeScriptHost, VibeEntrypointCall, VibeModuleId, VibeModuleRegistration,
    VibeScriptHost, VibeScriptHostContext, VibeScriptHostError, provide_vibe_script_host,
    try_vibe_script_host, vibe_script_host,
};

/// Get the document provider for the current platform or a no-op provider if the platform doesn't document functionality.
pub fn document() -> DocumentContext {
    match aether_core::try_consume_context::<DocumentContext>() {
        Some(document) => document,
        None => {
            tracing::error!(
                "Unable to find a document in the renderer. Using the default no-op document."
            );
            Rc::new(NoOpDocument)
        }
    }
}

/// Evaluate legacy **JavaScript** in the current traditional web/WebView document.
///
/// **Not a VibeScript API:** Never pass VibeScript (`.vibe`) source or capability
/// calls to [`eval`] or [`Document::eval`]. On native human-centric GPU targets,
/// `Document::eval` intentionally resolves to [`NoOpDocument`]; use the separate
/// typed [`VibeScriptHost`] registration & entrypoint seam (backed by `aether-qualia-host`)
/// for governed VibeScript execution.
#[doc = include_str!("../docs/eval.md")]
#[doc(alias = "javascript")]
pub fn eval(script: &str) -> Eval {
    document().eval(script.to_string())
}
