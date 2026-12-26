use super::super::*;
use super::*;
use crate::TextSurfacePresentation;

#[cfg(test)]
mod prepared_field_tests {
    use super::*;
    fn pointer(point: Point) -> action_preparation::OwnedActionRequest {
        action_preparation::OwnedActionRequest::Pointer(ContentEvent::PointerDown(point))
    }
    #[test]
    fn content_focus_source_changes_decoration_without_blurring_selection() {
        struct Text;
        impl crate::TextSurfaceTextRenderer for Text {
            fn push_visible(
                &mut self,
                _: &mut Scene,
                _: &tekes_ui_text::Paragraph,
                _: Point,
                _: tekes_ui_tokens::Rgba,
                _: Rect,
            ) {
            }
        }
        let mut field = TextFieldContent::read_only_content(
            "Document",
            "selectable text",
            proposal::TextRole::UiBody,
        );
        field.surface.outer = Rect::new(0., 0., 200., 100.);
        field.surface.input.select(5, false);
        field.surface.input.select(10, true);
        let before = field.surface.input.action_snapshot();
        for theme in tekes_ui_tokens::Theme::ALL {
            // Host can update the same owner's focus source without a blur.
            for (focused, visible) in [(true, false), (true, true), (true, false), (false, false)] {
                field.set_focus(focused, visible);
                let mut scene = Scene::new();
                field
                    .surface
                    .draw(&mut Text, &mut scene, theme, field.focused, false);
                let palette = tekes_ui_tokens::Palette::from(theme);
                let expected_ink = crate::paint::focus_ring_ink(palette);
                let expected_width = if theme.contrast == tekes_ui_tokens::Contrast::Increased {
                    proposal::metric("stroke", "c-focus-width").unwrap()
                } else {
                    crate::paint::FOCUS_STROKE_WIDTH
                };
                let outlines = scene
                    .primitives()
                    .iter()
                    .filter(|p| {
                        matches!(p,
                            tekes_ui_scene::Primitive::Quad(q)
                                if q.border_color == expected_ink
                                    && q.border_width == expected_width
                        )
                    })
                    .count();
                assert_eq!(outlines, usize::from(focused && visible));
                assert_eq!(field.focused, focused);
                assert_eq!(field.surface.input.action_snapshot(), before);
            }
        }
    }

    #[test]
    fn prepared_field_selection_is_pure_rejects_changed_state_and_keeps_readonly_selection() {
        let mut field = TextFieldContent::new("Draft", "A😀B");
        field.surface.input.read_only = true;
        let request = action_preparation::OwnedActionRequest::Accessibility(
            None,
            AccessibilityAction::SetSelection(1..2),
        );
        let before = field.surface.input.action_snapshot();
        let decision = field.decide_action(&request).unwrap();
        assert!(decision.response.consumed && decision.response.changed);
        assert_eq!(field.surface.input.action_snapshot(), before);
        field.surface.input.select(4, false);
        assert_ne!(Some(&decision), field.decide_action(&request).as_ref());
        let decision = field.decide_action(&request).unwrap();
        field.apply_action(decision);
        assert_eq!(field.surface.input.selection(), 1..3);
        assert_eq!(field.surface.input.text, "A😀B");
        assert!(field.surface.input.read_only);
    }
    #[test]
    fn prepared_field_pointer_refusal_preserves_reader_focus_and_composition() {
        let mut field = TextFieldContent::new("Reader", "draft");
        field.surface.outer = Rect::new(0., 0., 100., 40.);
        field.surface.inner = field.surface.outer;
        let mut reading = ReadingController::default();
        reading.follow_latest(&mut field.surface);
        field.reading = Some(reading);
        let outside = field
            .decide_action(&pointer(Point::new(200., 200.)))
            .unwrap();
        assert!(!outside.response.consumed);
        field.apply_action(outside);
        assert!(field.reading.as_ref().unwrap().is_following_latest());
        assert!(!field.has_focus());
        field.surface.input.preedit("中", 1..1, None);
        let before = field.surface.input.action_snapshot();
        let response = field.accessibility_action(None, &AccessibilityAction::SetSelection(0..0));
        assert_eq!(response, ContentResponse::default());
        assert_eq!(field.surface.input.action_snapshot(), before);
        let decision = field.decide_action(&pointer(Point::new(10., 10.))).unwrap();
        assert_eq!(field.surface.input.action_snapshot(), before);
        assert!(field.reading.as_ref().unwrap().is_following_latest());
        field.apply_action(decision);
        assert!(!field.reading.as_ref().unwrap().is_following_latest());
        assert_eq!(field.surface.input.text, "中draft");
        assert!(field.surface.input.marked.is_none());
    }
    #[test]
    fn prepared_field_selection_focus_rect_matches_actual_scrollbar_reveal_gates() {
        for gate in [0, 1, 2] {
            let mut field = TextFieldContent::new("Content", "ab").scrollbar(true);
            field.surface.presentation = TextSurfacePresentation::Content;
            field
                .surface
                .layout_with(Rect::new(0., 0., 100., 40.), None, 1., 1., |_, _| {
                    std::rc::Rc::new(tekes_ui_text::Paragraph {
                        lines: vec![tekes_ui_text::Line {
                            index: 0,
                            utf16: 0..2,
                            bytes: 0..2,
                            ascent: 15.,
                            descent: 5.,
                            leading: 0.,
                            height: 20.,
                            top: 0.,
                            baseline_y: 15.,
                            width: 600.,
                            width_trimmed: 600.,
                            runs: vec![],
                            carets: vec![(0, 0.), (1, 300.), (2, 600.)],
                            graphemes: vec![],
                            has_newline: false,
                        }],
                        width: 600.,
                        height: 20.,
                        default_line_height: 20.,
                        fonts: vec![],
                        utf16_len: 2,
                    })
                });
            field.surface.scroll.scroll_by(120., 0.);
            if gate != 0 {
                let track = field
                    .surface
                    .track(false)
                    .inset(-tekes_ui_tokens::Spacing::Micro.value());
                let thumb = field.surface.scroll.thumb(false, track, 24.);
                assert!(
                    field
                        .surface
                        .pointer_down(thumb.center(), false, 1, 24.)
                        .is_some()
                );
                if gate == 2 {
                    field.surface.pointer_up();
                }
            }
            let before = field.surface.scroll.offset;
            let request = action_preparation::OwnedActionRequest::Accessibility(
                None,
                AccessibilityAction::SetSelection(2..2),
            );
            let decision = field.decide_action(&request).unwrap();
            let predicted = decision.focus_rect.unwrap();
            field.apply_action(decision);
            assert_eq!(predicted, field.surface.caret(), "gate={gate}");
            if gate == 0 {
                assert_ne!(field.surface.scroll.offset, before);
            } else {
                assert_eq!(field.surface.scroll.offset, before);
            }
        }
    }

