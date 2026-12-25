//! Passive two-slot container that layers a floating overlay child over a full-rect
//! base child at an anchored position without affecting the base child's layout size
//! or baseline.

use super::{
    ButtonTextRenderer, Component, Content, ContentTheme, CurveSubtreeCapability, Lifecycle,
    MeasuredChild, Rect, Size,
};
use crate::layout::Insets;

/// Edge/corner anchor for the floating child inside [`FloatingOverlayContent`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayAnchor {
    TopLeading,
    TopCenter,
    TopTrailing,
    TopFill,
    BottomLeading,
    #[default]
    BottomCenter,
    BottomTrailing,
    BottomFill,
}

/// Two-slot container: `children[0]` occupies the full bounds, while `children[1]`
/// floats above it at `anchor` inset by `insets`.
///
/// When `children[1]` measures empty (`width <= 0.0 || height <= 0.0`), it is arranged
/// at an empty rect and empty clip so it neither paints nor intercepts pointer input.
/// Unconsumed `Scroll` events over the floating child fall through to `children[0]`.
#[derive(Debug)]
pub struct FloatingOverlayContent {
    children: Vec<Content>,
    anchor: OverlayAnchor,
    insets: Insets,
    arranged: bool,
}

impl FloatingOverlayContent {
    /// Construct an anchored overlay container. Non-finite or negative insets are clamped to `0.0`.
    pub fn new(base: Content, overlay: Content, anchor: OverlayAnchor, insets: Insets) -> Self {
        let clamp = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let insets = Insets::new(
            clamp(insets.top),
            clamp(insets.right),
            clamp(insets.bottom),
            clamp(insets.left),
        );
        Self {
            children: vec![base, overlay],
            anchor,
            insets,
            arranged: false,
        }
    }

    pub fn anchor(&self) -> OverlayAnchor {
        self.anchor
    }

    pub fn insets(&self) -> Insets {
        self.insets
    }

    pub fn base(&self) -> &Content {
        &self.children[0]
    }

    pub fn overlay(&self) -> &Content {
        &self.children[1]
    }

    fn compute_overlay_rect(&self, frame: Rect, measured: Size) -> Rect {
        let avail_w = (frame.size.width - self.insets.left - self.insets.right).max(0.0);
        let avail_h = (frame.size.height - self.insets.top - self.insets.bottom).max(0.0);
        let w = match self.anchor {
            OverlayAnchor::TopFill | OverlayAnchor::BottomFill => avail_w,
            _ => measured.width.max(0.0).min(avail_w),
        };
        let h = measured.height.max(0.0).min(avail_h);
        let inner_x = frame.min_x() + self.insets.left;
        let inner_y = frame.min_y() + self.insets.top;
        let x = match self.anchor {
            OverlayAnchor::TopLeading
            | OverlayAnchor::BottomLeading
            | OverlayAnchor::TopFill
            | OverlayAnchor::BottomFill => inner_x,
            OverlayAnchor::TopCenter | OverlayAnchor::BottomCenter => {
                inner_x + ((avail_w - w) * 0.5).floor().max(0.0)
            }
            OverlayAnchor::TopTrailing | OverlayAnchor::BottomTrailing => inner_x + (avail_w - w),
        };
        let y = match self.anchor {
            OverlayAnchor::TopLeading
            | OverlayAnchor::TopCenter
            | OverlayAnchor::TopTrailing
            | OverlayAnchor::TopFill => inner_y,
            OverlayAnchor::BottomLeading
            | OverlayAnchor::BottomCenter
            | OverlayAnchor::BottomTrailing
            | OverlayAnchor::BottomFill => inner_y + (avail_h - h),
        };
        Rect::new(x, y, w, h)
    }
}

