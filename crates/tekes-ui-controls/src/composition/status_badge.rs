//! Passive solid badge; the original View is the sole painting/layout authority.
use super::*;
use crate::{
    extended::StatusBadge,
    feedback_view::{StatusBadgeView, ViewLayout},
};
/// Presentation style for [`StatusBadgeContent`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusBadgePresentation {
    /// Traditional solid pill capsule (opt-in legacy visual style).
    Capsule,
    /// Minimal 6pt status dot paired with plain monochrome caption text and no pill fill.
    #[default]
    Dot,
}

#[derive(Clone, Debug)]
pub struct StatusBadgeContent {
    model: StatusBadge,
    label: String,
    name: Option<String>,
    description: Option<String>,
    decorative: bool,
    presentation: StatusBadgePresentation,
    view: StatusBadgeView,
}
impl StatusBadgeContent {
    pub fn new(model: StatusBadge, label: impl Into<String>) -> Result<Self, CompositionError> {
        let next = Self {
            model,
            label: label.into(),
            name: None,
            description: None,
            decorative: false,
            presentation: StatusBadgePresentation::Dot,
            view: StatusBadgeView::default(),
        };
        next.validate()?;
        Ok(next)
    }
    pub fn decorative(model: StatusBadge, label: impl Into<String>) -> Self {
        Self {
            model,
            label: label.into(),
            name: None,
            description: None,
            decorative: true,
            presentation: StatusBadgePresentation::Dot,
            view: StatusBadgeView::default(),
        }
    }
    pub fn with_presentation(mut self, presentation: StatusBadgePresentation) -> Self {
        self.presentation = presentation;
        self
    }
    pub fn set_presentation(&mut self, presentation: StatusBadgePresentation) -> bool {
        if self.presentation == presentation {
            return false;
        }
        self.presentation = presentation;
        true
    }
    pub fn presentation(&self) -> StatusBadgePresentation {
        self.presentation
    }
    pub fn model(&self) -> StatusBadge {
        self.model
    }
    pub fn label(&self) -> &str {
        &self.label
    }
    pub fn layout(&self) -> ViewLayout {
        self.view.layout()
    }
    /// Validate the complete proposed state before replacing any retained field.
    pub fn update(
        &mut self,
        model: StatusBadge,
        label: impl Into<String>,
        name: Option<String>,
        description: Option<String>,
        decorative: bool,
    ) -> Result<(), CompositionError> {
        let next = Self {
            model,
            label: label.into(),
            name,
            description,
            decorative,
            presentation: self.presentation,
            view: self.view,
        };
        next.validate()?;
        *self = next;
        Ok(())
    }
}
impl Component for StatusBadgeContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if (!self.decorative && self.label.trim().is_empty())
            || self.name.as_ref().is_some_and(|s| s.trim().is_empty())
        {
            return Err(CompositionError::EmptyAccessibleName);
        }
        Ok(())
    }
    fn semantic_hidden(&self) -> bool {
        self.decorative
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        match self.presentation {
            StatusBadgePresentation::Capsule => MeasuredChild::new(
                StatusBadgeView::measure_capsule(text, &self.label, clean_size(available))
                    .unwrap_or_default(),
            ),
            StatusBadgePresentation::Dot => {
                let available = clean_size(available);
                let dot = proposal::metric("size", "size-dot").unwrap_or(6.0);
                if self.label.is_empty() {
                    let line_h = proposal::TextRole::UiCaption.style().line_height.max(dot);
                    return MeasuredChild::new(Size::new(
                        dot.min(available.width).max(0.0),
                        line_h.min(available.height).max(0.0),
                    ));
                }
                let gap = tekes_ui_tokens::Spacing::Tight.value();
                let max_text_w = (available.width - dot - gap).max(0.0);
                let measured = text.measure(&self.label, proposal::TextRole::UiCaption, max_text_w);
                let base_size = proposal::TextRole::UiCaption.style().size;
                let scale = if base_size > 0.0 {
                    let resolved = text.resolved_font_size(proposal::TextRole::UiCaption);
                    if resolved.is_finite() && resolved > 0.0 {
                        resolved / base_size
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                let min_text_h =
                    (proposal::TextRole::UiCaption.style().line_height * scale).max(dot);
                MeasuredChild::new(Size::new(
                    (dot + gap + measured.width).min(available.width).max(0.0),
                    measured
                        .height
                        .max(min_text_h)
                        .min(available.height)
                        .max(0.0),
                ))
            }
        }
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        match self.presentation {
            StatusBadgePresentation::Capsule => {
                self.view
                    .set_surface(theme.surface())
                    .expect("validated inherited Surface");
                let label_frame = StatusBadgeView::capsule_label_frame(frame);
                self.view
                    .render_labelled(
                        scene,
                        text,
                        self.model,
                        &self.label,
                        frame,
                        label_frame,
                        Some(clip),
                        theme.palette,
                    )
                    .expect("finite parent allocation");
            }
            StatusBadgePresentation::Dot => {
                let Some(visible) = frame.intersection(&clip).filter(|r| !r.is_empty()) else {
                    return;
                };
                let dot_diameter = proposal::metric("size", "size-dot").unwrap_or(6.0);
                let gap = tekes_ui_tokens::Spacing::Tight.value();
                let fallback_ink = tekes_ui_tokens::surface_palette::resolve_surface(
                    theme.palette,
                    theme.surface(),
                    "content",
                    "rest",
                )
                .expect("validated StatusBadge Dot Surface packet")
                .text;
                let (dot_role, label_role, hollow) = match self.model {
                    StatusBadge::Info => ("c-status-dot-info", "c-status-dot-label-info", true),
                    StatusBadge::Running => {
                        ("c-status-dot-running", "c-status-dot-label-running", false)
                    }
                    StatusBadge::Succeeded => (
                        "c-status-dot-succeeded",
                        "c-status-dot-label-succeeded",
                        false,
                    ),
                    StatusBadge::Failed => {
                        ("c-status-dot-failed", "c-status-dot-label-failed", false)
                    }
                };
                let dot_ink = theme.palette.color(dot_role).unwrap_or(fallback_ink);
                let label_ink = theme.palette.color(label_role).unwrap_or(fallback_ink);
                let radius = dot_diameter * 0.5;
                let dot_y = frame.min_y() + ((frame.size.height - dot_diameter).max(0.0) * 0.5);
                let dot_rect = Rect::new(frame.min_x(), dot_y, dot_diameter, dot_diameter);
                let text_x = (frame.min_x() + dot_diameter + gap).min(frame.max_x());
                let text_rect = Rect::new(
                    text_x,
                    frame.min_y(),
                    (frame.max_x() - text_x).max(0.0),
                    frame.size.height.max(0.0),
                );
                scene.push_clip(visible);
                let dot_quad = if hollow {
                    tekes_ui_scene::Quad::new(dot_rect, tekes_ui_tokens::Rgba::new(0., 0., 0., 0.))
                        .with_corner_radius(radius)
                        .with_border(1.25, dot_ink)
                } else {
                    tekes_ui_scene::Quad::new(dot_rect, dot_ink).with_corner_radius(radius)
                };
                scene.push_quad(dot_quad);
                if !self.label.is_empty() && !text_rect.is_empty() {
                    text.draw(
                        scene,
                        &self.label,
                        proposal::TextRole::UiCaption,
                        text_rect,
                        ButtonTextAlign::Leading,
                        theme.foreground.unwrap_or(label_ink),
                    );
                }
                scene.pop_clip();
            }
        }
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(
            ContentRole::Text,
            self.name.as_deref().unwrap_or(&self.label),
        );
        s.description = self.description.clone();
        s
    }
    // Default events, focus, editor, range and animation remain passive.
}

/// Passive neutral badge sharing `UiCaption` text metrics and inherited Surface frame tokens.
#[derive(Clone, Debug)]
pub struct BadgeContent {
    label: String,
    name: Option<String>,
    description: Option<String>,
    decorative: bool,
}

impl BadgeContent {
    pub fn new(label: impl Into<String>) -> Result<Self, CompositionError> {
        let next = Self {
            label: label.into(),
            name: None,
            description: None,
            decorative: false,
        };
        next.validate()?;
        Ok(next)
    }

    pub fn decorative(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            name: None,
            description: None,
            decorative: true,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// Validate the complete proposed state before replacing any retained field.
    pub fn update(
        &mut self,
        label: impl Into<String>,
        name: Option<String>,
        description: Option<String>,
        decorative: bool,
    ) -> Result<(), CompositionError> {
        let next = Self {
            label: label.into(),
            name,
            description,
            decorative,
        };
        next.validate()?;
        *self = next;
        Ok(())
    }
}

impl Component for BadgeContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if (!self.decorative && self.label.trim().is_empty())
            || self.name.as_ref().is_some_and(|s| s.trim().is_empty())
        {
            return Err(CompositionError::EmptyAccessibleName);
        }
        Ok(())
    }
    fn semantic_hidden(&self) -> bool {
        self.decorative
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        let available = clean_size(available);
        let pad_x = tekes_ui_tokens::Spacing::Snug.value();
        let pad_y = tekes_ui_tokens::Spacing::Micro.value();
        let measured = text.measure(
            &self.label,
            proposal::TextRole::UiCaption,
            (available.width - pad_x * 2.).max(0.),
        );
        MeasuredChild::new(Size::new(
            (measured.width + pad_x * 2.).min(available.width).max(0.),
            (measured
                .height
                .max(proposal::TextRole::UiCaption.style().line_height)
                + pad_y * 2.)
                .min(available.height)
                .max(0.),
        ))
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        let Some(visible) = frame.intersection(&clip).filter(|r| !r.is_empty()) else {
            return;
        };
        let colors = tekes_ui_tokens::surface_palette::resolve_surface(
            theme.palette,
            theme.surface(),
            "surface-frame",
            "rest",
        )
        .expect("validated BadgeContent Surface packet");
        let radius = proposal::metric("radius", "radius-badge")
            .unwrap_or(4.)
            .min(frame.size.width.min(frame.size.height) * 0.5);
        let pad_x = tekes_ui_tokens::Spacing::Snug.value();
        let pad_y = tekes_ui_tokens::Spacing::Micro.value();
        let ix = pad_x.min(frame.size.width.max(0.) * 0.5);
        let iy = pad_y.min(frame.size.height.max(0.) * 0.5);
        let label_frame = Rect::new(
            frame.min_x() + ix,
            frame.min_y() + iy,
            (frame.size.width - ix * 2.).max(0.),
            (frame.size.height - iy * 2.).max(0.),
        );
        scene.push_clip(visible);
        let mut quad =
            tekes_ui_scene::Quad::new(frame, colors.background).with_corner_radius(radius);
        if let Some(boundary) = colors.boundary {
            let (width, _) = crate::paint::decorative_border(theme.palette, text.backing_scale());
            quad = quad.with_border(width, boundary);
        }
        scene.push_quad(quad);
        if !self.label.is_empty() && !label_frame.is_empty() {
            text.draw(
                scene,
                &self.label,
                proposal::TextRole::UiCaption,
                label_frame,
                ButtonTextAlign::Center,
                theme.foreground.unwrap_or(colors.text),
            );
        }
        scene.pop_clip();
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(
            ContentRole::Text,
            self.name.as_deref().unwrap_or(&self.label),
        );
        s.description = self.description.clone();
        s
    }
}

#[cfg(test)]
mod badge_content_tests {
    use super::*;

    struct TinyText;
    impl ButtonTextRenderer for TinyText {
        fn measure(&mut self, label: &str, _: proposal::TextRole, max_width: f32) -> Size {
            Size::new((label.len() as f32 * 6.0).min(max_width), 8.0)
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            _: tekes_ui_tokens::Rgba,
        ) {
        }
    }

    #[test]
    fn badge_content_uses_snug_horizontal_padding_and_caption_line_height_floor() {
        let mut badge = BadgeContent::new("Tag").unwrap();
        let size = badge.measure(&mut TinyText, Size::new(200.0, 100.0)).size;
        let expected_w = 3.0 * 6.0 + tekes_ui_tokens::Spacing::Snug.value() * 2.0;
        let expected_h = proposal::TextRole::UiCaption.style().line_height
            + tekes_ui_tokens::Spacing::Micro.value() * 2.0;
        assert_eq!(size, Size::new(expected_w, expected_h));
    }
}
