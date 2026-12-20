//! VirtualDOM rendering & helper unit tests for `aether::hospitality_components` (`WP-SOTA-18` Phase 3b).
//!
//! Copyright (c) 2026 Timothy Charles Holborn — CC BY-NC-ND 4.0.

use super::*;
use crate::hospitality_lens::{
    AssistiveMicroLensScale, CommonsMaturityBadgeSpec, CommonsMaturityLevel, FaunaSensoriumTag,
    HardwareTierPreviewTag, LiveLookDevRevision, MaturityBadgeTone, PcPaydownPolicyBadge,
    PresentationLensKind, SereneHospitalityTokens, SourceWhisperToken,
};

#[test]
fn pure_formatting_and_label_helpers_work_without_rsx_features() {
    let place = AssistiveMicroLensScale::try_new(100.0).unwrap();
    let micro = AssistiveMicroLensScale::try_new(1.0e-3).unwrap();
    let cellular = AssistiveMicroLensScale::try_new(1.0e-6).unwrap();

    assert_eq!(format_micro_scale_label(place), "100 m");
    assert_eq!(format_micro_scale_label(micro), "1.0 mm");
    assert_eq!(format_micro_scale_label(cellular), "1.0 um");

    assert_eq!(maturity_tone_id(MaturityBadgeTone::Muted), "muted");
    assert_eq!(maturity_tone_id(MaturityBadgeTone::Informational), "informational");
    assert_eq!(maturity_tone_id(MaturityBadgeTone::VerifiedPhysical), "verified-physical");
    assert_eq!(maturity_tone_id(MaturityBadgeTone::SpecialistBenchmark), "specialist-benchmark");

    assert_eq!(hardware_tier_label(HardwareTierPreviewTag::H0Phone), "H0 Phone");
    assert_eq!(hardware_tier_label(HardwareTierPreviewTag::H6MultiDisplay), "H6 Multi-Display");
    assert_eq!(
        fauna_sensorium_label(FaunaSensoriumTag::PollinatorAvianUv300_400nm),
        "Pollinator / Avian UV"
    );
}

#[cfg(all(feature = "html", feature = "macro"))]
mod vdom_tests {
    use super::*;
    use crate::prelude::*;
    use aether_core::{AttributeValue, DynamicNode, ScopeId, VNodeChild, VirtualDom};

    #[derive(Default)]
    struct RenderedTree {
        attributes: Vec<(String, String)>,
        text: String,
    }

    impl RenderedTree {
        fn has_attr(&self, name: &str, value: &str) -> bool {
            self.attributes.iter().any(|(n, v)| n == name && v == value)
        }

        fn visit(&mut self, child: VNodeChild<'_>) {
            match child {
                VNodeChild::Element(element) => {
                    for (name, value, _) in element.static_attributes() {
                        self.attributes.push((name.into(), value.into()));
                    }
                    for slot in element.dynamic_anchors().flat_map(|anchor| anchor.attrs()) {
                        for attr in slot.attrs() {
                            if let AttributeValue::Text(value) = &attr.value {
                                self.attributes.push((attr.name.into(), value.clone()));
                            }
                        }
                    }
                    for c in element.children() {
                        self.visit(c);
                    }
                }
                VNodeChild::Text(text) => self.text.push_str(text.text()),
                VNodeChild::Dynamic(anchor) => {
                    for node in anchor.nodes() {
                        match &*node {
                            DynamicNode::Text(text) => self.text.push_str(&text.value),
                            DynamicNode::Fragment(nodes) => {
                                for n in nodes {
                                    for c in n.children() {
                                        self.visit(c);
                                    }
                                }
                            }
                            DynamicNode::Component(_) => {}
                        }
                    }
                }
            }
        }
    }

    fn inspect_dom(mut dom: VirtualDom) -> RenderedTree {
        dom.rebuild_in_place();
        let mut tree = RenderedTree::default();
        if let Some(scope) = dom.get_scope(ScopeId::APP) {
            if let Some(vnode) = scope.try_root_node() {
                for child in vnode.children() {
                    tree.visit(child);
                }
            }
        }
        tree
    }

    #[test]
    fn presentation_lens_bar_renders_lenses_micro_pill_and_hospitality_tokens() {
        let micro = AssistiveMicroLensScale::try_new(1.0e-3).unwrap();
        let props = PresentationLensBarProps {
            active_lens: PresentationLensKind::SpatialLens,
            micro_scale: Some(micro),
            hospitality: SereneHospitalityTokens::serene_default(),
            on_select_lens: None,
            on_step_micro_scale: None,
        };
        let tree = inspect_dom(VirtualDom::new_with_props(PresentationLensBar, props));

        assert!(tree.has_attr("role", "tablist"));
        assert!(tree.has_attr("data-active-lens", "spatial_lens"));
        assert!(tree.has_attr("data-hospitality-profile", "serene-hospitality-default"));
        assert!(tree.has_attr("data-harding-hz", "2.5"));
        assert!(tree.has_attr("data-lens", "spatial_lens"));
        assert!(tree.has_attr("data-lens", "page_lens"));
        assert!(tree.has_attr("data-lens", "map_lens"));
        assert!(tree.has_attr("data-meronymy-relation", "hostsMicroOrganism"));
        assert!(tree.text.contains("Spatial Lens"));
        assert!(tree.text.contains("Page Lens"));
        assert!(tree.text.contains("Map Lens"));
        assert!(tree.text.contains("1.0 mm"));
    }

