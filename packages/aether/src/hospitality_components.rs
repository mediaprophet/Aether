//! Reusable host-composable Aether RSX components for Multi-Lens switching,
//! `serene-hospitality-default`, `M0-M3` Commons Maturity badges, toggleable `Source Whisper`
//! (`oa:Annotation` -> `did:q42`, `PC-PAYDOWN-1.0`), and Live Look-Dev Hardware Tier / Fauna
//! Sensorium preview bars (`WP-SOTA-18` Phase 3b).
//!
//! Copyright (c) 2026 Timothy Charles Holborn — CC BY-NC-ND 4.0.
//! Human-rights, fiduciary, guardianship, and human-agency vocabulary exclusively.
//! Aether is a toolkit consumed by host applications; no product identity is hardcoded here.

use crate::hospitality_lens::{
    AssistiveMicroLensScale, FaunaSensoriumTag, HardwareTierPreviewTag, MaturityBadgeTone,
};

/// Formats an [`AssistiveMicroLensScale`] into a calm human-readable physical scale readout.
pub fn format_micro_scale_label(scale: AssistiveMicroLensScale) -> String {
    let m = scale.scale_m;
    if m >= 1.0 {
        format!("{m:.0} m")
    } else if m >= 1.0e-3 {
        format!("{:.1} mm", m * 1.0e3)
    } else {
        format!("{:.1} um", m * 1.0e6)
    }
}

/// Stable tone token identifier for host CSS theming of [`MaturityBadgeTone`].
pub const fn maturity_tone_id(tone: MaturityBadgeTone) -> &'static str {
    match tone {
        MaturityBadgeTone::Muted => "muted",
        MaturityBadgeTone::Informational => "informational",
        MaturityBadgeTone::VerifiedPhysical => "verified-physical",
        MaturityBadgeTone::SpecialistBenchmark => "specialist-benchmark",
    }
}

/// Human-readable label for a [`HardwareTierPreviewTag`].
pub const fn hardware_tier_label(tier: HardwareTierPreviewTag) -> &'static str {
    match tier {
        HardwareTierPreviewTag::H0Phone => "H0 Phone",
        HardwareTierPreviewTag::H1Mobile => "H1 Mobile",
        HardwareTierPreviewTag::H3Desktop => "H3 Desktop",
        HardwareTierPreviewTag::H5Cinema => "H5 Cinema",
        HardwareTierPreviewTag::H6MultiDisplay => "H6 Multi-Display",
    }
}

/// Human-readable label for a [`FaunaSensoriumTag`].
pub const fn fauna_sensorium_label(profile: FaunaSensoriumTag) -> &'static str {
    match profile {
        FaunaSensoriumTag::HumanTrichromatic => "Human Trichromatic",
        FaunaSensoriumTag::PollinatorAvianUv300_400nm => "Pollinator / Avian UV",
        FaunaSensoriumTag::ThermalLwir8_14um => "Thermal LWIR",
        FaunaSensoriumTag::StokesPolarization => "Stokes Polarization",
        FaunaSensoriumTag::GeomagneticInclination => "Geomagnetic Inclination",
    }
}

#[cfg(all(feature = "html", feature = "macro"))]
mod rsx_components {
    use super::{
        fauna_sensorium_label, format_micro_scale_label, hardware_tier_label, maturity_tone_id,
    };
    use crate::hospitality_lens::{
        AssistiveMicroLensScale, CommonsMaturityBadgeSpec, FaunaSensoriumTag,
        HardwareTierPreviewTag, LiveLookDevRevision, PC_PAYDOWN_LICENCE_ID, PresentationLensKind,
        SereneHospitalityTokens, SourceWhisperToken,
    };
    use crate::prelude::*;