    #[test]
    fn single_line_horizontal_scrollbar_defaults_hidden_and_can_be_enabled_without_disabling_reveal()
     {
        let mut hidden = TextFieldContent::new("Draft", "a long single-line value");
        assert_eq!(
            hidden.surface.scroll.scroll_policy(),
            (crate::ScrollPolicy::Auto, crate::ScrollPolicy::Disabled)
        );
        hidden
            .surface
            .scroll
            .layout(Size::new(48., 24.), Size::new(240., 24.));
        assert!(!hidden.surface.scroll.scrollbar_visible(false));
        assert!(hidden.surface.scroll.axis_enabled(false));
        assert!(hidden.surface.scroll.reveal(Rect::new(230., 0., 2., 18.)));
        assert!(
            hidden.surface.scroll.offset.x > 0.,
            "hidden indicators must not prevent revealing the far insertion point"
        );

        let mut visible =
            TextFieldContent::new("Draft", "a long single-line value").scrollbar(true);
        visible
            .surface
            .scroll
            .layout(Size::new(48., 24.), Size::new(240., 24.));
        assert!(visible.surface.scroll.scrollbar_visible(false));
        assert_eq!(
            visible.surface.scroll.scroll_policy(),
            (crate::ScrollPolicy::Auto, crate::ScrollPolicy::Disabled)
        );

        let multiline =
            TextFieldContent::read_only_content("Document", "content", proposal::TextRole::UiBody);
        assert!(multiline.surface.scroll.scrollbar_requested(false));
        assert!(multiline.surface.scroll.scrollbar_requested(true));
    }

