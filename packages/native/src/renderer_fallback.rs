// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0

use anyrender::{
    Filter, Glyph, NormalizedCoord, PaintRef, PaintScene, RegisterResourceError, RenderContext,
    RendererConfig, ResourceId, Scene, WindowHandle, WindowRenderer,
};
use anyrender_vello_cpu::{SoftbufferWindowRenderer, VelloCpuImageRenderer};
use peniko::{
    BlendMode, Color, Fill, FontData, StyleRef,
    kurbo::{Affine, Rect, Shape, Stroke, Vec2},
};
use std::{any::Any, marker::PhantomData, ptr::NonNull, sync::Arc};

type PrimaryPainter<'a> = <super::InnerRenderer as WindowRenderer>::ScenePainter<'a>;
type SoftwarePainter =
    <SoftbufferWindowRenderer<VelloCpuImageRenderer> as WindowRenderer>::ScenePainter<'static>;

pub(super) struct CpuFallback {
    pub(super) renderer: Option<SoftbufferWindowRenderer<VelloCpuImageRenderer>>,
    config: RendererConfig,
}

impl CpuFallback {
    pub(super) fn new(config: RendererConfig) -> Self {
        Self {
            renderer: None,
            config,
        }
    }

    pub(super) fn supports_window_alpha(&self) -> bool {
        // The pinned softbuffer adapter presents RGB pixels.
        self.config.composite_alpha_mode != Some(anyrender::CompositeAlphaMode::Transparent)
    }

    pub(super) fn active(&self) -> bool {
        self.renderer
            .as_ref()
            .is_some_and(WindowRenderer::is_active)
    }

    pub(super) fn resume(&mut self, window: Arc<dyn WindowHandle>, width: u32, height: u32) {
        let mut renderer = SoftbufferWindowRenderer::with_options(self.config.clone());
        renderer.resume(window, width, height, || {});
        self.renderer = Some(renderer);
    }

    pub(super) fn suspend(&mut self) {
        if let Some(mut renderer) = self.renderer.take() {
            renderer.suspend();
        }
    }
}

/// Non-owning handle to the primary renderer's active `ScenePainter` scoped to
/// a single synchronous `render` closure.
pub struct PrimaryPainterRef<'a> {
    ptr: NonNull<()>,
    // Invariant in `'a` so nested `render` scopes cannot swap handles.
    _scope: PhantomData<fn(&'a ()) -> &'a ()>,
}

impl PrimaryPainterRef<'_> {
    #[inline]
    fn as_ref(&self) -> &PrimaryPainter<'_> {
        // SAFETY: `ptr` comes from an exclusive `&mut PrimaryPainter<'b>` inside
        // `draw_primary` that outlives the synchronous `draw` closure. Invariance
        // prevents handle swapping across scopes, `PrimaryPainterRef` is neither
        // `Clone`, `Copy`, nor `Drop`, layout is lifetime-independent, and no
        // `RenderContext`/`PaintScene` method retains or returns `Self`'s lifetime.
        unsafe { self.ptr.cast::<PrimaryPainter<'_>>().as_ref() }
    }

    #[inline]
    fn as_mut(&mut self) -> &mut PrimaryPainter<'_> {
        // SAFETY: Same invariants as `as_ref`; the mutable borrow is scoped to the
        // single forwarded method invocation.
        unsafe { self.ptr.cast::<PrimaryPainter<'_>>().as_mut() }
    }
}

/// Direct-forwarding scene painter wrapping either the active primary renderer
/// or the softbuffer CPU fallback without an intermediate `Scene` recording pass.
pub enum FallbackScenePainter<'a> {
    Primary(PrimaryPainterRef<'a>),
    Software(
        &'a mut <SoftbufferWindowRenderer<VelloCpuImageRenderer> as WindowRenderer>::ScenePainter<
            'static,
        >,
    ),
}