    fn accent_for_tone(tone_id: &'static str) -> &'static str {
        match tone_id {
            "muted" => "#94a3b8",
            "informational" => "#38bdf8",
            "verified-physical" => "#34d399",
            _ => "#fbbf24",
        }
    }

    fn pill_style(active: bool, accent: &str, radius_px: u16) -> String {
        if active {
            format!(
                "padding:4px 9px;border-radius:{radius_px}px;font-size:11px;font-weight:600;cursor:pointer;border:1px solid {accent};background:rgba(56,189,248,0.16);color:#f8fafc;"
            )
        } else {
            format!(
                "padding:4px 9px;border-radius:{radius_px}px;font-size:11px;cursor:pointer;border:1px solid rgba(148,163,184,0.25);background:transparent;color:#cbd5e1;"
            )
        }
    }

    /// Instant one-click **Spatial Lens**, **Page Lens**, and **Map Lens** bar with optional
    /// **Assistive Micro Lens** scale uplift pills (`10^2 m -> 10^-3 m -> 10^-6 m`).
    #[component]
    pub fn PresentationLensBar(
        active_lens: PresentationLensKind,
        #[props(default)] micro_scale: Option<AssistiveMicroLensScale>,
        #[props(default)] hospitality: SereneHospitalityTokens,
        #[props(default)] on_select_lens: Option<EventHandler<PresentationLensKind>>,
        #[props(default)] on_step_micro_scale: Option<EventHandler<AssistiveMicroLensScale>>,
    ) -> Element {
        let radius = hospitality.surface_radius_px;
        let gap = hospitality.calm_spacing_unit_px / 2;
        let presets: [(&str, f64); 3] = [
            ("10^2 m", AssistiveMicroLensScale::MAX_SCALE_M),
            ("10^-3 m", AssistiveMicroLensScale::MICRO_ORGANISM_SCALE_M),
            ("10^-6 m", AssistiveMicroLensScale::MIN_SCALE_M),
        ];

        rsx! {
            nav {
                class: "aether-presentation-lens-bar",
                role: "tablist",
                "aria-label": "Presentation lenses",
                "data-active-lens": "{active_lens.id()}",
                "data-hospitality-profile": "{hospitality.profile_id}",
                "data-harding-hz": "{hospitality.harding_flash_hz_max}",
                style: "display:inline-flex;align-items:center;flex-wrap:wrap;gap:{gap}px;padding:{gap}px {radius}px;border-radius:{radius}px;background:rgba(15,23,42,0.72);border:1px solid rgba(148,163,184,0.22);",

                for lens in PresentationLensKind::ALL {
                    button {
                        key: "{lens.id()}",
                        r#type: "button",
                        role: "tab",
                        "aria-selected": "{active_lens == lens}",
                        "data-lens": "{lens.id()}",
                        "data-ontology-iri": "{lens.ontology_iri()}",
                        style: pill_style(active_lens == lens, "#38bdf8", radius),
                        onclick: move |_| {
                            if let Some(cb) = &on_select_lens {
                                cb.call(lens);
                            }
                        },
                        "{lens.label()}"
                    }
                }

                if active_lens == PresentationLensKind::SpatialLens {
                    if let Some(scale) = micro_scale {
                        div {
                            class: "aether-assistive-micro-lens-pill",
                            role: "group",
                            "aria-label": "Assistive Micro Lens scale uplift",
                            "data-micro-scale-m": "{scale.scale_m}",
                            "data-meronymy-relation": "{scale.meronymy_relation()}",
                            style: "display:inline-flex;align-items:center;gap:4px;margin-left:4px;padding-left:6px;border-left:1px solid rgba(148,163,184,0.24);",
                            span {
                                style: "font-size:10px;color:#6ee7b7;font-weight:600;",
                                "Micro Lens · {format_micro_scale_label(scale)} ({scale.meronymy_relation()})"
                            }
                            for (lbl, meters) in presets {
                                button {
                                    key: "{lbl}",
                                    r#type: "button",
                                    "data-micro-preset": "{lbl}",
                                    style: pill_style((scale.scale_m - meters).abs() <= meters * 0.05, "#34d399", 4),
                                    onclick: move |_| {
                                        if let (Some(cb), Ok(next)) = (&on_step_micro_scale, AssistiveMicroLensScale::try_new(meters)) {
                                            cb.call(next);
                                        }
                                    },
                                    "{lbl}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Unobtrusive `M0-M3` Commons Maturity & Epistemic Confidence badge pill.
    #[component]
    pub fn CommonsMaturityPill(
        spec: CommonsMaturityBadgeSpec,
        #[props(default)] on_toggle_source_whisper: Option<EventHandler<()>>,
    ) -> Element {
        let tone_id = maturity_tone_id(spec.tone);
        let accent = accent_for_tone(tone_id);
        let accessible = format!("{} ({}% confidence)", spec.aria_label, spec.confidence_pct);

        rsx! {
            button {
                r#type: "button",
                class: "aether-commons-maturity-pill",
                role: "status",
                title: "{accessible}",
                "aria-label": "{accessible}",
                "data-maturity-tag": "{spec.tag}",
                "data-maturity-tone": "{tone_id}",
                "data-confidence-pct": "{spec.confidence_pct}",
                style: "display:inline-flex;align-items:center;gap:6px;padding:3px 9px;border-radius:999px;font-size:11px;cursor:pointer;border:1px solid {accent};background:rgba(15,23,42,0.78);color:{accent};",
                onclick: move |_| {
                    if let Some(cb) = &on_toggle_source_whisper {
                        cb.call(());
                    }
                },
                span { style: "font-weight:700;", "{spec.tag}" }
                span { "{spec.aria_label}" }
                span { style: "color:#cbd5e1;", "{spec.confidence_pct}%" }
            }
        }
    }

    /// Toggleable opt-in (`open: false` default) `Source Whisper` (`oa:Annotation` -> `did:q42`)
    /// provenance and `PC-PAYDOWN-1.0` ODRL card.
    #[component]
    pub fn SourceWhisperPanel(
        token: SourceWhisperToken,
        #[props(default)] on_toggle: Option<EventHandler<bool>>,
    ) -> Element {
        let paydown_label = token.paydown.status_label();
        let discharged = token.paydown.discharged_to_permissive_commons;
        let free_natural = token.paydown.free_for_natural_persons;
        let no_perpetual = token.paydown.perpetual_fees_prohibited;

        if !token.open {
            return rsx! {
                button {
                    r#type: "button",
                    class: "aether-source-whisper-trigger",
                    "aria-expanded": "false",
                    "data-source-whisper-open": "false",
                    "data-q42-anchor": "{token.q42_did_anchor}",
                    style: "padding:3px 9px;border-radius:999px;font-size:11px;cursor:pointer;border:1px solid rgba(56,189,248,0.35);background:rgba(15,23,42,0.72);color:#94a3b8;",
                    onclick: move |_| {
                        if let Some(cb) = &on_toggle {
                            cb.call(true);
                        }
                    },
                    "Source Whisper"
                }
            };
        }

        rsx! {
            aside {
                class: "aether-source-whisper-panel",
                role: "region",
                "aria-label": "Source Whisper provenance",
                "data-source-whisper-open": "true",
                "data-annotation-uri": "{token.annotation_uri}",
                "data-q42-anchor": "{token.q42_did_anchor}",
                "data-licence-id": "{PC_PAYDOWN_LICENCE_ID}",
                "data-discharged": "{discharged}",
                style: "padding:10px 12px;border-radius:8px;background:rgba(10,15,24,0.95);border:1px solid rgba(56,189,248,0.38);display:grid;gap:6px;font-size:11px;color:#e2e8f0;",
                div { style: "display:flex;justify-content:space-between;align-items:center;",
                    strong { style: "color:#38bdf8;", "Source Whisper (oa:Annotation -> did:q42)" }
                    button {
                        r#type: "button",
                        "aria-label": "Close Source Whisper",
                        style: "padding:2px 6px;border-radius:4px;border:1px solid rgba(148,163,184,0.3);background:transparent;color:#cbd5e1;cursor:pointer;",
                        onclick: move |_| {
                            if let Some(cb) = &on_toggle {
                                cb.call(false);
                            }
                        },
                        "Close"
                    }
                }
                div { "oa:Annotation: {token.annotation_uri}" }
                div { "did:q42 Anchor: {token.q42_did_anchor}" }
                div { "prov:wasAttributedTo: {token.attributed_to}" }
                div {
                    class: "aether-pc-paydown-badge",
                    "data-free-natural-persons": "{free_natural}",
                    "data-perpetual-fees-prohibited": "{no_perpetual}",
                    style: "padding:6px 8px;border-radius:6px;background:rgba(16,185,129,0.1);border:1px solid rgba(16,185,129,0.3);color:#6ee7b7;",
                    "{paydown_label}"
                }
            }
        }
    }

    /// One-click `H0..H6MultiDisplay` preview tier selector and `FaunaSensoriumTag` selector bar.
    #[component]
    pub fn HardwareTierBadgeBar(
        revision: LiveLookDevRevision,
        #[props(default)] on_select_tier: Option<EventHandler<HardwareTierPreviewTag>>,
        #[props(default)] on_select_sensorium: Option<EventHandler<FaunaSensoriumTag>>,
        #[props(default)] on_toggle_cross_spectrum: Option<EventHandler<bool>>,
    ) -> Element {
        let overlay_on = revision.assistive_cross_spectrum_overlay;
        rsx! {
            section {
                class: "aether-hardware-tier-badge-bar",
                role: "region",
                "aria-label": "Hardware tier preview and fauna sensorium",
                "data-lookdev-revision": "{revision.revision}",
                "data-requires-rebuild": "{revision.requires_rebuild}",
                "data-active-tier": "{revision.hardware_tier.tag()}",
                "data-active-sensorium": "{revision.fauna_sensorium.tag()}",
                "data-cross-spectrum-overlay": "{overlay_on}",
                style: "display:grid;gap:6px;padding:8px 10px;border-radius:8px;background:rgba(15,23,42,0.72);border:1px solid rgba(148,163,184,0.22);",

                div {
                    role: "group",
                    "aria-label": "Hardware tier preview",
                    style: "display:flex;flex-wrap:wrap;gap:5px;align-items:center;",
                    for tier in HardwareTierPreviewTag::ALL {
                        button {
                            key: "{tier.tag()}",
                            r#type: "button",
                            "aria-pressed": "{revision.hardware_tier == tier}",
                            "data-tier": "{tier.tag()}",
                            style: pill_style(revision.hardware_tier == tier, "#c084fc", 6),
                            onclick: move |_| {
                                if let Some(cb) = &on_select_tier {
                                    cb.call(tier);
                                }
                            },
                            "{hardware_tier_label(tier)}"
                        }
                    }
                }

                div {
                    role: "group",
                    "aria-label": "Fauna sensorium profile",
                    style: "display:flex;flex-wrap:wrap;gap:5px;align-items:center;",
                    for profile in FaunaSensoriumTag::ALL {
                        button {
                            key: "{profile.tag()}",
                            r#type: "button",
                            "aria-pressed": "{revision.fauna_sensorium == profile}",
                            "data-sensorium": "{profile.tag()}",
                            style: pill_style(revision.fauna_sensorium == profile, "#f472b6", 6),
                            onclick: move |_| {
                                if let Some(cb) = &on_select_sensorium {
                                    cb.call(profile);
                                }
                            },
                            "{fauna_sensorium_label(profile)}"
                        }
                    }
                    button {
                        r#type: "button",
                        "aria-pressed": "{overlay_on}",
                        "data-cross-spectrum-toggle": "true",
                        style: pill_style(overlay_on, "#38bdf8", 6),
                        onclick: move |_| {
                            if let Some(cb) = &on_toggle_cross_spectrum {
                                cb.call(!overlay_on);
                            }
                        },
                        if overlay_on { "Cross-Spectrum Overlay: ON" } else { "Cross-Spectrum Overlay: OFF" }
                    }
                }
            }
        }
    }
}

#[cfg(all(feature = "html", feature = "macro"))]
pub use rsx_components::{
    CommonsMaturityPill, CommonsMaturityPillProps, HardwareTierBadgeBar, HardwareTierBadgeBarProps,
    PresentationLensBar, PresentationLensBarProps, SourceWhisperPanel, SourceWhisperPanelProps,
};

#[cfg(test)]
#[path = "hospitality_components_tests.rs"]
mod tests;