    #[test]
    fn prepared_field_host_focus_refusal_does_not_run_target_effects() {
        struct Text;
        impl crate::TextSurfaceTextRenderer for Text {
            fn push_visible(
                &mut self,
                _: &mut Scene,
                _: &tekes_ui_text::Paragraph,
                _: Point,
                _: tekes_ui_tokens::Rgba,
                _: Rect,
            ) {
            }
        }
        impl crate::TextSurfaceHost for Text {
            fn shape_surface(
                &mut self,
                text: &str,
                _: proposal::TextRole,
                _: Option<f32>,
            ) -> std::rc::Rc<tekes_ui_text::Paragraph> {
                let len = text.encode_utf16().count();
                let width = len as f64 * 7.;
                std::rc::Rc::new(tekes_ui_text::Paragraph {
                    lines: vec![tekes_ui_text::Line {
                        index: 0,
                        utf16: 0..len,
                        bytes: 0..text.len(),
                        ascent: 15.,
                        descent: 5.,
                        leading: 0.,
                        height: 20.,
                        top: 0.,
                        baseline_y: 15.,
                        width,
                        width_trimmed: width,
                        runs: vec![],
                        carets: (0..=len).map(|i| (i, i as f64 * 7.)).collect(),
                        graphemes: vec![],
                        has_newline: false,
                    }],
                    width,
                    height: 20.,
                    default_line_height: 20.,
                    fonts: vec![],
                    utf16_len: len,
                })
            }
        }
        impl ButtonTextRenderer for Text {
            fn measure(&mut self, text: &str, _: proposal::TextRole, width: f32) -> Size {
                Size::new((text.len() as f32 * 7.).min(width), 20.)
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
            fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
                Some(self)
            }
        }
        let id = ComponentId(81940);
        for exhausted in [false, true] {
            let mut field = TextFieldContent::new("Draft", "draft");
            field.show_metadata = false;
            field.surface.presentation = TextSurfacePresentation::Content;
            field.viewport = TextViewport::Fixed(40.);
            field.surface.input.preedit("中", 1..1, None);
            let mut host = ContentHost::new(Content::new(id, field)).unwrap();
            let frame = Rect::new(0., 0., 100., 40.);
            host.render(
                &mut Scene::new(),
                &mut Text,
                frame,
                frame,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
            if exhausted {
                host.focus_epoch = u64::MAX;
            }
            let field = host
                .get(id)
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap();
            let before = field.surface.input.action_snapshot();
            let scroll = format!("{:?}", field.surface.scroll);
            let point = field.surface.outer.center();
            let response = host.event(&ContentEvent::PointerDown(point));
            let field = host
                .get(id)
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap();
            if exhausted {
                assert_eq!(response, ContentResponse::default());
                assert_eq!(host.focused(), None);
                assert!(!host.pointer_focus_requested());
                assert_eq!(host.pointer_capture(), None);
                assert_eq!(field.surface.input.action_snapshot(), before);
                assert_eq!(format!("{:?}", field.surface.scroll), scroll);
                assert!(!field.has_focus());
            } else {
                assert!(response.consumed);
                assert_eq!(host.focused(), Some(id));
                assert!(host.pointer_focus_requested());
                assert!(field.has_focus());
                assert!(field.surface.input.marked.is_none());
            }
        }
    }

    #[test]
    fn prepared_field_capacity_refusal_precedes_selection_and_reader_effects() {
        let mut field = TextFieldContent::new("Draft", "value");
        field.surface.outer = Rect::new(0., 0., 100., 40.);
        field.surface.inner = field.surface.outer;
        field.surface.input.preedit("中", 1..1, None);
        field.surface.input.test_edit_epoch(u64::MAX);
        let before = field.surface.input.action_snapshot();
        assert!(
            field
                .decide_action(&pointer(Point::new(10., 10.)))
                .is_none()
        );
        assert_eq!(
            field.event(&ContentEvent::PointerDown(Point::new(10., 10.))),
            ContentResponse::default()
        );
        assert_eq!(field.surface.input.action_snapshot(), before);
        field.surface.input.test_edit_epoch(0);
    }
}

#[cfg(test)]
mod placeholder_tests {
    use super::*;
    use crate::{TextSurfaceHost, TextSurfaceTextRenderer};
    use std::cell::Cell;
    use std::rc::Rc;
    use tekes_ui_scene::FontKey;
    use tekes_ui_text::{FontInfo, Line, Paragraph, ShapedGlyph, ShapedRun};

    #[derive(Default)]
    struct PlaceholderTestRenderer {
        inks: Vec<(tekes_ui_tokens::Rgba, Vec<usize>)>,
        shapes: Rc<Cell<usize>>,
        pushes: Vec<(Point, Rect)>,
    }

