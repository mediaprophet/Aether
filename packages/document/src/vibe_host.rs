// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0

//! Explicitly separate, typed **VibeScript** host registration & entrypoint seam.
//!
//! ## Architectural Boundary (`VibeScriptHost` != `Document::eval`)
//!
//! [`crate::Document::eval`] and [`crate::eval`] are strictly legacy **JavaScript**
//! string-evaluation compatibility hooks for traditional web/WebView renderers and
//! intentionally remain [`crate::NoOpDocument`] on native human-centric GPU targets.
//!
//! Never route VibeScript (`.vibe`) source or capability invocations through
//! [`crate::Document::eval`]. Human-centric QualiaDB / Webizen applications register
//! typed `.vibe` modules and invoke named entrypoints through [`VibeScriptHost`]
//! (backed on native targets by `aether-qualia-host` and QualiaDB's `vibe` engine).

use std::fmt;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

/// Shared component-tree context handle for a governed [`VibeScriptHost`].
pub type VibeScriptHostContext = Rc<dyn VibeScriptHost>;

/// Canonical identifier for a registered VibeScript module inside an Aether host.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VibeModuleId(pub String);

impl VibeModuleId {
    pub fn new(id: impl Into<String>) -> Result<Self, VibeScriptHostError> {
        let s = id.into();
        if s.trim().is_empty() {
            return Err(VibeScriptHostError::InvalidModuleDescriptor(
                "module_id must not be empty".to_string(),
            ));
        }
        Ok(Self(s))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Typed registration descriptor for a governed VibeScript (`.vibe`) module.
///
/// Unlike ad-hoc JavaScript `Document::eval(String)`, a VibeScript module must
/// declare its module identity and explicit `requires [...]` capability IDs up front.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VibeModuleRegistration {
    pub module_id: VibeModuleId,
    pub source_utf8: String,
    pub declared_capabilities: Vec<String>,
}

/// Typed call descriptor invoking a named function or hook entrypoint on a
/// previously registered [`VibeModuleId`] (never arbitrary unparsed script text).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VibeEntrypointCall {
    pub module_id: VibeModuleId,
    pub entrypoint: String,
    pub args: Vec<serde_json::Value>,
}

/// Fail-closed error returned by [`VibeScriptHost`] registration or entrypoint dispatch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VibeScriptHostError {
    /// No governed `VibeScriptHost` was provided in the native component context.
    HostNotConfigured,
    /// Module registration failed validation (`vibe::load_program` or descriptor bounds).
    InvalidModuleDescriptor(String),
    /// Requested module has not been registered with the host.
    ModuleNotRegistered(String),
    /// Requested capability was not declared in `requires [...]` or not granted by the host (`E300`).
    CapabilityDenied(String),
    /// Engine diagnostic or Sentinel trap during governed execution.
    ExecutionRejected(String),
}

impl fmt::Display for VibeScriptHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostNotConfigured => write!(
                f,
                "no governed VibeScriptHost configured in Aether context (never fall back to Document::eval JS)"
            ),
            Self::InvalidModuleDescriptor(msg) => {
                write!(f, "invalid VibeScript module descriptor: {msg}")
            }
            Self::ModuleNotRegistered(id) => {
                write!(f, "VibeScript module '{id}' is not registered")
            }
            Self::CapabilityDenied(cap) => {
                write!(f, "VibeScript capability denied ([E300]): {cap}")
            }
            Self::ExecutionRejected(msg) => write!(f, "VibeScript execution rejected: {msg}"),
        }
    }
}

impl std::error::Error for VibeScriptHostError {}

/// Typed non-JavaScript host seam for governed VibeScript (`.vibe`) module
/// registration and named-entrypoint execution in Aether native applications.
pub trait VibeScriptHost: 'static {
    /// Validates and registers a VibeScript module (`vibe::load_program` + explicit `requires [...]`).
    fn register_vibe_module(
        &self,
        registration: VibeModuleRegistration,
    ) -> Result<VibeModuleId, VibeScriptHostError>;

    /// Invokes a named entrypoint on a registered VibeScript module under host governance.
    fn invoke_vibe_entrypoint(
        &self,
        call: &VibeEntrypointCall,
    ) -> Result<serde_json::Value, VibeScriptHostError>;

    /// Returns whether a module is currently registered with this host.
    fn is_module_registered(&self, module_id: &VibeModuleId) -> bool;
}

