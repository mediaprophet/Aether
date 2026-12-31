//! Clean-room `browser_abi::layout::DisplayList` -> `anyrender::PaintScene` adapter.
//!
//! Supports rounded-rectangle fills/borders (`border-radius` via `kurbo::RoundedRect`),
//! live `<input>` / `<textarea>` text and focused cursor caret rendering, and mounted
//! custom Etalon GPU widgets.

use aether_native_dom::{BaseDocument, ComputedStyles, LocalName, NodeId};
use anyrender::{PaintScene, RenderContext};
use browser_abi::layout::{DisplayItem, LayoutRect};
use browser_abi::style::{LengthPercentageAuto, RgbaColor};
use parley::{FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use peniko::kurbo::{Affine, Rect, RoundedRect, RoundedRectRadii, Stroke, Vec2};
use peniko::{BlendMode, Color, Fill, Style};

const TEXT_CACHE_MAX_ENTRIES: usize = 512;
const TEXT_CACHE_MAX_LEN: usize = 256;

struct CachedGlyphRun {
    font: peniko::FontData,
    font_size: f32,
    normalized_coords: Vec<i16>,
    glyphs: Vec<anyrender::Glyph>,
}

struct CachedParleyText {
    runs: Vec<CachedGlyphRun>,
    max_advance: f64,
}

pub struct PaintTextCache {
    font_cx: FontContext,
    layout_cx: LayoutContext<()>,
    shaped_cache: std::collections::HashMap<(String, u32), CachedParleyText>,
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
            shaped_cache: std::collections::HashMap::new(),
        }
    }

    fn build_shaped(&mut self, text: &str, font_size_px: f32) -> CachedParleyText {
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.font_cx, text, 1.0, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::named("Segoe UI")));
        builder.push_default(StyleProperty::FontWeight(FontWeight::MEDIUM));
        builder.push_default(StyleProperty::FontSize(font_size_px.max(1.0)));
        let mut layout: Layout<()> = builder.build(text);
        layout.break_all_lines(None);

        let mut runs = Vec::new();
        let mut max_advance = 0.0_f64;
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
                    max_advance = max_advance.max(f64::from(x));
                    let inner = run.run();
                    runs.push(CachedGlyphRun {
                        font: inner.font().clone(),
                        font_size: inner.font_size(),
                        normalized_coords: inner
                            .normalized_coords()
                            .iter()
                            .map(|c| c.to_bits())
                            .collect(),
                        glyphs,
                    });
                }
            }
        }
        CachedParleyText { runs, max_advance }
    }

    fn get_or_shape(&mut self, text: &str, font_size_px: f32) -> &CachedParleyText {
        let key = (text.to_string(), font_size_px.max(1.0).to_bits());
        if !self.shaped_cache.contains_key(&key) {
            if self.shaped_cache.len() >= TEXT_CACHE_MAX_ENTRIES {
                self.shaped_cache.clear();
            }
            let built = self.build_shaped(text, font_size_px);
            self.shaped_cache.insert(key.clone(), built);
        }
        self.shaped_cache.get(&key).expect("just inserted")
    }
}

#[inline]
fn to_peniko_color(c: RgbaColor) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

#[inline]
fn resolve_radius_component(val: LengthPercentageAuto, basis: f32) -> f64 {
    match val {
        LengthPercentageAuto::Px(px) => f64::from(px.max(0.0)),
        LengthPercentageAuto::Percent(pct) => f64::from((pct * 0.01 * basis).max(0.0)),
        LengthPercentageAuto::Auto => 0.0,
    }
}

fn radii_for_style(style: &ComputedStyles, rect: &LayoutRect) -> Option<RoundedRectRadii> {
    let br = &style.border_radius;
    let basis = rect.size.width.min(rect.size.height).max(0.0);
    let max_r = f64::from(basis * 0.5);
    let tl = resolve_radius_component(br.top_left.0, basis).min(max_r);
    let tr = resolve_radius_component(br.top_right.0, basis).min(max_r);
    let br_r = resolve_radius_component(br.bottom_right.0, basis).min(max_r);
    let bl = resolve_radius_component(br.bottom_left.0, basis).min(max_r);
    if tl > 0.0 || tr > 0.0 || br_r > 0.0 || bl > 0.0 {
        Some(RoundedRectRadii::new(tl, tr, br_r, bl))
    } else {
        None
    }
}