    impl ButtonTextRenderer for PlaceholderTestRenderer {
        fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
            Some(self)
        }
        fn measure(&mut self, s: &str, r: proposal::TextRole, w: f32) -> Size {
            Size::new(
                (s.chars().count() as f32 * 8.).min(w),
                r.style().line_height,
            )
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

    impl TextSurfaceHost for PlaceholderTestRenderer {
        fn shape_surface(
            &mut self,
            text: &str,
            role: proposal::TextRole,
            width: Option<f32>,
        ) -> Rc<Paragraph> {
            self.shapes.set(self.shapes.get() + 1);
            let h = f64::from(role.style().line_height);
            let w = (text.chars().count() as f64 * 8.).min(width.map_or(f64::MAX, f64::from));
            let u16 = text.encode_utf16().count();
            let mut glyphs = Vec::new();
            let mut carets = vec![(0, 0.)];
            let mut start = 0;
            for (index, ch) in text.chars().enumerate() {
                let end = start + ch.len_utf16();
                glyphs.push(ShapedGlyph {
                    id: ch as u16,
                    x: index as f64 * 8.,
                    y: 0.,
                    utf16_index: start,
                    cluster_utf16: start..end,
                });
                carets.push((end, ((index + 1) as f64 * 8.).min(w)));
                start = end;
            }
            Rc::new(Paragraph {
                lines: vec![Line {
                    index: 0,
                    utf16: 0..u16,
                    bytes: 0..text.len(),
                    ascent: h * 0.8,
                    descent: h * 0.2,
                    leading: 0.,
                    height: h,
                    top: 0.,
                    baseline_y: h * 0.8,
                    width: w,
                    width_trimmed: w,
                    runs: if text.is_empty() {
                        vec![]
                    } else {
                        vec![ShapedRun {
                            font: FontKey(1),
                            utf16: 0..u16,
                            glyphs,
                        }]
                    },
                    carets,
                    graphemes: vec![],
                    has_newline: false,
                }],
                height: h,
                width: w,
                default_line_height: h,
                fonts: vec![FontInfo {
                    key: FontKey(1),
                    post_script_name: "Test".into(),
                    size: f64::from(role.style().size),
                    is_color: false,
                }],
                utf16_len: u16,
            })
        }
    }

    impl TextSurfaceTextRenderer for PlaceholderTestRenderer {
        fn push_visible(
            &mut self,
            _: &mut Scene,
            paragraph: &Paragraph,
            origin: Point,
            ink: tekes_ui_tokens::Rgba,
            clip: Rect,
        ) {
            self.pushes.push((origin, clip));
            let offsets = paragraph
                .lines
                .iter()
                .flat_map(|line| &line.runs)
                .flat_map(|run| &run.glyphs)
                .map(|glyph| glyph.utf16_index)
                .collect();
            self.inks.push((ink, offsets));
        }
    }

    fn paint_code_field(
        field: &mut TextFieldContent,
        text: &mut PlaceholderTestRenderer,
        width: f32,
        palette: Palette,
    ) {
        let frame = Rect::new(0., 0., width, 120.);
        text.inks.clear();
        text.pushes.clear();
        field.arrange(text, frame, frame);
        field.prepare_text_input(text, frame, frame);
        field.paint(&mut Scene::new(), text, frame, frame, palette.into());
    }

    #[test]
    fn code_language_plain_fallback_preserves_editable_text() {
        let palette = Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let mut text = PlaceholderTestRenderer::default();
        for language in ["", "unknown-test-language", "rust"] {
            let mut field =
                TextFieldContent::multiline("Source", "let n = 1;").with_code_language(language);
            assert!(field.insert_text("2", Some(8..9)));
            assert_eq!(field.text(), "let n = 2;");
            paint_code_field(&mut field, &mut text, 320., palette);
            if !cfg!(feature = "syntax-highlighting") || language != "rust" {
                assert_eq!(text.inks.len(), 1);
                assert_eq!(text.inks[0].0, palette.color("primary-text").unwrap());
            }
            field.set_disabled(true);
            paint_code_field(&mut field, &mut text, 320., palette);
            assert_eq!(text.inks.len(), 1);
            assert_eq!(text.inks[0].0, palette.color("disabled-text").unwrap());
        }
    }

    #[cfg(feature = "syntax-highlighting")]
    #[test]
    fn code_language_recolors_retained_utf16_glyphs_on_edit_and_keeps_selection_and_ime() {
        let mut text = PlaceholderTestRenderer::default();
        let source = r#"let x = "🦀"; let y = 42;"#;
        let number = source.split_once("42").unwrap().0.encode_utf16().count();
        let mut field = TextFieldContent::multiline("Source", source).with_code_language("rust");
        field.set_focus(true, true);
        field.set_selection(0, 3);
        for theme in tekes_ui_tokens::Theme::ALL {
            let palette = Palette::from(theme);
            paint_code_field(&mut field, &mut text, 320., palette);
            for (token, start) in [
                ("c-code-keyword", 0),
                ("c-code-string", 9),
                ("c-code-number", number),
            ] {
                assert!(
                    text.inks
                        .iter()
                        .any(|(ink, offsets)| *ink == palette.color(token).unwrap()
                            && offsets.contains(&start)),
                    "{token} {:?}",
                    text.inks
                );
            }
            assert_eq!(
                text.inks.last().unwrap().0,
                palette.color("selected-text").unwrap()
            );
            assert_eq!(
                text.pushes.last().unwrap().1,
                field.surface.selection_rects(0..3)[0]
            );
            assert_eq!(field.input().selection(), 0..3);
            assert_eq!(field.code.as_ref().unwrap().parses, 1);
        }
        let palette = Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let original = field.surface.paragraph().unwrap().clone();
        field.set_selection(0, 0);
        field.invalidate_text_layout();
        paint_code_field(&mut field, &mut text, 360., palette);
        assert!(!Rc::ptr_eq(&original, field.surface.paragraph().unwrap()));
        assert_eq!(field.code.as_ref().unwrap().parses, 1);
        assert!(
            text.inks
                .iter()
                .any(|(ink, _)| *ink == palette.color("c-code-number").unwrap())
        );
        assert!(field.insert_text("// ", Some(0..0)));
        paint_code_field(&mut field, &mut text, 360., palette);
        assert_eq!(field.text(), format!("// {source}"));
        assert_eq!(field.code.as_ref().unwrap().parses, 2);
        assert!(text.inks.iter().any(|(ink, offsets)| *ink
            == palette.color("c-code-comment").unwrap()
            && offsets.contains(&(number + 3))));
        assert!(field.set_composition_preview(
            "中",
            1..1,
            Some(3..3),
            std::iter::once(0..1).collect()
        ));
        let before = field.input().action_snapshot();
        paint_code_field(&mut field, &mut text, 360., palette);
        assert_eq!(field.input().action_snapshot(), before);
        assert_eq!(field.input().marked(), Some(3..4));
        assert_eq!(field.code.as_ref().unwrap().parses, 3);
        field.unmark();
        paint_code_field(&mut field, &mut text, 360., palette);
        assert_eq!(field.code.as_ref().unwrap().parses, 3);
        assert_eq!(field.text(), format!("// 中{source}"));
    }

    #[test]
    fn inline_clamps_arrange_width_and_placeholder_caches_aligned_multiline_layout() {
        let shapes = Rc::new(Cell::new(0));
        let mut renderer = PlaceholderTestRenderer {
            shapes: shapes.clone(),
            ..Default::default()
        };
        let mut inline = TextFieldContent::inline("Inline", "hi", 4.0);
        let wide = Rect::new(10., 20., 300., 40.);
        inline.arrange(&mut renderer, wide, wide);
        let expected_w = proposal::TextRole::UiBody.style().size * 4.0;
        assert!((inline.surface.outer.size.width - expected_w).abs() < 0.01);

        let mut field = TextFieldContent::new("Search", "");
        field.surface.input.multiline = true;
        field.surface.wrap = true;
        field.set_placeholder(Some("Hint".into()));
        let frame = Rect::new(0., 0., 200., 120.);
        field.viewport = TextViewport::Fixed(120.);
        field.arrange(&mut renderer, frame, frame);
        shapes.set(0);
        field.paint(
            &mut Scene::new(),
            &mut renderer,
            frame,
            frame,
            Palette::from(tekes_ui_tokens::Theme::LIGHT).into(),
        );
        assert_eq!(shapes.get(), 1);
        let first_origin = renderer.pushes.last().unwrap().0;
        // Multiline placeholder stays top-aligned inside `inner`.
        assert!((first_origin.y - field.surface.inner.min_y().round()).abs() <= 1.0);

        // Repaint without placeholder/role/scale change reuses cached paragraph.
        field.paint(
            &mut Scene::new(),
            &mut renderer,
            frame,
            frame,
            Palette::from(tekes_ui_tokens::Theme::LIGHT).into(),
        );
        assert_eq!(shapes.get(), 1);

        // Single-line trailing alignment honors surface alignment.
        let mut trailing = TextFieldContent::new("Align", "");
        trailing.surface.alignment = crate::TextSurfaceAlignment::Trailing;
        trailing.set_placeholder(Some("Hint".into()));
        trailing.arrange(&mut renderer, Rect::new(0., 0., 200., 40.), frame);
        renderer.pushes.clear();
        trailing.paint(
            &mut Scene::new(),
            &mut renderer,
            Rect::new(0., 0., 200., 40.),
            frame,
            Palette::from(tekes_ui_tokens::Theme::LIGHT).into(),
        );
        let origin = renderer.pushes.last().unwrap().0;
        assert!(origin.x > trailing.surface.inner.min_x() + 100.);
    }

    #[test]
    fn measure_and_arrange_use_pure_field_geometry_with_zero_draw_calls() {
        struct CountingText {
            measures: usize,
            draws: usize,
        }
        impl ButtonTextRenderer for CountingText {
            fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
                self.measures += 1;
                Size::new(
                    (text.chars().count() as f32 * 8.).min(max_width.max(0.)),
                    role.style().line_height,
                )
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
                self.draws += 1;
            }
        }

        for viewport in [TextViewport::Form, TextViewport::Fixed(88.)] {
            let mut field = TextFieldContent::new("Workspace", "Tekes");
            field.field.required = true;
            field.field.error = Some("Required".into());
            field.viewport = viewport;
            let mut text = CountingText {
                measures: 0,
                draws: 0,
            };
            let measured = field.measure(&mut text, Size::new(280., 200.));
            assert!(measured.size.width > 0. && measured.size.height > 0.);
            let frame = Rect::new(12., 16., 280., measured.size.height);
            field.arrange(&mut text, frame, frame);
            assert!(text.measures > 0);
            assert_eq!(
                text.draws, 0,
                "field_layout during measure/arrange must not paint into any Scene"
            );
            assert!(field.view.layout().slot.size.height > 0.);
        }
    }

