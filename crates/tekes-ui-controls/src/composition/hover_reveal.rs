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
            hovered: false,
            arranged: false,
            content_height: 0.0,
        }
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
        index == 0 || self.hovered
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
        let h0 = self.children[0]
            .measure(text, Size::new(w, frame.size.height.max(0.0)))
            .size
            .height
            .max(0.0)
            .min(frame.size.height.max(0.0));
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
}