impl Component for FloatingOverlayContent {
    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }

    fn fixed_slots(&self) -> bool {
        true
    }

    fn host_reveal_passthrough(&self) -> bool {
        self.arranged
    }

    fn ignores_pointer_actions(&self) -> bool {
        true
    }

    fn forwards_unhandled_scroll_to_siblings(&self) -> bool {
        true
    }

    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }

    fn validate(&self) -> Result<(), super::CompositionError> {
        if self.children.len() != 2 {
            Err(super::CompositionError::InvalidSlotCount)
        } else {
            Ok(())
        }
    }

    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.arranged = false;
        }
    }

    fn children(&self) -> &[Content] {
        &self.children
    }

    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.children[0].measure(text, available)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.arranged = true;
        self.children[0].arrange(text, frame, clip);

        let avail = Size::new(
            (frame.size.width - self.insets.left - self.insets.right).max(0.0),
            (frame.size.height - self.insets.top - self.insets.bottom).max(0.0),
        );
        let measured = self.children[1].measure(text, avail).size;
        if !measured.width.is_finite()
            || !measured.height.is_finite()
            || measured.width <= 0.0
            || measured.height <= 0.0
        {
            self.children[1].arrange(text, Rect::default(), Rect::default());
        } else {
            let rect = self.compute_overlay_rect(frame, measured);
            self.children[1].arrange(text, rect, clip);
        }
    }

    fn paint(
        &mut self,
        _scene: &mut tekes_ui_scene::Scene,
        _text: &mut dyn ButtonTextRenderer,
        _frame: Rect,
        _clip: Rect,
        _theme: ContentTheme,
    ) {
    }
}

/// Passive backdrop container that paints a vertical linear gradient fade using the
/// resolved inherited surface ground color (for example, fading scrolled content
/// smoothly behind a floating composer bar).
///
/// The gradient spans the top `fade_height` points from `top_alpha` to `bottom_alpha`;
/// any remaining height below `fade_height` is filled uniformly with `bottom_alpha`.
/// All pointer events pass straight through to siblings/base layers.
#[derive(Debug)]
pub struct GradientFadeContent {
    children: Vec<Content>,
    fade_height: f32,
    top_alpha: f32,
    bottom_alpha: f32,
    arranged: bool,
}

impl GradientFadeContent {
    /// Wrap `child` in a passive vertical gradient backdrop using the inherited surface ground.
    pub fn new(child: Content, fade_height: f32, top_alpha: f32, bottom_alpha: f32) -> Self {
        let clamp01 = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Self {
            children: vec![child],
            fade_height: if fade_height.is_finite() {
                fade_height.max(0.0)
            } else {
                0.0
            },
            top_alpha: clamp01(top_alpha),
            bottom_alpha: clamp01(bottom_alpha),
            arranged: false,
        }
    }
}

