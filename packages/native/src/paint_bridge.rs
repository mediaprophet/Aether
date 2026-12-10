//! Clean-room `browser_abi::layout::DisplayList` -> `anyrender::PaintScene` adapter.

use aether_native_dom::{BaseDocument, ComputedStyles, NodeId};
use anyrender::{PaintScene, RenderContext};
use browser_abi::layout::DisplayItem;
use browser_abi::style::RgbaColor;
use parley::{FontContext, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use peniko::kurbo::{Affine, Rect, Stroke, Vec2};
use peniko::{BlendMode, Color, Fill, Style};

pub struct PaintTextCache {
    font_cx: FontContext,
    layout_cx: LayoutContext<()>,
}

impl Default for PaintTextCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PaintTextCache {
    pub fn new() -> Self {
        Self {
            font_cx: FontContext::new(),
            layout_cx: LayoutContext::new(),
        }
    }
}

#[inline]
fn to_peniko_color(c: RgbaColor) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

/// Paints the clean-room `DisplayList` and any mounted custom widgets into an `anyrender::PaintScene`.
pub fn paint_document_to_scene(
    scene: &mut (impl PaintScene + RenderContext),
    doc: &mut BaseDocument,
    scale: f64,
    text_cache: &mut PaintTextCache,
) {
    let dl = match doc.display_list() {
        Some(dl) => dl.clone(),
        None => return,
    };

    let scale_affine = Affine::scale(scale);
    let mut layer_depth: usize = 0;

    for item in &dl.items {
        match item {
            DisplayItem::StackingContextPush {
                bounds, opacity, ..
            } => {
                let clip = Rect::new(
                    f64::from(bounds.origin.x),
                    f64::from(bounds.origin.y),
                    f64::from(bounds.right()),
                    f64::from(bounds.bottom()),
                );
                scene.push_layer(
                    Fill::NonZero,
                    BlendMode::default(),
                    opacity.clamp(0.0, 1.0),
                    scale_affine,
                    &clip,
                    None,
                    None,
                );
                layer_depth += 1;
            }
            DisplayItem::StackingContextPop => {
                if layer_depth > 0 {
                    scene.pop_layer();
                    layer_depth -= 1;
                }
            }
            DisplayItem::ClipPush { rect } => {
                let clip = Rect::new(
                    f64::from(rect.origin.x),
                    f64::from(rect.origin.y),
                    f64::from(rect.right()),
                    f64::from(rect.bottom()),
                );
                scene.push_clip_layer(Fill::NonZero, scale_affine, &clip);
                layer_depth += 1;
            }
            DisplayItem::ClipPop => {
                if layer_depth > 0 {
                    scene.pop_layer();
                    layer_depth -= 1;
                }
            }
            DisplayItem::SolidRect { rect, color } => {
                let r = Rect::new(
                    f64::from(rect.origin.x),
                    f64::from(rect.origin.y),
                    f64::from(rect.right()),
                    f64::from(rect.bottom()),
                );
                scene.fill(
                    Fill::NonZero,
                    scale_affine,
                    to_peniko_color(*color),
                    None,
                    &r,
                );
            }
            DisplayItem::Border {
                rect,
                widths,
                color,
            } => {
                let stroke_w = f64::from(
                    widths
                        .top
                        .max(widths.right)
                        .max(widths.bottom)
                        .max(widths.left),
                );
                if stroke_w > 0.0 {
                    let half = stroke_w * 0.5;
                    let r = Rect::new(
                        f64::from(rect.origin.x) + half,
                        f64::from(rect.origin.y) + half,
                        (f64::from(rect.right()) - half).max(f64::from(rect.origin.x) + half),
                        (f64::from(rect.bottom()) - half).max(f64::from(rect.origin.y) + half),
                    );
                    scene.stroke(
                        &Stroke::new(stroke_w),
                        scale_affine,
                        to_peniko_color(*color),
                        None,
                        &r,
                    );
                }
            }
            DisplayItem::GlyphRun {
                origin,
                text,
                font_size_px,
                color,
            } => {
                if text.is_empty() {
                    continue;
                }
                let mut builder = text_cache.layout_cx.ranged_builder(
                    &mut text_cache.font_cx,
                    text,
                    1.0,
                    true,
                );
                builder.push_default(StyleProperty::FontSize((*font_size_px).max(1.0)));
                let mut layout: Layout<()> = builder.build(text);
                layout.break_all_lines(None);

                let brush_color = to_peniko_color(*color);
                for line in layout.lines() {
                    for pitem in line.items() {
                        if let PositionedLayoutItem::GlyphRun(run) = pitem {
                            let mut x = run.offset();
                            let glyphs: Vec<anyrender::Glyph> = run
                                .glyphs()
                                .map(|g| {
                                    let gx = x + g.x;
                                    x += g.advance;
                                    anyrender::Glyph {
                                        id: g.id,
                                        x: gx,
                                        y: g.y,
                                    }
                                })
                                .collect();
                            let font = run.run().font();
                            let run_transform = scale_affine
                                * Affine::translate((f64::from(origin.x), f64::from(origin.y)));
                            let normalized_coords: Vec<i16> = run
                                .run()
                                .normalized_coords()
                                .iter()
                                .map(|c| c.to_bits())
                                .collect();
                            scene.draw_glyphs(
                                font,
                                run.run().font_size(),
                                true,
                                &normalized_coords,
                                Vec2::ZERO,
                                &Style::Fill(Fill::NonZero),
                                brush_color,
                                1.0,
                                run_transform,
                                None,
                                glyphs.into_iter(),
                            );
                        }
                    }
                }
            }
            DisplayItem::GpuCanvasLayer { .. } => {}
        }
    }

    while layer_depth > 0 {
        scene.pop_layer();
        layer_depth -= 1;
    }

    // Paint custom EtalonSurfaceWidget / EtalonVectorWidget / ChoraFrameWidget instances
    let widget_nodes: Vec<(NodeId, browser_abi::layout::LayoutRect)> = doc
        .box_rects
        .iter()
        .map(|(&nid, &rect)| (nid, rect))
        .collect();

    let default_styles = ComputedStyles::default();
    for (nid, rect) in widget_nodes {
        let styles = doc
            .resolved_style(nid)
            .cloned()
            .unwrap_or_else(|| default_styles.clone());
        let w_px = (f64::from(rect.size.width) * scale).round().max(0.0) as u32;
        let h_px = (f64::from(rect.size.height) * scale).round().max(0.0) as u32;
        if let Some((widget, _)) = doc.widget_for_node(nid) {
            let sub_scene = widget.paint(
                scene as &mut dyn RenderContext,
                &styles,
                w_px,
                h_px,
                scale,
            );
            let tx = Affine::translate((
                f64::from(rect.origin.x) * scale,
                f64::from(rect.origin.y) * scale,
            ));
            scene.append_scene(sub_scene, tx);
        }
    }
}