    #[test]
    fn commons_maturity_pill_renders_badge_confidence_and_aria() {
        let spec = CommonsMaturityBadgeSpec::from_level(CommonsMaturityLevel::M3, 0.96);
        let props = CommonsMaturityPillProps {
            spec,
            on_toggle_source_whisper: None,
        };
        let tree = inspect_dom(VirtualDom::new_with_props(CommonsMaturityPill, props));

        assert!(tree.has_attr("role", "status"));
        assert!(tree.has_attr("data-maturity-tag", "M3"));
        assert!(tree.has_attr("data-maturity-tone", "specialist-benchmark"));
        assert!(tree.has_attr("data-confidence-pct", "96"));
        assert!(tree.has_attr("aria-label", "M3 Specialist-Attested (96% confidence)"));
        assert!(tree.text.contains("M3"));
        assert!(tree.text.contains("96%"));
    }

    #[test]
    fn source_whisper_panel_defaults_opt_in_closed_and_expands_provenance_when_open() {
        let closed_token = SourceWhisperToken::new(
            "urn:oa:annotation:host:specimen-01",
            "did:q42:zQmVerifiedAnchor01",
            "did:q42:person:timothy-holborn",
            PcPaydownPolicyBadge::default(),
        )
        .unwrap();
        let closed = inspect_dom(VirtualDom::new_with_props(
            SourceWhisperPanel,
            SourceWhisperPanelProps {
                token: closed_token,
                on_toggle: None,
            },
        ));
        assert!(closed.has_attr("data-source-whisper-open", "false"));
        assert!(closed.has_attr("aria-expanded", "false"));
        assert!(!closed.text.contains("prov:wasAttributedTo"));

        let mut open_token = SourceWhisperToken::new(
            "urn:oa:annotation:host:specimen-01",
            "did:q42:zQmVerifiedAnchor01",
            "did:q42:person:timothy-holborn",
            PcPaydownPolicyBadge {
                free_for_natural_persons: true,
                discharged_to_permissive_commons: true,
                perpetual_fees_prohibited: true,
            },
        )
        .unwrap();
        open_token.toggle();
        let open = inspect_dom(VirtualDom::new_with_props(
            SourceWhisperPanel,
            SourceWhisperPanelProps {
                token: open_token,
                on_toggle: None,
            },
        ));
        assert!(open.has_attr("data-source-whisper-open", "true"));
        assert!(open.has_attr("data-licence-id", "PC-PAYDOWN-1.0"));
        assert!(open.has_attr("data-discharged", "true"));
        assert!(open.text.contains("did:q42:zQmVerifiedAnchor01"));
        assert!(open.text.contains("$0 PermissiveCommons (Discharged)"));
    }

    #[test]
    fn hardware_tier_badge_bar_renders_all_tiers_sensoria_and_zero_rebuild() {
        let mut rev = LiveLookDevRevision::default();
        rev.set_hardware_tier(HardwareTierPreviewTag::H6MultiDisplay);
        rev.set_fauna_sensorium(FaunaSensoriumTag::ThermalLwir8_14um);
        rev.set_cross_spectrum_overlay(true);
        let props = HardwareTierBadgeBarProps {
            revision: rev,
            on_select_tier: None,
            on_select_sensorium: None,
            on_toggle_cross_spectrum: None,
        };
        let tree = inspect_dom(VirtualDom::new_with_props(HardwareTierBadgeBar, props));

        assert!(tree.has_attr("data-requires-rebuild", "false"));
        assert!(tree.has_attr("data-lookdev-revision", "3"));
        assert!(tree.has_attr("data-active-tier", "H6MultiDisplay"));
        assert!(tree.has_attr("data-active-sensorium", "thermal_lwir_8_14um"));
        assert!(tree.has_attr("data-cross-spectrum-overlay", "true"));
        for tier in HardwareTierPreviewTag::ALL {
            assert!(tree.has_attr("data-tier", tier.tag()));
        }
        for profile in FaunaSensoriumTag::ALL {
            assert!(tree.has_attr("data-sensorium", profile.tag()));
        }
        assert!(tree.text.contains("Cross-Spectrum Overlay: ON"));
        assert!(!tree.text.contains(concat!("Aether ", "App")));
    }
}