impl Component for GradientFadeContent {
    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }

    fn fixed_slots(&self) -> bool {
        true
    }

    fn host_reveal_passthrough(&self) -> bool {
        self.arranged
    }

    fn ignores_pointer_actions(&self) -> bool {
        true
    }

    fn forwards_unhandled_scroll_to_siblings(&self) -> bool {
        true
    }

    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }

    fn validate(&self) -> Result<(), super::CompositionError> {
        if self.children.len() != 1 {
            Err(super::CompositionError::InvalidSlotCount)
        } else {
            Ok(())
        }
    }

    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.arranged = false;
        }
    }

    fn children(&self) -> &[Content] {
        &self.children
    }

    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.children[0].measure(text, available)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.arranged = true;
        self.children[0].arrange(text, frame, clip);
    }

    fn paint(
        &mut self,
        scene: &mut tekes_ui_scene::Scene,
        _text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        if frame.size.width <= 0.0 || frame.size.height <= 0.0 {
            return;
        }
        let Some(visible) = frame.intersection(&clip) else {
            return;
        };
        let ground = tekes_ui_tokens::surface_palette::resolve_surface(
            theme.palette,
            theme.surface(),
            "ground",
            "rest",
        )
        .ok()
        .map(|c| c.background)
        .or_else(|| theme.palette.color("document-canvas"))
        .unwrap_or_else(|| tekes_ui_tokens::Rgba::new(1.0, 1.0, 1.0, 1.0));
        let fade_h = self.fade_height.min(frame.size.height);
        scene.push_clip(visible);
        if fade_h > 0.0 {
            let fade_rect = Rect::new(frame.min_x(), frame.min_y(), frame.size.width, fade_h);
            scene.push_quad(
                tekes_ui_scene::Quad::new(fade_rect, ground.with_alpha(self.top_alpha))
                    .with_vertical_gradient(ground.with_alpha(self.bottom_alpha)),
            );
        }
        let solid_h = frame.size.height - fade_h;
        if solid_h > 0.0 && self.bottom_alpha > 0.0 {
            let solid_rect = Rect::new(
                frame.min_x(),
                frame.min_y() + fade_h,
                frame.size.width,
                solid_h,
            );
            scene.push_quad(tekes_ui_scene::Quad::new(
                solid_rect,
                ground.with_alpha(self.bottom_alpha),
            ));
        }
        scene.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScrollArea;
    use crate::composition::{
        Button, ComponentId, ContentActionKind, ContentEvent, ContentHost, FloatingSurface,
        PointerButton, PointerEvent, PointerPhase, ScrollContent, StackContent, TextContent,
    };
    use tekes_ui_scene::{Point, Scene};
    use tekes_ui_tokens::Theme;

    #[derive(Default)]
    struct DummyText;
    impl ButtonTextRenderer for DummyText {
        fn measure(
            &mut self,
            text: &str,
            _role: tekes_ui_tokens::proposal::TextRole,
            _: f32,
        ) -> Size {
            Size::new((text.len() as f32 * 7.0).max(20.0), 20.0)
        }
        fn draw(
            &mut self,
            scene: &mut Scene,
            _text: &str,
            _role: tekes_ui_tokens::proposal::TextRole,
            frame: Rect,
            _align: crate::ButtonTextAlign,
            ink: tekes_ui_tokens::Rgba,
        ) {
            scene.push_quad(tekes_ui_scene::Quad::new(frame, ink));
        }
    }

    #[test]
    fn floating_overlay_preserves_base_size_anchors_bottom_center_and_forwards_scroll() {
        const OVERLAY_ROOT: ComponentId = ComponentId(1);
        const SCROLL_ID: ComponentId = ComponentId(2);
        const INNER_ID: ComponentId = ComponentId(3);
        const SLOT_ID: ComponentId = ComponentId(4);
        const DISC_ID: ComponentId = ComponentId(5);
        const BTN_ID: ComponentId = ComponentId(6);

        let lines: Vec<Content> = (0..40)
            .map(|i| Content::new(ComponentId(100 + i), TextContent::new(format!("Line {i}"))))
            .collect();
        let scroll = Content::new(
            SCROLL_ID,
            ScrollContent::new(
                ScrollArea::default(),
                Content::new(INNER_ID, StackContent::vertical(4.0, lines)),
            ),
        );
        let slot = Content::new(SLOT_ID, StackContent::horizontal(0.0, Vec::new()));
        let root = Content::new(
            OVERLAY_ROOT,
            FloatingOverlayContent::new(
                scroll,
                slot,
                OverlayAnchor::BottomCenter,
                Insets::new(0.0, 0.0, 12.0, 0.0),
            ),
        );

        let mut host = ContentHost::with_actions(root).expect("overlay host");
        let mut text = DummyText;
        let bounds = Rect::new(0.0, 0.0, 400.0, 200.0);
        let render = |h: &mut ContentHost, t: &mut DummyText| {
            let mut scene = Scene::new();
            h.render(&mut scene, t, bounds, bounds, Theme::LIGHT.into())
                .unwrap();
            scene
        };

        render(&mut host, &mut text);
        let base_frame_empty = host.get(SCROLL_ID).unwrap().frame();
        assert!(host.get(SLOT_ID).unwrap().frame().is_empty());

        // Mount circular floating button in overlay slot.
        let mut btn = Button::new("v")
            .with_accessible_name("Jump")
            .with_circular(true);
        btn.set_toolbar_icon_slot(true);
        let disc = Content::new(
            DISC_ID,
            FloatingSurface::new(Content::new(BTN_ID, btn).preserving_focus())
                .with_padding(Insets::ZERO)
                .with_viewport_margin(0.0)
                .with_circular(true),
        );
        host.insert(SLOT_ID, disc).unwrap();

        let scene = render(&mut host, &mut text);
        let base_frame_mounted = host.get(SCROLL_ID).unwrap().frame();
        assert_eq!(
            base_frame_empty, base_frame_mounted,
            "floating overlay must never shrink or shift base scroll viewport"
        );
        assert!(
            scene.primitives().iter().any(|p| {
                matches!(
                    p,
                    tekes_ui_scene::Primitive::Quad(q)
                        if (q.corner_radii.top_left - q.rect.size.height * 0.5).abs() < 0.5
                )
            }),
            "circular FloatingSurface and Button must paint circular corner radius"
        );

        let btn_frame = host.get(BTN_ID).unwrap().frame();
        assert!(
            ((btn_frame.center().x) - bounds.center().x).abs() <= 1.0,
            "overlay button must be horizontally centered: {btn_frame:?}"
        );
        assert!(
            (bounds.max_y() - btn_frame.max_y() - 12.0).abs() <= 0.5,
            "overlay button must sit 12pt above bottom edge: {btn_frame:?}"
        );

        // Scroll directly on top of the floating button forwards to ScrollContent.
        let btn_center = btn_frame.center();
        let before_scroll = host
            .get(SCROLL_ID)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset()
            .y;
        let scroll_resp = host.event(&ContentEvent::Scroll {
            position: btn_center,
            delta: Point::new(0.0, 48.0),
            precise: true,
            begin: false,
            end: false,
            momentum: false,
            time: 0.0,
        });
        assert!(
            scroll_resp.consumed,
            "scroll over overlay must be consumed by base ScrollContent"
        );
        let after_scroll = host
            .get(SCROLL_ID)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset()
            .y;
        assert!(
            after_scroll > before_scroll,
            "scroll over overlay must move base ScrollContent ({before_scroll} -> {after_scroll})"
        );

        // Primary pointer click on the overlay button activates it.
        let move_evt = ContentEvent::Pointer(PointerEvent {
            position: btn_center,
            phase: PointerPhase::Move,
            button: None,
            click_count: 0,
            modifiers: Default::default(),
        });
        let down_evt = ContentEvent::Pointer(PointerEvent {
            position: btn_center,
            phase: PointerPhase::Down,
            button: Some(PointerButton::Primary),
            click_count: 1,
            modifiers: Default::default(),
        });
        let up_evt = ContentEvent::Pointer(PointerEvent {
            position: btn_center,
            phase: PointerPhase::Up,
            button: Some(PointerButton::Primary),
            click_count: 1,
            modifiers: Default::default(),
        });
        host.event(&move_evt);
        let down_resp = host.event(&down_evt);
        assert!(
            down_resp.consumed,
            "overlay button must consume PointerDown"
        );
        let up_resp = host.event(&up_evt);
        assert!(
            up_resp.activated,
            "overlay button must activate on PointerUp"
        );
        let actions = host.drain_actions();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].target, BTN_ID);
        assert_eq!(actions[0].kind, ContentActionKind::Activate);
    }

    #[test]
    fn bottom_fill_and_gradient_fade_span_full_width_and_emit_vertical_gradient() {
        const ROOT: ComponentId = ComponentId(1);
        const BASE: ComponentId = ComponentId(2);
        const FADE: ComponentId = ComponentId(3);
        const CHILD: ComponentId = ComponentId(4);

        let base = Content::new(BASE, TextContent::new("Base content"));
        let child = Content::new(CHILD, TextContent::new("Floating bar"));
        let overlay = Content::new(FADE, GradientFadeContent::new(child, 28.0, 0.0, 0.94));
        let root = Content::new(
            ROOT,
            FloatingOverlayContent::new(base, overlay, OverlayAnchor::BottomFill, Insets::ZERO),
        );
        let mut host = ContentHost::new(root).expect("host");
        let mut text = DummyText;
        let bounds = Rect::new(0.0, 0.0, 320.0, 200.0);
        let mut scene = Scene::new();
        host.render(&mut scene, &mut text, bounds, bounds, Theme::LIGHT.into())
            .unwrap();
        let fade_frame = host.get(FADE).unwrap().frame();
        assert_eq!(fade_frame.size.width, bounds.size.width);
        assert_eq!(fade_frame.max_y(), bounds.max_y());
        assert!(
            scene.primitives().iter().any(|p| matches!(
                p,
                tekes_ui_scene::Primitive::Quad(q)
                    if q.fill.a == 0.0
                        && q.fill_bottom.is_some_and(|b| (b.a - 0.94).abs() < 0.001)
            )),
            "GradientFadeContent must emit a vertical gradient quad"
        );
    }

    #[test]
    fn focus_succeeds_for_text_field_inside_floating_overlay_and_gradient_fade() {
        use std::rc::Rc;
        use tekes_ui_text::{FontInfo, Line, Paragraph};

        struct TextDummy;
        impl crate::TextSurfaceTextRenderer for TextDummy {
            fn push_visible(
                &mut self,
                _: &mut Scene,
                _: &Paragraph,
                _: tekes_ui_scene::Point,
                _: tekes_ui_tokens::Rgba,
                _: Rect,
            ) {
            }
        }
        impl crate::TextSurfaceHost for TextDummy {
            fn shape_surface(
                &mut self,
                _: &str,
                role: tekes_ui_tokens::proposal::TextRole,
                _: Option<f32>,
            ) -> Rc<Paragraph> {
                let lh = f64::from(role.style().line_height.max(14.0));
                Rc::new(Paragraph {
                    lines: vec![Line {
                        index: 0,
                        utf16: 0..0,
                        bytes: 0..0,
                        ascent: lh * 0.8,
                        descent: lh * 0.2,
                        leading: 0.0,
                        height: lh,
                        top: 0.0,
                        baseline_y: lh * 0.8,
                        width: 0.0,
                        width_trimmed: 0.0,
                        runs: Vec::new(),
                        carets: vec![(0, 0.0)],
                        graphemes: Vec::new(),
                        has_newline: false,
                    }],
                    height: lh,
                    width: 0.0,
                    default_line_height: lh,
                    fonts: vec![FontInfo {
                        key: tekes_ui_scene::FontKey(1),
                        post_script_name: "Test".into(),
                        size: f64::from(role.style().size),
                        is_color: false,
                    }],
                    utf16_len: 0,
                })
            }
        }
        impl ButtonTextRenderer for TextDummy {
            fn measure(
                &mut self,
                text: &str,
                _role: tekes_ui_tokens::proposal::TextRole,
                _: f32,
            ) -> Size {
                Size::new((text.len() as f32 * 7.0).max(20.0), 20.0)
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                _: &str,
                _: tekes_ui_tokens::proposal::TextRole,
                _: Rect,
                _: crate::ButtonTextAlign,
                _: tekes_ui_tokens::Rgba,
            ) {
            }
            fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
                Some(self)
            }
        }

        const ROOT: ComponentId = ComponentId(1);
        const BASE: ComponentId = ComponentId(2);
        const FADE: ComponentId = ComponentId(3);
        const FIELD: ComponentId = ComponentId(4);

        let base = Content::new(BASE, TextContent::new("Base content"));
        let field = Content::new(FIELD, super::super::TextFieldContent::new("Prompt", ""));
        let overlay = Content::new(FADE, GradientFadeContent::new(field, 28.0, 0.0, 0.94));
        let root = Content::new(
            ROOT,
            FloatingOverlayContent::new(base, overlay, OverlayAnchor::BottomFill, Insets::ZERO),
        );
        let mut host = ContentHost::new(root).expect("host");
        host.set_window_active(true);
        let mut text = TextDummy;
        let bounds = Rect::new(0.0, 0.0, 320.0, 200.0);
        host.render(
            &mut Scene::new(),
            &mut text,
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(
            host.get(FADE)
                .unwrap()
                .component::<GradientFadeContent>()
                .unwrap()
                .host_reveal_passthrough(),
            "GradientFadeContent must expose host_reveal_passthrough once arranged"
        );
        assert!(
            host.focus(Some(FIELD), true),
            "TextField inside GradientFadeContent must accept focus"
        );
        assert_eq!(host.focused(), Some(FIELD));
    }
}