/// Default fail-closed [`VibeScriptHost`] returned when an application has not
/// installed a governed `aether-qualia-host` provider. Never falls back to JS `eval`.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnconfiguredVibeScriptHost;

impl VibeScriptHost for UnconfiguredVibeScriptHost {
    fn register_vibe_module(
        &self,
        _registration: VibeModuleRegistration,
    ) -> Result<VibeModuleId, VibeScriptHostError> {
        Err(VibeScriptHostError::HostNotConfigured)
    }

    fn invoke_vibe_entrypoint(
        &self,
        _call: &VibeEntrypointCall,
    ) -> Result<serde_json::Value, VibeScriptHostError> {
        Err(VibeScriptHostError::HostNotConfigured)
    }

    fn is_module_registered(&self, _module_id: &VibeModuleId) -> bool {
        false
    }
}

/// Provides a governed [`VibeScriptHost`] to the current Aether component tree,
/// strictly separate from [`crate::DocumentContext`].
pub fn provide_vibe_script_host(host: VibeScriptHostContext) -> VibeScriptHostContext {
    aether_core::provide_context(host)
}

/// Attempts to consume a configured [`VibeScriptHost`] from the current Aether context.
pub fn try_vibe_script_host() -> Option<VibeScriptHostContext> {
    aether_core::try_consume_context::<VibeScriptHostContext>()
}

/// Returns the configured [`VibeScriptHost`] or a fail-closed [`UnconfiguredVibeScriptHost`].
pub fn vibe_script_host() -> VibeScriptHostContext {
    try_vibe_script_host().unwrap_or_else(|| Rc::new(UnconfiguredVibeScriptHost))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    #[derive(Default)]
    struct StubGovernedVibeHost {
        modules: RefCell<BTreeMap<VibeModuleId, VibeModuleRegistration>>,
    }

    impl VibeScriptHost for StubGovernedVibeHost {
        fn register_vibe_module(
            &self,
            registration: VibeModuleRegistration,
        ) -> Result<VibeModuleId, VibeScriptHostError> {
            if registration.source_utf8.trim().is_empty() {
                return Err(VibeScriptHostError::InvalidModuleDescriptor(
                    "empty VibeScript source".to_string(),
                ));
            }
            let id = registration.module_id.clone();
            self.modules.borrow_mut().insert(id.clone(), registration);
            Ok(id)
        }

        fn invoke_vibe_entrypoint(
            &self,
            call: &VibeEntrypointCall,
        ) -> Result<serde_json::Value, VibeScriptHostError> {
            let modules = self.modules.borrow();
            let reg = modules.get(&call.module_id).ok_or_else(|| {
                VibeScriptHostError::ModuleNotRegistered(call.module_id.0.clone())
            })?;
            Ok(serde_json::json!({
                "module_id": reg.module_id.as_str(),
                "entrypoint": call.entrypoint,
                "declared_capabilities": reg.declared_capabilities,
                "arg_count": call.args.len(),
            }))
        }

        fn is_module_registered(&self, module_id: &VibeModuleId) -> bool {
            self.modules.borrow().contains_key(module_id)
        }
    }

    #[test]
    fn unconfigured_vibe_host_fails_closed_and_stays_distinct_from_js_document_eval() {
        let unconfigured = UnconfiguredVibeScriptHost;
        let mod_id = VibeModuleId::new("org.qualia.panel").expect("valid id");
        assert!(VibeModuleId::new("   ").is_err());
        assert!(!unconfigured.is_module_registered(&mod_id));
        assert_eq!(
            unconfigured.register_vibe_module(VibeModuleRegistration {
                module_id: mod_id.clone(),
                source_utf8: "let x = 1;".to_string(),
                declared_capabilities: vec![],
            }),
            Err(VibeScriptHostError::HostNotConfigured)
        );

        let host = StubGovernedVibeHost::default();
        let registered = host
            .register_vibe_module(VibeModuleRegistration {
                module_id: mod_id.clone(),
                source_utf8: "requires [ capability(\"capability.invoke\") ];".to_string(),
                declared_capabilities: vec!["capability.invoke".to_string()],
            })
            .expect("register typed VibeScript module");
        assert!(host.is_module_registered(&registered));
        let out = host
            .invoke_vibe_entrypoint(&VibeEntrypointCall {
                module_id: mod_id,
                entrypoint: "on_activate".to_string(),
                args: vec![serde_json::json!(42)],
            })
            .expect("invoke typed entrypoint");
        assert_eq!(out["entrypoint"], "on_activate");
        assert_eq!(out["arg_count"], 1);
    }
}
