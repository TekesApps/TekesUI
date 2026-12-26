//! Passive two-slot container that reveals its secondary accessory on hover
//! (or when a descendant inside the accessory holds keyboard focus) while
//! reserving exact layout height so hovering never shifts surrounding content.

use super::{
    ButtonTextRenderer, Component, Content, ContentTheme, CurveSubtreeCapability, Lifecycle,
    MeasuredChild, Rect, Size,
};

/// Two-slot vertical wrapper: `children[0]` is always painted, `children[1]`
/// (for example a turn footnote action bar) is painted only when the subtree
/// is hovered or a descendant inside `children[1]` is focused.
#[derive(Debug)]
pub struct HoverRevealContent {
    children: Vec<Content>,
    gap: f32,
    horizontal: bool,
    force_revealed: bool,
    hovered: bool,
    arranged: bool,
    content_height: f32,
}

impl HoverRevealContent {
    /// Construct a vertical hover-reveal pair with a fixed gap (in points).
    /// Non-finite or negative gaps are clamped to `0.0`.
    pub fn new(content: Content, accessory: Content, gap: f32) -> Self {
        let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
        Self {
            children: vec![content, accessory],
            gap,
            horizontal: false,
            force_revealed: false,
            hovered: false,
            arranged: false,
            content_height: 0.0,
        }
    }

    /// Construct a horizontal row where `primary` flexes, `reveal_accessory`
    /// reserves fixed space immediately left of `trailing` and is painted only
    /// on hover/focus (or when `set_force_revealed(true)`), and `trailing` is
    /// always visible flush right.
    pub fn horizontal_with_trailing(
        primary: Content,
        reveal_accessory: Content,
        trailing: Content,
    ) -> Self {
        Self {
            children: vec![primary, reveal_accessory, trailing],
            gap: 0.0,
            horizontal: true,
            force_revealed: false,
            hovered: false,
            arranged: false,
            content_height: 0.0,
        }
    }

    pub fn set_force_revealed(&mut self, revealed: bool) {
        self.force_revealed = revealed;
    }

    pub fn force_revealed(&self) -> bool {
        self.force_revealed
    }

    pub fn gap(&self) -> f32 {
        self.gap
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered
    }
}