pub(super) fn draw_primary(
    painter: &mut PrimaryPainter<'_>,
    draw: impl FnOnce(&mut FallbackScenePainter<'_>),
) {
    let mut wrapped = FallbackScenePainter::Primary(PrimaryPainterRef {
        ptr: NonNull::from(painter).cast::<()>(),
        _scope: PhantomData,
    });
    draw(&mut wrapped);
}

pub(super) fn draw_software(
    painter: &mut SoftwarePainter,
    draw: impl FnOnce(&mut FallbackScenePainter<'_>),
) {
    let mut wrapped = FallbackScenePainter::Software(painter);
    draw(&mut wrapped);
}

impl RenderContext for FallbackScenePainter<'_> {
    #[inline]
    fn try_register_custom_resource(
        &mut self,
        resource: Box<dyn Any>,
    ) -> Result<ResourceId, RegisterResourceError> {
        match self {
            Self::Primary(painter) => painter.as_mut().try_register_custom_resource(resource),
            Self::Software(painter) => painter.try_register_custom_resource(resource),
        }
    }

    #[inline]
    fn unregister_resource(&mut self, id: ResourceId) {
        match self {
            Self::Primary(painter) => painter.as_mut().unregister_resource(id),
            Self::Software(painter) => painter.unregister_resource(id),
        }
    }

    #[inline]
    fn renderer_specific_context(&self) -> Option<Box<dyn Any>> {
        match self {
            Self::Primary(painter) => painter.as_ref().renderer_specific_context(),
            Self::Software(painter) => painter.renderer_specific_context(),
        }
    }
}

impl PaintScene for FallbackScenePainter<'_> {
    #[inline]
    fn reset(&mut self) {
        match self {
            Self::Primary(painter) => painter.as_mut().reset(),
            Self::Software(painter) => painter.reset(),
        }
    }

    #[inline]
    fn push_layer(
        &mut self,
        fill: Fill,
        blend: impl Into<BlendMode>,
        alpha: f32,
        transform: Affine,
        clip: &impl Shape,
        filter: Option<Arc<Filter>>,
        backdrop_filter: Option<Arc<Filter>>,
    ) {
        match self {
            Self::Primary(painter) => painter.as_mut().push_layer(
                fill,
                blend,
                alpha,
                transform,
                clip,
                filter,
                backdrop_filter,
            ),
            Self::Software(painter) => {
                painter.push_layer(fill, blend, alpha, transform, clip, filter, backdrop_filter)
            }
        }
    }

    #[inline]
    fn push_clip_layer(&mut self, fill: Fill, transform: Affine, clip: &impl Shape) {
        match self {
            Self::Primary(painter) => painter.as_mut().push_clip_layer(fill, transform, clip),
            Self::Software(painter) => painter.push_clip_layer(fill, transform, clip),
        }
    }

    #[inline]
    fn pop_layer(&mut self) {
        match self {
            Self::Primary(painter) => painter.as_mut().pop_layer(),
            Self::Software(painter) => painter.pop_layer(),
        }
    }

    #[inline]
    fn stroke<'a>(
        &mut self,
        style: &Stroke,
        transform: Affine,
        brush: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
    ) {
        match self {
            Self::Primary(painter) => {
                painter
                    .as_mut()
                    .stroke(style, transform, brush, brush_transform, shape)
            }
            Self::Software(painter) => {
                painter.stroke(style, transform, brush, brush_transform, shape)
            }
        }
    }

    #[inline]
    fn fill<'a>(
        &mut self,
        style: Fill,
        transform: Affine,
        brush: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
    ) {
        match self {
            Self::Primary(painter) => {
                painter
                    .as_mut()
                    .fill(style, transform, brush, brush_transform, shape)
            }
            Self::Software(painter) => {
                painter.fill(style, transform, brush, brush_transform, shape)
            }
        }
    }

    #[inline]
    fn draw_glyphs<'a, 's: 'a>(
        &'s mut self,
        font: &'a FontData,
        font_size: f32,
        hint: bool,
        normalized_coords: &'a [NormalizedCoord],
        embolden: Vec2,
        style: impl Into<StyleRef<'a>>,
        brush: impl Into<PaintRef<'a>>,
        brush_alpha: f32,
        transform: Affine,
        glyph_transform: Option<Affine>,
        glyphs: impl Iterator<Item = Glyph> + Clone,
    ) {
        match self {
            Self::Primary(painter) => painter.as_mut().draw_glyphs(
                font,
                font_size,
                hint,
                normalized_coords,
                embolden,
                style,
                brush,
                brush_alpha,
                transform,
                glyph_transform,
                glyphs,
            ),
            Self::Software(painter) => painter.draw_glyphs(
                font,
                font_size,
                hint,
                normalized_coords,
                embolden,
                style,
                brush,
                brush_alpha,
                transform,
                glyph_transform,
                glyphs,
            ),
        }
    }

    #[inline]
    fn draw_box_shadow(
        &mut self,
        transform: Affine,
        rect: Rect,
        brush: Color,
        radius: f64,
        std_dev: f64,
    ) {
        match self {
            Self::Primary(painter) => painter
                .as_mut()
                .draw_box_shadow(transform, rect, brush, radius, std_dev),
            Self::Software(painter) => {
                painter.draw_box_shadow(transform, rect, brush, radius, std_dev)
            }
        }
    }

    #[inline]
    fn append_scene(&mut self, scene: Scene, scene_transform: Affine) {
        match self {
            Self::Primary(painter) => painter.as_mut().append_scene(scene, scene_transform),
            Self::Software(painter) => painter.append_scene(scene, scene_transform),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyrender::ImageRenderer;

    #[test]
    fn software_fallback_forwards_draw_commands_directly() {
        let mut renderer = VelloCpuImageRenderer::new(16, 16);
        let mut out = Vec::new();
        renderer.render_to_vec(
            |cpu_painter| {
                draw_software(cpu_painter, |painter| {
                    assert!(matches!(painter, FallbackScenePainter::Software(_)));
                    painter.fill(
                        Fill::NonZero,
                        Affine::IDENTITY,
                        Color::from_rgba8(255, 0, 0, 255),
                        None,
                        &Rect::new(0.0, 0.0, 16.0, 16.0),
                    );
                });
            },
            &mut out,
        );
        assert_eq!(out.len(), 16 * 16 * 4);
        assert_eq!(&out[..4], &[255, 0, 0, 255]);
    }
}