    #[test]
    fn emphasized_presentation_and_max_width_stay_within_single_textfield_owner() {
        struct RecordingScaleText {
            scale: f32,
            draws: Vec<(String, proposal::TextRole, tekes_ui_tokens::Rgba)>,
        }
        impl ButtonTextRenderer for RecordingScaleText {
            fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
                Some(self)
            }
            fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
                role.style().size * self.scale
            }
            fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
                let char_w = 8. * self.scale;
                let natural = text.chars().count() as f32 * char_w;
                let width = max_width.max(char_w);
                let lines = (natural / width).ceil().max(1.);
                Size::new(
                    natural.min(max_width.max(0.)),
                    lines * role.style().line_height * self.scale,
                )
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                text: &str,
                role: proposal::TextRole,
                _: Rect,
                _: ButtonTextAlign,
                ink: tekes_ui_tokens::Rgba,
            ) {
                self.draws.push((text.to_owned(), role, ink));
            }
        }
        impl TextSurfaceTextRenderer for RecordingScaleText {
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
        impl TextSurfaceHost for RecordingScaleText {
            fn type_scale(&self) -> f32 {
                self.scale
            }
            fn shape_surface(
                &mut self,
                text: &str,
                role: proposal::TextRole,
                _: Option<f32>,
            ) -> Rc<Paragraph> {
                let len = text.encode_utf16().count();
                let h = f64::from(role.style().line_height * self.scale);
                Rc::new(Paragraph {
                    lines: vec![Line {
                        index: 0,
                        utf16: 0..len,
                        bytes: 0..text.len(),
                        ascent: h * 0.8,
                        descent: h * 0.2,
                        leading: 0.,
                        height: h,
                        top: 0.,
                        baseline_y: h * 0.8,
                        width: len as f64 * 8. * f64::from(self.scale),
                        width_trimmed: len as f64 * 8. * f64::from(self.scale),
                        runs: vec![],
                        carets: (0..=len).map(|i| (i, i as f64 * 8.)).collect(),
                        graphemes: vec![],
                        has_newline: false,
                    }],
                    height: h,
                    width: len as f64 * 8. * f64::from(self.scale),
                    default_line_height: h,
                    fonts: vec![],
                    utf16_len: len,
                })
            }
        }

        let mut default_field = TextFieldContent::new("Workspace name", "Studio")
            .with_help("Use a clear name for your workspace.");
        let mut emphasized = TextFieldContent::new("Workspace name", "Studio")
            .with_presentation(crate::feedback_view::FieldPresentation::emphasized_form())
            .with_max_width(600.)
            .with_help("Use a clear name for your workspace.");

        let mut text = RecordingScaleText {
            scale: 1.0,
            draws: Vec::new(),
        };
        let def_size = default_field.measure(&mut text, Size::new(820., 400.)).size;
        let emp_size = emphasized.measure(&mut text, Size::new(820., 400.)).size;
        assert_eq!(def_size.width, 820.);
        assert_eq!(emp_size.width, 600.);
        assert!(emp_size.height > def_size.height);
        assert_eq!(
            text.draws.len(),
            0,
            "measure must not allocate throwaway paint"
        );

        let frame = Rect::new(16., 24., 820., emp_size.height);
        emphasized.arrange(&mut text, frame, frame);
        let layout = emphasized.view().layout();
        assert_eq!(layout.slot.min_y(), layout.label.max_y() + 4.);
        assert_eq!(layout.message.min_y(), layout.slot.max_y() + 6.);
        assert!(layout.slot.size.height >= 32.);
        assert_eq!(emphasized.surface().outer(), layout.slot);

        // Message-free TextField omits slot-to-message phantom gap.
        let mut no_help = TextFieldContent::new("Workspace name", "Studio");
        let no_help_size = no_help.measure(&mut text, Size::new(820., 400.)).size;
        let no_help_frame = Rect::new(0., 0., 820., no_help_size.height);
        no_help.arrange(&mut text, no_help_frame, no_help_frame);
        assert_eq!(no_help_size.height, no_help.view().layout().slot.max_y());
        let mut scene = Scene::new();
        emphasized.paint(
            &mut scene,
            &mut text,
            frame,
            frame,
            Palette::from(tekes_ui_tokens::Theme::LIGHT).into(),
        );
        let target = emphasized.clear_frame;
        assert!(target.size.width > 16.);
        assert!(scene.primitives().iter().any(|p| matches!(
            p, tekes_ui_scene::Primitive::Quad(q) if q.rect.center() == target.center()
                && q.rect.size == Size::new(16., 16.)
                && q.corner_radii == tekes_ui_scene::CornerRadii::uniform(8.)
        )));

        let panel_theme = ContentTheme {
            surface: "panel",
            surface_declared: true,
            ..ContentTheme::from(Palette::from(tekes_ui_tokens::Theme::LIGHT))
        };
        emphasized.paint(&mut Scene::new(), &mut text, frame, frame, panel_theme);
        assert!(
            text.draws
                .iter()
                .any(|(s, r, _)| s == "Workspace name" && *r == proposal::TextRole::UiHeading)
        );
        assert!(text.draws.iter().any(|(s, r, ink)| {
            s == "Use a clear name for your workspace."
                && *r == proposal::TextRole::UiCaption
                && *ink
                    == tekes_ui_tokens::surface_palette::resolve_surface_with_options(
                        panel_theme.palette,
                        "panel",
                        "input",
                        "rest",
                        Default::default(),
                    )
                    .unwrap()
                    .helper
                    .unwrap()
        }));

        // Narrow width & 1.5x scale grow wrapped label/message slots cleanly.
        emphasized.set_label("Very long emphasized workspace title that must wrap in narrow hosts");
        emphasized.set_error(Some(
            "Validation error: workspace identifier cannot exceed 64 visible characters.".into(),
        ));
        let narrow_1x = emphasized
            .measure(
                &mut RecordingScaleText {
                    scale: 1.0,
                    draws: Vec::new(),
                },
                Size::new(200., 600.),
            )
            .size;
        let narrow_scaled = emphasized
            .measure(
                &mut RecordingScaleText {
                    scale: 1.5,
                    draws: Vec::new(),
                },
                Size::new(200., 600.),
            )
            .size;
        assert!(narrow_scaled.height > narrow_1x.height);
    }

    #[test]
    fn replace_value_preserves_surface_config_mount_and_ime_guard() {
        let field = TextFieldContent::new("Font family", "Mono")
            .with_surface_presentation(TextSurfacePresentation::Content)
            .with_alignment(crate::TextSurfaceAlignment::Trailing)
            .with_help("Preferred monospace font");
        let mut host = ContentHost::new(Content::new(ComponentId(100), field)).unwrap();
        let mount = host.semantic_mount(ComponentId(100)).unwrap();

        let node = host.get_mut(ComponentId(100)).unwrap();
        let tf = node.component_mut::<TextFieldContent>().unwrap();
        let res = tf.replace_value(
            "Inter",
            crate::ExternalSelection::Reset,
            crate::ExternalUndo::Reset,
        );
        assert!(matches!(
            res,
            crate::ExternalValueResult::Applied { changed: true, .. }
        ));
        assert_eq!(tf.text(), "Inter");
        assert_eq!(tf.surface_presentation(), TextSurfacePresentation::Content);
        assert_eq!(tf.alignment(), crate::TextSurfaceAlignment::Trailing);
        assert_eq!(tf.field().help, "Preferred monospace font");
        assert_eq!(host.semantic_mount(ComponentId(100)), Some(mount));

        let tf = host
            .get_mut(ComponentId(100))
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap();
        assert!(tf.set_composition_preview("中", 1..1, None, std::iter::once(0..1).collect()));
        let blocked = tf.replace_value(
            "Other",
            crate::ExternalSelection::Reset,
            crate::ExternalUndo::Reset,
        );
        assert_eq!(
            blocked,
            crate::ExternalValueResult::Conflict(crate::ExternalValueConflict::Composition)
        );
        assert_eq!(tf.text(), "中Inter");
    }

    #[test]
    fn macos_keyboard_shortcuts_work_across_text_field_and_markdown_editor() {
        use std::rc::Rc;
        use tekes_ui_text::{
            coretext::{CoreTextFonts, CoreTextShaper},
            model::{Paragraph, ShapeOptions},
            style::TextStyle,
            traits::Shaper,
        };

        struct RealText(CoreTextShaper);
        impl ButtonTextRenderer for RealText {
            fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
                Some(self)
            }
            fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
                let style = TextStyle::system(role.style().size).with_weight(role.style().weight);
                let p = self.0.shape(
                    text,
                    &style,
                    &ShapeOptions {
                        width: max_width.is_finite().then_some(f64::from(max_width)),
                        line_spacing: 0.0,
                    },
                );
                Size::new(p.width as f32, p.height as f32)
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
        impl TextSurfaceTextRenderer for RealText {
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
        impl TextSurfaceHost for RealText {
            fn shape_surface(
                &mut self,
                text: &str,
                role: proposal::TextRole,
                width: Option<f32>,
            ) -> Rc<Paragraph> {
                let style = TextStyle::system(role.style().size).with_weight(role.style().weight);
                Rc::new(self.0.shape(
                    text,
                    &style,
                    &ShapeOptions {
                        width: width.map(f64::from),
                        line_spacing: 0.0,
                    },
                ))
            }
        }

        let mut text = RealText(CoreTextShaper::new(CoreTextFonts::new()));
        let key_evt = |key: Option<ControlKey>,
                       native_code: u16,
                       chars: &str,
                       shift: bool,
                       control: bool,
                       alt: bool,
                       command: bool| ContentKeyEvent {
            key,
            down: true,
            repeat: false,
            modifiers: InputModifiers {
                shift,
                control,
                alt,
                command,
                caps_lock: false,
                function: false,
            },
            native_code,
            characters: chars.to_owned(),
            characters_ignoring_modifiers: chars.to_owned(),
        };

        // 1. Plain multiline TextFieldContent: Cmd+Arrows, Opt+Arrows, Ctrl bindings, Delete variants, Home/End, PageUp/PageDown
        let tf = TextFieldContent::multiline("Composer", "alpha beta\ngamma delta\nepsilon zeta");
        let mut host = ContentHost::new(Content::new(ComponentId(101), tf)).unwrap();
        let bounds = Rect::new(0.0, 0.0, 260.0, 120.0);
        let mut scene = Scene::new();
        host.render(
            &mut scene,
            &mut text,
            bounds,
            bounds,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(host.focus(Some(ComponentId(101)), true));
        // Place caret in middle of line 2 ("gamma |delta")
        host.get_mut(ComponentId(101))
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap()
            .surface
            .input
            .select(17, false);

        // Cmd+Left -> beginning of current line (offset 11, after "alpha beta\n")
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Left),
                123,
                "",
                false,
                false,
                false,
                true,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            11..11
        );

        // Cmd+Right -> end of current line (offset 22, before "\nepsilon zeta")
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Right),
                124,
                "",
                false,
                false,
                false,
                true,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            22..22
        );

        // Cmd+Up -> start of document (0)
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Up),
                126,
                "",
                false,
                false,
                false,
                true,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            0..0
        );

        // Cmd+Down -> end of document (35)
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Down),
                125,
                "",
                false,
                false,
                false,
                true,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            35..35
        );

        // Opt+Left (word left), Opt+Shift+Left (extend selection left by word)
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Left),
                123,
                "",
                false,
                false,
                true,
                false,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            31..31
        );
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Left),
                123,
                "",
                true,
                false,
                true,
                false,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            30..31
        );

        // Opt+Up (paragraph start) & Opt+Down (paragraph end)
        host.get_mut(ComponentId(101))
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap()
            .surface
            .input
            .select(17, false);
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Up),
                126,
                "",
                false,
                false,
                true,
                false,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            11..11
        );
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Up),
                126,
                "",
                false,
                false,
                true,
                false,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            0..0
        );
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(
                Some(ControlKey::Down),
                125,
                "",
                false,
                false,
                true,
                false,
            )),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .selection(),
            10..10
        );

        // Ctrl+A / Ctrl+E
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(None, 0, "a", false, true, false, false)),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .caret,
            0
        );
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(None, 14, "e", false, true, false, false)),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .caret,
            10
        );

        // Cmd+ForwardDelete (DeleteToEndOfLine) and Cmd+Backspace (DeleteToBeginningOfLine)
        host.get_mut(ComponentId(101))
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap()
            .surface
            .input
            .select(5, false);
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(None, 117, "", false, false, false, true)),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .text(),
            "alpha\ngamma delta\nepsilon zeta"
        );
        host.event_with_text(
            &ContentEvent::KeyInput(key_evt(None, 51, "", false, false, false, true)),
            &mut text,
        )
        .unwrap();
        assert_eq!(
            host.get(ComponentId(101))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .text(),
            "\ngamma delta\nepsilon zeta"
        );

        // PageUp / PageDown & Home / End on scrollable multiline
        let tall = (0..12)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let paged =
            TextFieldContent::multiline("Paged", &tall).with_viewport(TextViewport::Fixed(48.0));
        let mut phost = ContentHost::new(Content::new(ComponentId(102), paged)).unwrap();
        let small_bounds = Rect::new(0.0, 0.0, 260.0, 64.0);
        phost
            .render(
                &mut scene,
                &mut text,
                small_bounds,
                small_bounds,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
        assert!(phost.focus(Some(ComponentId(102)), true));
        assert_eq!(
            phost
                .get(ComponentId(102))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .caret,
            0
        );
        phost
            .event_with_text(
                &ContentEvent::KeyInput(key_evt(None, 121, "", false, false, false, false)),
                &mut text,
            )
            .unwrap();
        let after_pgdn = phost
            .get(ComponentId(102))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .input()
            .caret;
        assert!(after_pgdn > 0, "PageDown moves caret down");
        phost
            .event_with_text(
                &ContentEvent::KeyInput(key_evt(None, 116, "", false, false, false, false)),
                &mut text,
            )
            .unwrap();
        assert_eq!(
            phost
                .get(ComponentId(102))
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .caret,
            0,
            "PageUp returns caret toward top"
        );
        let limit_y = phost
            .get(ComponentId(102))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .scroll()
            .limit()
            .y;
        assert!(limit_y > 0.0);
        phost
            .event_with_text(
                &ContentEvent::KeyInput(key_evt(
                    Some(ControlKey::End),
                    119,
                    "",
                    false,
                    false,
                    false,
                    false,
                )),
                &mut text,
            )
            .unwrap();
        let tf_ref = phost
            .get(ComponentId(102))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        assert_eq!(
            tf_ref.surface().input().caret,
            0,
            "plain End preserves caret"
        );
        assert!(
            (tf_ref.surface().scroll().offset.y - limit_y).abs() < 0.5,
            "plain End scrolls to bottom"
        );

        // 2. MarkdownEditorContent (Composer): Cmd+Left/Right/Up/Down, Opt+Left/Right, Cmd+ForwardDelete
        let md = MarkdownEditorContent::new("composer", 1, "first **bold**\nsecond line").unwrap();
        let mut mhost = ContentHost::new(Content::new(ComponentId(103), md)).unwrap();
        mhost
            .render(
                &mut scene,
                &mut text,
                bounds,
                bounds,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
        assert!(mhost.focus(Some(ComponentId(103)), true));
        mhost
            .event_with_text(
                &ContentEvent::KeyInput(key_evt(
                    Some(ControlKey::Up),
                    126,
                    "",
                    false,
                    false,
                    false,
                    true,
                )),
                &mut text,
            )
            .unwrap();
        assert_eq!(
            mhost
                .get(ComponentId(103))
                .unwrap()
                .component::<MarkdownEditorContent>()
                .unwrap()
                .source_selection()
                .1,
            0
        );
        mhost
            .event_with_text(
                &ContentEvent::KeyInput(key_evt(
                    Some(ControlKey::Down),
                    125,
                    "",
                    false,
                    false,
                    false,
                    true,
                )),
                &mut text,
            )
            .unwrap();
        let end_len = "first **bold**\nsecond line".len();
        assert_eq!(
            mhost
                .get(ComponentId(103))
                .unwrap()
                .component::<MarkdownEditorContent>()
                .unwrap()
                .source_selection()
                .1,
            end_len
        );
        mhost
            .event_with_text(
                &ContentEvent::KeyInput(key_evt(
                    Some(ControlKey::Left),
                    123,
                    "",
                    false,
                    false,
                    false,
                    true,
                )),
                &mut text,
            )
            .unwrap();
        assert_eq!(
            mhost
                .get(ComponentId(103))
                .unwrap()
                .component::<MarkdownEditorContent>()
                .unwrap()
                .source_selection()
                .1,
            "first **bold**\n".len()
        );
        mhost
            .event_with_text(
                &ContentEvent::KeyInput(key_evt(None, 117, "", false, false, false, true)),
                &mut text,
            )
            .unwrap();
        assert_eq!(
            mhost
                .get(ComponentId(103))
                .unwrap()
                .component::<MarkdownEditorContent>()
                .unwrap()
                .source(),
            "first **bold**\n"
        );
    }
}