impl Component for HoverRevealContent {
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

    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }

    fn observes_passive_hover(&self) -> bool {
        true
    }

    fn passive_hover_changed(&mut self, hovered: bool) -> bool {
        if self.hovered != hovered {
            self.hovered = hovered;
            true
        } else {
            false
        }
    }

    fn paints_child(&self, index: usize) -> bool {
        index != 1 || self.hovered || self.force_revealed
    }

    fn window_active_changed(&mut self, active: bool) {
        if !active {
            self.hovered = false;
        }
    }

    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.hovered = false;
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
        let w = available.width.max(0.0);
        let h_avail = available.height.max(0.0);
        if self.horizontal && self.children.len() == 3 {
            let m2 = self.children[2].measure(text, Size::new(w, h_avail));
            let w2 = m2.size.width.max(0.0).min(w);
            let m1 = self.children[1].measure(text, Size::new((w - w2).max(0.0), h_avail));
            let w1 = m1.size.width.max(0.0).min((w - w2).max(0.0));
            let m0 = self.children[0].measure(text, Size::new((w - w2 - w1).max(0.0), h_avail));
            let total_h = m0.size.height.max(m1.size.height).max(m2.size.height);
            self.content_height = total_h;
            let mut measured = MeasuredChild::new(Size::new(w, total_h));
            if let Some(baseline) = m0.first_baseline {
                measured = measured.with_first_baseline(baseline);
            }
            return measured;
        }
        let primary = self.children[0].measure(text, Size::new(w, h_avail));
        let h0 = primary.size.height.max(0.0);
        self.content_height = h0;
        let rem_h = (h_avail - h0 - self.gap).max(0.0);
        let accessory = self.children[1].measure(text, Size::new(w, rem_h));
        let h1 = accessory.size.height.max(0.0);
        let total_w = primary.size.width.max(accessory.size.width).min(w);
        let total_h = h0 + self.gap + h1;
        let mut measured = MeasuredChild::new(Size::new(total_w, total_h));
        if let Some(baseline) = primary.first_baseline {
            measured = measured.with_first_baseline(baseline);
        }
        measured
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.arranged = true;
        let w = frame.size.width.max(0.0);
        let h = frame.size.height.max(0.0);
        if self.horizontal && self.children.len() == 3 {
            let m2 = self.children[2].measure(text, Size::new(w, h));
            let w2 = m2.size.width.max(0.0).min(w);
            let m1 = self.children[1].measure(text, Size::new((w - w2).max(0.0), h));
            let w1 = m1.size.width.max(0.0).min((w - w2).max(0.0));
            let w0 = (w - w2 - w1).max(0.0);
            self.content_height = h;
            let r0 = Rect::new(frame.min_x(), frame.min_y(), w0, h);
            let r1 = Rect::new(frame.max_x() - w2 - w1, frame.min_y(), w1, h);
            let r2 = Rect::new(frame.max_x() - w2, frame.min_y(), w2, h);
            self.children[0].arrange(text, r0, clip);
            self.children[1].arrange(text, r1, clip);
            self.children[2].arrange(text, r2, clip);
            return;
        }
        let h0 = self.children[0]
            .measure(text, Size::new(w, h))
            .size
            .height
            .max(0.0)
            .min(h);
        self.content_height = h0;
        let primary_rect = Rect::new(frame.min_x(), frame.min_y(), w, h0);
        self.children[0].arrange(text, primary_rect, clip);

        let y1 = frame.min_y() + h0 + self.gap;
        let h1 = (frame.max_y() - y1).max(0.0);
        let accessory_rect = Rect::new(frame.min_x(), y1, w, h1);
        self.children[1].arrange(text, accessory_rect, clip);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composition::{Button, ComponentId, ContentEvent, ContentHost};
    use crate::layout::Insets;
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
    fn hover_reveal_wraps_interactive_children_without_layout_shift() {
        const ROOT: ComponentId = ComponentId(1);
        const PRIMARY: ComponentId = ComponentId(2);
        const BTN: ComponentId = ComponentId(3);
        const WRAP: ComponentId = ComponentId(4);

        let primary = Content::new(PRIMARY, Button::new("Primary"));
        let btn = Content::new(BTN, Button::new("Copy"));
        let root = crate::composition::StackContent::vertical(
            0.0,
            vec![Content::new(
                WRAP,
                HoverRevealContent::new(primary, btn, 2.0),
            )],
        )
        .into_content_with_padding(ROOT, Insets::new(0.0, 0.0, 0.0, 0.0));
        let mut host = ContentHost::new(root).expect("must not trip NestedInteractive");
        let mut text = DummyText;
        let bounds = Rect::new(0.0, 0.0, 300.0, 200.0);

        let mut rest_scene = Scene::new();
        host.render(
            &mut rest_scene,
            &mut text,
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();
        let wrap_frame_rest = host.get(WRAP).unwrap().frame();
        assert!(
            !host
                .get(WRAP)
                .unwrap()
                .component::<HoverRevealContent>()
                .unwrap()
                .is_hovered()
        );
        let rest_quads = rest_scene.primitives().len();

        // Hover over content reveals accessory without changing reserved height.
        let inside = host.get(PRIMARY).unwrap().frame().center();
        let resp = host.event(&ContentEvent::PointerMove(inside));
        assert!(resp.changed);
        assert!(
            host.get(WRAP)
                .unwrap()
                .component::<HoverRevealContent>()
                .unwrap()
                .is_hovered()
        );

        let mut hover_scene = Scene::new();
        host.render(
            &mut hover_scene,
            &mut text,
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(host.get(WRAP).unwrap().frame(), wrap_frame_rest);
        assert!(hover_scene.primitives().len() > rest_quads);

        // Moving outside hides accessory again.
        let exit = host.event(&ContentEvent::PointerMove(Point::new(290.0, 190.0)));
        assert!(exit.changed);
        assert!(
            !host
                .get(WRAP)
                .unwrap()
                .component::<HoverRevealContent>()
                .unwrap()
                .is_hovered()
        );

        // Keyboard focus inside accessory keeps it painted even when not hovered.
        assert!(
            host.focus(Some(BTN), true),
            "focus must pass through HoverRevealContent"
        );
        let mut focus_scene = Scene::new();
        host.render(
            &mut focus_scene,
            &mut text,
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(focus_scene.primitives().len() > rest_quads);

        // Window deactivation clears hover.
        let _ = host.focus(None, false);
        let _ = host.event(&ContentEvent::PointerMove(inside));
        assert!(
            host.get(WRAP)
                .unwrap()
                .component::<HoverRevealContent>()
                .unwrap()
                .is_hovered()
        );
        host.set_window_active(false);
        assert!(
            !host
                .get(WRAP)
                .unwrap()
                .component::<HoverRevealContent>()
                .unwrap()
                .is_hovered()
        );

        // Host cancellation clears passive hover so state cannot get stuck.
        host.set_window_active(true);
        let _ = host.event(&ContentEvent::PointerMove(inside));
        assert!(
            host.get(WRAP)
                .unwrap()
                .component::<HoverRevealContent>()
                .unwrap()
                .is_hovered()
        );
        host.cancel();
        assert!(
            !host
                .get(WRAP)
                .unwrap()
                .component::<HoverRevealContent>()
                .unwrap()
                .is_hovered()
        );
    }

    #[test]
    fn hover_reveal_accessory_button_activates_on_real_pointer_clicks_inside_scroll_with_focused_siblings()
     {
        use crate::composition::{
            ContentActionKind, PointerButton, PointerEvent, PointerPhase, RichContent,
            RichDocument, ScrollContent, StackContent, TextFieldContent,
        };
        use crate::{ScrollArea, TextSurfaceHost, TextSurfaceTextRenderer};
        use std::rc::Rc;
        use tekes_ui_scene::FontKey;
        use tekes_ui_text::{FontInfo, Line, Paragraph, ShapedGlyph, ShapedRun};

        #[derive(Default)]
        struct FullDummyText;
        impl TextSurfaceTextRenderer for FullDummyText {
            fn push_visible(
                &mut self,
                _: &mut Scene,
                _: &Paragraph,
                _: Point,
                _: tekes_ui_tokens::Rgba,
                _: Rect,
            ) {
            }
        }
        impl TextSurfaceHost for FullDummyText {
            fn shape_surface(
                &mut self,
                text: &str,
                role: tekes_ui_tokens::proposal::TextRole,
                _width: Option<f32>,
            ) -> Rc<Paragraph> {
                let lh = f64::from(role.style().line_height.max(14.0));
                let ascent = lh * 0.8;
                let descent = lh - ascent;
                let mut lines = Vec::new();
                let mut y = 0.0;
                let mut utf16 = 0usize;
                let mut byte = 0usize;
                let mut max_w = 0.0_f64;
                for seg in text.split_inclusive('\n') {
                    let has_nl = seg.ends_with('\n');
                    let len_u16 = seg.encode_utf16().count();
                    let end_u16 = utf16 + len_u16;
                    let end_byte = byte + seg.len();
                    let mut glyphs = Vec::new();
                    let mut carets = Vec::new();
                    let mut x = 0.0;
                    let mut cur = utf16;
                    for ch in seg.chars() {
                        carets.push((cur, x));
                        if ch != '\n' {
                            glyphs.push(ShapedGlyph {
                                id: ch as u16,
                                x,
                                y: 0.0,
                                utf16_index: cur,
                                cluster_utf16: cur..cur + ch.len_utf16(),
                            });
                            x += 7.0;
                        }
                        cur += ch.len_utf16();
                    }
                    carets.push((end_u16, x));
                    max_w = max_w.max(x);
                    lines.push(Line {
                        index: lines.len(),
                        utf16: utf16..end_u16,
                        bytes: byte..end_byte,
                        ascent,
                        descent,
                        leading: 0.0,
                        height: lh,
                        top: y,
                        baseline_y: y + ascent,
                        width: x,
                        width_trimmed: x,
                        runs: if glyphs.is_empty() {
                            Vec::new()
                        } else {
                            vec![ShapedRun {
                                font: FontKey(1),
                                utf16: utf16..end_u16,
                                glyphs,
                            }]
                        },
                        carets,
                        graphemes: Vec::new(),
                        has_newline: has_nl,
                    });
                    y += lh;
                    utf16 = end_u16;
                    byte = end_byte;
                }
                if lines.is_empty() || text.ends_with('\n') {
                    lines.push(Line {
                        index: lines.len(),
                        utf16: utf16..utf16,
                        bytes: byte..byte,
                        ascent,
                        descent,
                        leading: 0.0,
                        height: lh,
                        top: y,
                        baseline_y: y + ascent,
                        width: 0.0,
                        width_trimmed: 0.0,
                        runs: Vec::new(),
                        carets: vec![(utf16, 0.0)],
                        graphemes: Vec::new(),
                        has_newline: false,
                    });
                    y += lh;
                }
                Rc::new(Paragraph {
                    lines,
                    height: y.max(lh),
                    width: max_w,
                    default_line_height: lh,
                    fonts: vec![FontInfo {
                        key: FontKey(1),
                        post_script_name: "Test".into(),
                        size: f64::from(role.style().size),
                        is_color: false,
                    }],
                    utf16_len: text.encode_utf16().count(),
                })
            }
        }
        impl ButtonTextRenderer for FullDummyText {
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
            fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
                Some(self)
            }
        }

        const ROOT: ComponentId = ComponentId(1);
        const SCROLL: ComponentId = ComponentId(2);
        const INNER: ComponentId = ComponentId(3);
        const WRAP: ComponentId = ComponentId(4);
        const RICH: ComponentId = ComponentId(5);
        const FOOTNOTE_ROW: ComponentId = ComponentId(6);
        const COPY_BTN: ComponentId = ComponentId(7);
        const PRESERVE_BTN: ComponentId = ComponentId(8);
        const EDITOR: ComponentId = ComponentId(9);

        let rich = Content::new(
            RICH,
            RichContent::new(
                "doc",
                1,
                RichDocument::from_markdown("Assistant answer text"),
            )
            .expect("rich content"),
        );
        let mut copy_btn = Button::new("Copy").with_help("Copy");
        copy_btn.set_toolbar_icon_slot(true);
        let mut preserve_btn = Button::new("Fork").with_help("Fork");
        preserve_btn.set_toolbar_icon_slot(true);
        let footnote = Content::new(
            FOOTNOTE_ROW,
            StackContent::horizontal(
                4.0,
                vec![
                    Content::new(COPY_BTN, copy_btn),
                    Content::new(PRESERVE_BTN, preserve_btn).preserving_focus(),
                ],
            ),
        );
        let mut items = vec![Content::new(
            WRAP,
            HoverRevealContent::new(rich, footnote, 2.0),
        )];
        for i in 0..30 {
            items.push(Content::new(
                ComponentId(100 + i),
                crate::composition::TextContent::new(format!("Filler line {i}")),
            ));
        }
        let scroll = Content::new(
            SCROLL,
            ScrollContent::new(
                ScrollArea::default(),
                Content::new(INNER, StackContent::vertical(6.0, items)),
            )
            .scrollbar(true),
        );
        let editor = Content::new(EDITOR, TextFieldContent::multiline("Composer", "draft"));
        let root = Content::new(
            ROOT,
            StackContent::vertical(8.0, vec![scroll, editor]).with_flexible_child(SCROLL),
        );

        let mut host = ContentHost::with_actions(root).expect("host");
        let mut text = FullDummyText;
        let bounds = Rect::new(0.0, 0.0, 500.0, 300.0);
        let render = |h: &mut ContentHost, t: &mut FullDummyText| {
            let mut scene = Scene::new();
            h.render(&mut scene, t, bounds, bounds, Theme::LIGHT.into())
                .expect("render");
        };
        let click = |h: &mut ContentHost, target: ComponentId| {
            let pt = h.get(target).unwrap().frame().center();
            let _ = h.event(&ContentEvent::Pointer(PointerEvent {
                position: pt,
                phase: PointerPhase::Move,
                button: None,
                click_count: 0,
                modifiers: Default::default(),
            }));
            assert!(
                h.get(WRAP)
                    .unwrap()
                    .component::<HoverRevealContent>()
                    .unwrap()
                    .is_hovered(),
                "HoverRevealContent must be hovered before clicking {target:?}"
            );
            let down = h.event(&ContentEvent::Pointer(PointerEvent {
                position: pt,
                phase: PointerPhase::Down,
                button: Some(PointerButton::Primary),
                click_count: 1,
                modifiers: Default::default(),
            }));
            assert!(down.consumed, "PointerDown must be consumed by {target:?}");
            let up = h.event(&ContentEvent::Pointer(PointerEvent {
                position: pt,
                phase: PointerPhase::Up,
                button: Some(PointerButton::Primary),
                click_count: 1,
                modifiers: Default::default(),
            }));
            assert!(up.activated, "PointerUp must activate {target:?}");
            assert!(
                h.get(WRAP)
                    .unwrap()
                    .component::<HoverRevealContent>()
                    .unwrap()
                    .is_hovered(),
                "HoverRevealContent must stay hovered after click on {target:?}"
            );
            h.drain_actions()
        };

        render(&mut host, &mut text);
        // Ensure scrollbar is visible.
        assert!(
            host.get(SCROLL)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .scroll
                .scrollbar_visible(true)
        );

        // Case 1: focused == None
        for btn in [COPY_BTN, PRESERVE_BTN] {
            let actions = click(&mut host, btn);
            assert_eq!(actions.len(), 1, "focused=None {btn:?}");
            assert_eq!(actions[0].target, btn);
            assert_eq!(actions[0].kind, ContentActionKind::Activate);
            render(&mut host, &mut text);
        }

        // Case 2: focused == Some(EDITOR)
        assert!(host.focus(Some(EDITOR), true));
        render(&mut host, &mut text);
        let actions = click(&mut host, PRESERVE_BTN);
        assert_eq!(actions.len(), 1, "focused=EDITOR preserve button");
        assert_eq!(actions[0].target, PRESERVE_BTN);
        assert_eq!(
            host.focused(),
            Some(EDITOR),
            "preserving_focus keeps editor focus"
        );

        let actions = click(&mut host, COPY_BTN);
        assert_eq!(actions.len(), 1, "focused=EDITOR ordinary button");
        assert_eq!(actions[0].target, COPY_BTN);

        // Case 3: focused == Some(RICH)
        assert!(host.focus(Some(RICH), true));
        render(&mut host, &mut text);
        for btn in [COPY_BTN, PRESERVE_BTN] {
            let actions = click(&mut host, btn);
            assert_eq!(actions.len(), 1, "focused=RICH {btn:?}");
            assert_eq!(actions[0].target, btn);
            render(&mut host, &mut text);
        }
    }
}