fn radii_bucket_key(rect: &LayoutRect) -> (i32, i32) {
    (rect.origin.x.floor() as i32, rect.origin.y.floor() as i32)
}

fn lookup_radii(
    entries: &std::collections::HashMap<(i32, i32), Vec<(LayoutRect, RoundedRectRadii)>>,
    rect: &LayoutRect,
) -> Option<RoundedRectRadii> {
    let (bx, by) = radii_bucket_key(rect);
    let eps = 0.75_f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            if let Some(bucket) = entries.get(&(bx + dx, by + dy)) {
                if let Some((_, radii)) = bucket.iter().find(|(r, _)| {
                    (r.origin.x - rect.origin.x).abs() <= eps
                        && (r.origin.y - rect.origin.y).abs() <= eps
                        && (r.size.width - rect.size.width).abs() <= eps
                        && (r.size.height - rect.size.height).abs() <= eps
                }) {
                    return Some(*radii);
                }
            }
        }
    }
    None
}

fn measure_parley_advance(
    text_cache: &mut PaintTextCache,
    text: &str,
    font_size_px: f32,
) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    if text.len() <= TEXT_CACHE_MAX_LEN {
        return text_cache.get_or_shape(text, font_size_px).max_advance;
    }
    text_cache.build_shaped(text, font_size_px).max_advance
}

fn emit_cached_runs(
    scene: &mut impl PaintScene,
    shaped: &CachedParleyText,
    brush_color: Color,
    origin_x: f64,
    origin_y: f64,
    scale_affine: Affine,
) -> f64 {
    let run_transform = scale_affine * Affine::translate((origin_x, origin_y));
    for run in &shaped.runs {
        scene.draw_glyphs(
            &run.font,
            run.font_size,
            true,
            &run.normalized_coords,
            Vec2::ZERO,
            &Style::Fill(Fill::NonZero),
            brush_color,
            1.0,
            run_transform,
            None,
            run.glyphs.iter().copied(),
        );
    }
    shaped.max_advance
}

fn draw_parley_text(
    scene: &mut impl PaintScene,
    text_cache: &mut PaintTextCache,
    text: &str,
    font_size_px: f32,
    brush_color: Color,
    origin_x: f64,
    origin_y: f64,
    scale_affine: Affine,
) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    if text.len() <= TEXT_CACHE_MAX_LEN {
        let shaped = text_cache.get_or_shape(text, font_size_px);
        return emit_cached_runs(scene, shaped, brush_color, origin_x, origin_y, scale_affine);
    }
    let shaped = text_cache.build_shaped(text, font_size_px);
    emit_cached_runs(scene, &shaped, brush_color, origin_x, origin_y, scale_affine)
}

