//! Syntax ink for the original editable surface. No source copy or second layout.
use crate::composition::{
    RichBlockKind,
    rich_content::{
        CachedRichPaint, RichRenderer,
        syntax::{CodeSpan, parse_code_slice},
    },
};
use crate::{ButtonTextRenderer, TextSurface, TextSurfaceTextRenderer};
use tekes_ui_scene::{Point, Rect, Scene};
use tekes_ui_text::Paragraph;
use tekes_ui_tokens::{Palette, Rgba};

#[derive(Debug)]
pub(super) struct CodeHighlight {
    language: String,
    spans: Option<Vec<CodeSpan>>,
    paint: Option<CachedRichPaint>,
    #[cfg(test)]
    pub(super) parses: usize,
}

impl CodeHighlight {
    pub(super) fn new(language: String) -> Option<Box<Self>> {
        (!language.trim().is_empty()).then(|| {
            Box::new(Self {
                language,
                spans: None,
                paint: None,
                #[cfg(test)]
                parses: 0,
            })
        })
    }

    pub(super) fn prepare(&mut self, surface: &TextSurface, changed: bool) {
        if changed || self.spans.is_none() {
            #[cfg(test)]
            {
                self.parses += 1;
            }
            self.spans = Some(
                parse_code_slice(self.language.trim(), surface.shaped(), 0).unwrap_or_default(),
            );
            self.paint = None;
        }
        let Some(paragraph) = surface.paragraph() else {
            self.paint = None;
            return;
        };
        let spans = self.spans.as_deref().unwrap_or_default();
        if !spans.is_empty()
            && self
                .paint
                .as_ref()
                .is_none_or(|paint| !paint.matches(paragraph))
        {
            self.paint = Some(CachedRichPaint::build_ranges(
                paragraph,
                &[(0..paragraph.utf16_len, RichBlockKind::Code)],
                spans,
            ));
        }
    }

    pub(super) fn renderer<'a>(
        &'a self,
        host: &'a mut dyn ButtonTextRenderer,
        surface: &TextSurface,
        palette: Palette,
        reveal: Option<&'a crate::composition::text_reveal::RevealFrame>,
    ) -> Option<CodeRenderer<'a>> {
        if surface.input.disabled {
            return None;
        }
        let paint = self.paint.as_ref()?;
        let paragraph = surface.paragraph()?;
        if !paint.matches(paragraph) {
            return None;
        }
        let caret_visible = host.text_surface_host()?.caret_visible();
        Some(CodeRenderer {
            host,
            base: Some(paint),
            palette,
            caret_visible,
            reveal,
        })
    }
}

pub(super) struct CodeRenderer<'a> {
    host: &'a mut dyn ButtonTextRenderer,
    base: Option<&'a CachedRichPaint>,
    palette: Palette,
    pub(super) caret_visible: bool,
    reveal: Option<&'a crate::composition::text_reveal::RevealFrame>,
}

impl TextSurfaceTextRenderer for CodeRenderer<'_> {
    fn push_visible(
        &mut self,
        scene: &mut Scene,
        paragraph: &Paragraph,
        origin: Point,
        ink: Rgba,
        clip: Rect,
    ) {
        // TextSurface draws the retained paragraph once, then redraws it through
        // each selection clip. Never recolor those selected-text passes.
        if let Some(paint) = self.base.take() {
            RichRenderer::new(self.host, &[], &[], &[], Some(paint), Some(self.palette))
                .with_text_reveal(self.reveal)
                .push_visible(scene, paragraph, origin, ink, clip);
        } else if let Some(host) = self.host.text_surface_host() {
            if let Some(reveal) = self.reveal.filter(|frame| !frame.is_settled()) {
                crate::composition::text_reveal::push_paragraph_revealed(
                    host, scene, paragraph, origin, ink, clip, reveal,
                );
            } else {
                host.push_visible(scene, paragraph, origin, ink, clip);
            }
        }
    }
}