/// Paints the clean-room `DisplayList`, live `<input>` text/carets, and any mounted custom widgets into an `anyrender::PaintScene`.
pub fn paint_document_to_scene(
    scene: &mut (impl PaintScene + RenderContext),
    doc: &mut BaseDocument,
    scale: f64,
    text_cache: &mut PaintTextCache,
) {
    if doc.display_list().is_none() {
        return;
    }

    // Precompute O(1) spatially bucketed rounded-corner lookup from resolved box styles.
    let mut rounded_boxes: std::collections::HashMap<(i32, i32), Vec<(LayoutRect, RoundedRectRadii)>> =
        std::collections::HashMap::with_capacity(doc.box_rects.len());
    for (&nid, &rect) in &doc.box_rects {
        if let Some(st) = doc.resolved_style(nid)
            && let Some(radii) = radii_for_style(st, &rect)
        {
            rounded_boxes
                .entry(radii_bucket_key(&rect))
                .or_default()
                .push((rect, radii));
        }
    }

    let scale_affine = Affine::scale(scale);
    if let Some(dl) = doc.display_list() {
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
                if let Some(radii) = lookup_radii(&rounded_boxes, rect) {
                    // Subtle elevation shadow for rounded tabs/cards/buttons
                    let shadow_r = Rect::new(
                        r.x0,
                        r.y0 + 1.5,
                        r.x1,
                        r.y1 + 2.0,
                    );
                    let shadow_rr = RoundedRect::from_rect(shadow_r, radii);
                    scene.fill(
                        Fill::NonZero,
                        scale_affine,
                        Color::from_rgba8(15, 23, 42, 18),
                        None,
                        &shadow_rr,
                    );
                    let rr = RoundedRect::from_rect(r, radii);
                    scene.fill(
                        Fill::NonZero,
                        scale_affine,
                        to_peniko_color(*color),
                        None,
                        &rr,
                    );
                } else {
                    scene.fill(
                        Fill::NonZero,
                        scale_affine,
                        to_peniko_color(*color),
                        None,
                        &r,
                    );
                }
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
                    if let Some(radii) = lookup_radii(&rounded_boxes, rect) {
                        let rr = RoundedRect::from_rect(r, radii);
                        scene.stroke(
                            &Stroke::new(stroke_w),
                            scale_affine,
                            to_peniko_color(*color),
                            None,
                            &rr,
                        );
                    } else {
                        scene.stroke(
                            &Stroke::new(stroke_w),
                            scale_affine,
                            to_peniko_color(*color),
                            None,
                            &r,
                        );
                    }
                }
            }
            DisplayItem::GlyphRun {
                origin,
                text,
                font_size_px,
                color,
            } => {
                let _ = draw_parley_text(
                    scene,
                    text_cache,
                    text,
                    *font_size_px,
                    to_peniko_color(*color),
                    f64::from(origin.x),
                    f64::from(origin.y),
                    scale_affine,
                );
            }
            DisplayItem::GpuCanvasLayer { .. } => {}
        }
    }

        while layer_depth > 0 {
            scene.pop_layer();
            layer_depth -= 1;
        }
    }

    // Paint subtle hover highlight on interactive hovered elements (`button`, `a`, `input`)
    if let Some(hover_id) = doc.get_hover_node_id()
        && let Some(&rect) = doc.box_rects.get(&hover_id)
        && let Some(node) = doc.get_node(hover_id)
        && let Some(el) = node.element_data()
        && matches!(el.name.local.as_ref(), "button" | "a" | "input")
    {
        let r = Rect::new(
            f64::from(rect.origin.x),
            f64::from(rect.origin.y),
            f64::from(rect.right()),
            f64::from(rect.bottom()),
        );
        let hover_fill = Color::from_rgba8(56, 189, 248, 30);
        if let Some(radii) = lookup_radii(&rounded_boxes, &rect) {
            let rr = RoundedRect::from_rect(r, radii);
            scene.fill(Fill::NonZero, scale_affine, hover_fill, None, &rr);
        } else {
            scene.fill(Fill::NonZero, scale_affine, hover_fill, None, &r);
        }
    }

    // Paint subtle scrollbar thumbs for scrollable containers (`overflow-y: auto | scroll`)
    for (_nid, rect, scroll_y, max_scroll_y) in doc.scroll_container_states() {
        let track_h = f64::from(rect.size.height - 8.0).max(16.0);
        let content_h = f64::from(rect.size.height + max_scroll_y).max(1.0);
        let thumb_h = (track_h * (f64::from(rect.size.height) / content_h)).clamp(20.0, track_h);
        let ratio = if max_scroll_y > 0.0 {
            f64::from(scroll_y / max_scroll_y).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let thumb_y = f64::from(rect.origin.y) + 4.0 + ratio * (track_h - thumb_h);
        let thumb_x1 = f64::from(rect.right()) - 3.0;
        let thumb_x0 = (thumb_x1 - 5.0).max(f64::from(rect.origin.x));
        let thumb_rr = RoundedRect::new(thumb_x0, thumb_y, thumb_x1, thumb_y + thumb_h, 2.5);
        scene.fill(
            Fill::NonZero,
            scale_affine,
            Color::from_rgba8(148, 163, 184, 150),
            None,
            &thumb_rr,
        );
    }

    // Paint live `<input>` / `<textarea>` text, focus ring, selection highlight, and cursor caret.
    let focused_id = doc.get_focussed_node_id();
    let input_nodes: Vec<(NodeId, LayoutRect, String, Color, f32, bool, usize, Option<(usize, usize)>)> = doc
        .box_rects
        .iter()
        .filter_map(|(&nid, &rect)| {
            let node = doc.get_node(nid)?;
            let el = node.element_data()?;
            let ti = el.text_input_data()?;
            let editor_text = ti.editor.text();
            let text = if !editor_text.is_empty() {
                editor_text.to_string()
            } else {
                el.attr(LocalName::from("value"))
                    .unwrap_or("")
                    .to_string()
            };
            let cursor = ti.editor.cursor_byte_offset().min(text.len());
            let selection = ti.editor.selection_range();
            let st = doc.resolved_style(nid);
            let color = st
                .map(|s| to_peniko_color(s.base.color))
                .unwrap_or(Color::from_rgba8(15, 23, 42, 255));
            let font_size = st.map(|s| s.base.font_size_px).unwrap_or(13.0).max(10.0);
            Some((
                nid,
                rect,
                text,
                color,
                font_size,
                focused_id == Some(nid),
                cursor,
                selection,
            ))
        })
        .collect();

    for (_nid, rect, text, color, font_size, is_focused, cursor, selection) in input_nodes {
        if is_focused {
            let focus_r = Rect::new(
                f64::from(rect.origin.x) + 1.0,
                f64::from(rect.origin.y) + 1.0,
                (f64::from(rect.right()) - 1.0).max(f64::from(rect.origin.x) + 1.0),
                (f64::from(rect.bottom()) - 1.0).max(f64::from(rect.origin.y) + 1.0),
            );
            let focus_rr = RoundedRect::from_rect(
                focus_r,
                lookup_radii(&rounded_boxes, &rect).unwrap_or(RoundedRectRadii::from_single_radius(6.0)),
            );
            scene.stroke(
                &Stroke::new(1.75),
                scale_affine,
                Color::from_rgba8(2, 132, 199, 220),
                None,
                &focus_rr,
            );
        }
        let clip_r = Rect::new(
            f64::from(rect.origin.x) + 4.0,
            f64::from(rect.origin.y) + 2.0,
            (f64::from(rect.right()) - 4.0).max(f64::from(rect.origin.x) + 4.0),
            (f64::from(rect.bottom()) - 2.0).max(f64::from(rect.origin.y) + 2.0),
        );
        scene.push_clip_layer(Fill::NonZero, scale_affine, &clip_r);
        let text_x = f64::from(rect.origin.x) + 10.0;
        let text_y = f64::from(rect.origin.y)
            + (f64::from(rect.size.height) * 0.5)
            + (f64::from(font_size) * 0.34);
        if is_focused
            && let Some((sel_start, sel_end)) = selection
            && sel_start < sel_end
            && text.is_char_boundary(sel_start)
            && text.is_char_boundary(sel_end)
        {
            let x0 = text_x + measure_parley_advance(text_cache, &text[..sel_start], font_size);
            let x1 = text_x + measure_parley_advance(text_cache, &text[..sel_end], font_size);
            let sel_rect = Rect::new(
                x0,
                f64::from(rect.origin.y) + 5.0,
                x1.max(x0 + 2.0),
                (f64::from(rect.bottom()) - 5.0).max(f64::from(rect.origin.y) + 15.0),
            );
            scene.fill(
                Fill::NonZero,
                scale_affine,
                Color::from_rgba8(56, 189, 248, 95),
                None,
                &sel_rect,
            );
        }
        let full_adv = draw_parley_text(
            scene,
            text_cache,
            &text,
            font_size,
            color,
            text_x,
            text_y,
            scale_affine,
        );
        if is_focused {
            let caret_adv = if cursor < text.len() && text.is_char_boundary(cursor) {
                measure_parley_advance(text_cache, &text[..cursor], font_size)
            } else {
                full_adv
            };
            let caret_x = text_x + caret_adv + 1.5;
            let caret_top = f64::from(rect.origin.y) + 6.0;
            let caret_bot = (f64::from(rect.bottom()) - 6.0).max(caret_top + 10.0);
            let caret_rect = Rect::new(caret_x, caret_top, caret_x + 1.75, caret_bot);
            scene.fill(Fill::NonZero, scale_affine, color, None, &caret_rect);
        }
        scene.pop_layer();
    }

    // Paint custom EtalonSurfaceWidget / EtalonVectorWidget / ChoraFrameWidget instances
    let widget_nodes: Vec<(NodeId, LayoutRect)> = doc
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
