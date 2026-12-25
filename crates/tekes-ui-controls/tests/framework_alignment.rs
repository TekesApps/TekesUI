//! Framework alignment regression tests (#534-#538):
//! - #534: Calm 2pt @ 18% focus halo vs unchanged *-ic 2pt opaque border-focused
//! - #535: Host-owned FocusModality (Pointer vs Keyboard) & focus_preserving_modality
//! - #536: MarkdownEditorContent delegate_focus_ring parity & single-ring PanelContent contract
//! - #537: Empty focused placeholder persistence until input or IME preedit
//! - #538: Button::with_fill_width(true) full-width selectable Quiet rows & symmetric insets

use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ButtonVariant, ControlKey, TextSurfaceHost,
    TextSurfaceTextRenderer,
    composition::{
        Button, ComponentId, Content, ContentEvent, ContentHost, FocusModality, IconImage,
        IconRenderError, MarkdownEditorContent, PanelContent, StackContent, StatusBadgeContent,
        StatusBadgePresentation, TextFieldContent,
    },
    extended::StatusBadge,
    layout_view::IconRenderer,
};
use tekes_ui_scene::{ImageId, Point, Primitive, Rect, Scene, Size};
use tekes_ui_text::{FontInfo, Line, Paragraph, ShapedGlyph, ShapedRun};
use tekes_ui_tokens::{
    Palette, Rgba, Theme,
    proposal::{self, layout::MainAxisDistribution},
};

#[derive(Default)]
struct StubIcons;

impl IconRenderer for StubIcons {
    fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
    fn prepare_icon(
        &mut self,
        _: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        Ok(IconImage::new(ImageId(7), Rc::new(())))
    }
}

#[derive(Default)]
struct RecordingText {
    drawn: Vec<(String, Rect, ButtonTextAlign, Rgba)>,
    pushed: Vec<(Point, usize)>,
    icons: StubIcons,
}

impl ButtonTextRenderer for RecordingText {
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(&mut self.icons)
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let char_w = 8.0_f32;
        let line_h = role.style().line_height;
        if text.is_empty() {
            return Size::new(0.0, line_h);
        }
        let natural = text.chars().count() as f32 * char_w;
        if max_width.is_finite() && max_width > 0.0 && natural > max_width {
            let per_line = (max_width / char_w).floor().max(1.0);
            let lines = (text.chars().count() as f32 / per_line).ceil().max(1.0);
            Size::new(max_width, lines * line_h)
        } else {
            Size::new(natural, line_h)
        }
    }
    fn draw(
        &mut self,
        _: &mut Scene,
        text: &str,
        _: proposal::TextRole,
        rect: Rect,
        align: ButtonTextAlign,
        ink: Rgba,
    ) {
        self.drawn.push((text.to_string(), rect, align, ink));
    }
}

impl TextSurfaceHost for RecordingText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _width: Option<f32>,
    ) -> Rc<Paragraph> {
        let line_h = f64::from(role.style().line_height);
        let ascent = line_h * 0.78;
        let descent = line_h - ascent;
        let len_u16 = text.encode_utf16().count();
        let mut glyphs = Vec::new();
        let mut carets = Vec::new();
        let mut x = 0.0;
        let mut cur = 0;
        for ch in text.chars() {
            carets.push((cur, x));
            glyphs.push(ShapedGlyph {
                id: ch as u16,
                x,
                y: 0.0,
                utf16_index: cur,
                cluster_utf16: cur..cur + ch.len_utf16(),
            });
            x += 8.0;
            cur += ch.len_utf16();
        }
        carets.push((len_u16, x));
        Rc::new(Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..len_u16,
                bytes: 0..text.len(),
                ascent,
                descent,
                leading: 0.0,
                height: line_h,
                top: 0.0,
                baseline_y: ascent,
                width: x,
                width_trimmed: x,
                runs: if glyphs.is_empty() {
                    vec![]
                } else {
                    vec![ShapedRun {
                        font: tekes_ui_scene::FontKey(1),
                        utf16: 0..len_u16,
                        glyphs,
                    }]
                },
                carets,
                graphemes: vec![],
                has_newline: false,
            }],
            height: line_h,
            width: x,
            default_line_height: line_h,
            fonts: vec![FontInfo {
                key: tekes_ui_scene::FontKey(1),
                post_script_name: "Mock".into(),
                size: f64::from(role.style().size),
                is_color: false,
            }],
            utf16_len: len_u16,
        })
    }
}

impl TextSurfaceTextRenderer for RecordingText {
    fn push_visible(&mut self, _: &mut Scene, p: &Paragraph, origin: Point, _: Rgba, _: Rect) {
        let glyphs: usize = p
            .lines
            .iter()
            .flat_map(|l| &l.runs)
            .map(|r| r.glyphs.len())
            .sum();
        self.pushed.push((origin, glyphs));
    }
}

#[test]
fn focus_modality_tracks_pointer_vs_keyboard_and_focus_preserving_modality() {
    let field = TextFieldContent::new("Input", "");
    let btn = Button::new("Plus").with_variant(ButtonVariant::Secondary);
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        StackContent::horizontal(
            8.0,
            vec![
                Content::new(ComponentId(2), field),
                Content::new(ComponentId(3), btn).preserving_focus(),
            ],
        )
        .with_flexible_child(ComponentId(2)),
    ))
    .expect("host");
    host.set_window_active(true);
    let mut text = RecordingText::default();
    let frame = Rect::new(0.0, 0.0, 320.0, 48.0);
    host.render(
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .expect("render");
    assert_eq!(host.focus_modality(), FocusModality::Pointer);
    assert!(!host.focus_visible_for_modality());

    // Tab enters Keyboard modality.
    host.event(&ContentEvent::Key {
        key: ControlKey::Tab { reverse: false },
        down: true,
    });
    assert_eq!(host.focused(), Some(ComponentId(2)));
    assert_eq!(host.focus_modality(), FocusModality::Keyboard);
    assert!(host.focus_visible_for_modality());

    // Primary pointer down on a preserving_focus button switches modality back to Pointer.
    let btn_center = host.get(ComponentId(3)).unwrap().frame().center();
    host.event(&ContentEvent::PointerDown(btn_center));
    host.event(&ContentEvent::PointerUp(btn_center));
    assert_eq!(host.focus_modality(), FocusModality::Pointer);
    assert!(!host.focus_visible_for_modality());

    // Clear focus and restore via focus_preserving_modality -> respects Pointer (focus_visible = false).
    assert!(host.focus(None, false));
    assert_eq!(host.focus_modality(), FocusModality::Pointer);
    assert!(host.focus_preserving_modality(Some(ComponentId(2))));
    assert!(
        !host
            .get(ComponentId(2))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .focus_visible()
    );

    // Tab back in -> Keyboard, then focus_preserving_modality preserves Keyboard (focus_visible = true).
    let _ = host.focus(None, false);
    assert!(host.focus(Some(ComponentId(2)), true));
    assert_eq!(host.focus_modality(), FocusModality::Keyboard);
    assert!(host.focus(None, false));
    assert!(host.focus_preserving_modality(Some(ComponentId(2))));
    assert!(
        host.get(ComponentId(2))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .focus_visible()
    );
}

#[test]
fn markdown_editor_delegates_focus_parity_and_sibling_button_avoids_panel_double_ring() {
    let md = MarkdownEditorContent::new("composer-md", 1, "Hello")
        .expect("md")
        .with_delegate_focus_ring(true);
    assert!(md.delegates_focus_ring());
    let btn = Button::new("Send").with_variant(ButtonVariant::Primary);
    let panel = PanelContent::new(Content::new(
        ComponentId(2),
        StackContent::horizontal(
            8.0,
            vec![
                Content::new(ComponentId(3), md),
                Content::new(ComponentId(4), btn),
            ],
        )
        .with_flexible_child(ComponentId(3)),
    ))
    .expect("panel");
    let mut host = ContentHost::new(Content::new(ComponentId(1), panel)).expect("host");
    host.set_window_active(true);

    let frame = Rect::new(20.0, 20.0, 320.0, 80.0);
    let mut text = RecordingText::default();
    host.render(
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .expect("initial render");

    let palette = Palette::from(Theme::LIGHT);
    let accent = palette.color("border-focused").unwrap();
    let stroke_w = proposal::metric("stroke", "c-focus-stroke-width").unwrap();
    let count_focus_crisp = |scene: &Scene| {
        scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Quad(q)
                    if q.fill.a == 0.0
                        && q.border_color == accent
                        && q.border_width == stroke_w =>
                {
                    Some(q.rect)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    // 1. MarkdownEditorContent with focus_visible = true paints ONE outer Panel ring and ZERO inner rings.
    assert!(host.focus(Some(ComponentId(3)), true));
    let mut md_scene = Scene::new();
    host.render(&mut md_scene, &mut text, frame, frame, palette)
        .expect("md render");
    let md_rings = count_focus_crisp(&md_scene);
    assert_eq!(md_rings, vec![frame.inset(-1.0)]);

    // 2. Programmatic pointer-modality focus paints the exact same single outer Panel ring (no inner box).
    let _ = host.focus(None, false);
    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
        .expect("blur render");
    assert!(host.focus(Some(ComponentId(3)), false));
    let mut pointer_scene = Scene::new();
    host.render(&mut pointer_scene, &mut text, frame, frame, palette)
        .expect("pointer render");
    assert_eq!(
        count_focus_crisp(&pointer_scene),
        vec![frame.inset(-1.0)],
        "editable delegated MarkdownEditorContent paints identical outer Panel ring on pointer focus"
    );

    // 3. Keyboard-focusing the sibling Button paints ONLY the button's focus ring, NOT the Panel ring.
    assert!(host.focus(Some(ComponentId(4)), true));
    let mut btn_scene = Scene::new();
    host.render(&mut btn_scene, &mut text, frame, frame, palette)
        .expect("btn render");
    let btn_frame = host.get(ComponentId(4)).unwrap().frame();
    let btn_rings = count_focus_crisp(&btn_scene);
    assert_eq!(btn_rings, vec![btn_frame.inset(-1.0)]);
}

#[test]
fn placeholder_remains_visible_while_empty_and_focused_until_preedit_or_text() {
    let mut field = TextFieldContent::new("Search", "");
    field.set_placeholder(Some("Ask Tekes…".to_owned()));
    let mut host = ContentHost::new(Content::new(ComponentId(10), field)).expect("host");
    host.set_window_active(true);
    let palette = Palette::from(Theme::LIGHT);
    let frame = Rect::new(0.0, 0.0, 240.0, 36.0);

    let mut text = RecordingText::default();
    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
        .expect("unfocused render");
    assert!(
        text.pushed.iter().any(|(_, glyphs)| *glyphs == 10),
        "placeholder renders while empty & unfocused"
    );

    // Focus with pointer modality -> placeholder still renders.
    assert!(host.focus(Some(ComponentId(10)), false));
    text.pushed.clear();
    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
        .expect("focused empty render");
    assert!(
        text.pushed.iter().any(|(_, glyphs)| *glyphs == 10),
        "placeholder remains visible while empty & focused"
    );

    // Active IME preedit hides placeholder.
    host.event(&ContentEvent::Preedit {
        text: "ni".to_owned(),
        selection: 2..2,
        clauses: vec![],
        replacement: None,
    });
    text.pushed.clear();
    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
        .expect("preedit render");
    assert!(
        !text.pushed.iter().any(|(_, glyphs)| *glyphs == 10),
        "placeholder hides during IME preedit"
    );
}

#[test]
fn fill_width_quiet_button_stretches_to_available_width_with_symmetric_leading_inset() {
    let mut btn = Button::icon_label("tekes-attach", "Attach files...")
        .unwrap_or_else(|_| Button::new("Attach files..."))
        .with_variant(ButtonVariant::Quiet)
        .with_content_alignment(MainAxisDistribution::Start)
        .with_fill_width(true);
    btn.set_selection_fill_only(true);
    btn.set_selected(true);
    assert!(btn.fills_width());

    let mut host = ContentHost::new(Content::new(
        ComponentId(20),
        StackContent::vertical(4.0, vec![Content::new(ComponentId(21), btn)]),
    ))
    .expect("host");
    let palette = Palette::from(Theme::LIGHT);
    let container = Rect::new(10.0, 10.0, 420.0, 60.0);
    let mut text = RecordingText::default();
    let mut scene = Scene::new();
    host.render(&mut scene, &mut text, container, container, palette)
        .expect("render");

    let row_frame = host.get(ComponentId(21)).unwrap().frame();
    assert_eq!(
        row_frame.size.width, 420.0,
        "fill_width button expands to full container width"
    );
    let (_, text_rect, _, _) = text.drawn.last().expect("drawn label");
    assert!(
        text_rect.min_x() > row_frame.min_x() + 6.0,
        "selectable fill_width Quiet row preserves leading inset (label min_x={} vs row min_x={})",
        text_rect.min_x(),
        row_frame.min_x()
    );
    let selection_bg = scene.primitives().iter().find_map(|p| match p {
        Primitive::Quad(q) if q.rect == row_frame => Some(q.rect),
        _ => None,
    });
    assert_eq!(
        selection_bg,
        Some(row_frame),
        "selection pill covers full row width"
    );
}

#[test]
fn status_badge_defaults_to_dot_presentation_uses_tokens_and_survives_update() {
    let mut text = RecordingText::default();
    let palette = Palette::from(Theme::LIGHT);
    let mut badge = StatusBadgeContent::new(StatusBadge::Succeeded, "Connected").unwrap();
    assert_eq!(badge.presentation(), StatusBadgePresentation::Dot);

    let mut host = ContentHost::new(Content::new(ComponentId(30), badge.clone())).expect("host");
    let frame = Rect::new(0.0, 0.0, 160.0, 24.0);
    let mut scene = Scene::new();
    host.render(&mut scene, &mut text, frame, frame, palette)
        .expect("render default dot badge");

    let dot_quads: Vec<_> = scene
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Quad(q) if q.rect.size.width == 6.0 && q.rect.size.height == 6.0 => Some(*q),
            _ => None,
        })
        .collect();
    assert_eq!(
        dot_quads.len(),
        1,
        "default Dot presentation emits 6pt dot and zero capsule background quad"
    );
    assert_eq!(
        dot_quads[0].fill,
        palette.color("c-status-dot-succeeded").unwrap()
    );
    assert_eq!(
        text.drawn.last().unwrap().3,
        palette.color("c-status-dot-label-succeeded").unwrap()
    );

    // Updating the badge model/label preserves Dot presentation and resolves Failed crimson dot.
    host.get_mut(ComponentId(30))
        .unwrap()
        .component_mut::<StatusBadgeContent>()
        .unwrap()
        .update(StatusBadge::Failed, "Failed", None, None, false)
        .unwrap();
    assert_eq!(
        host.get(ComponentId(30))
            .unwrap()
            .component::<StatusBadgeContent>()
            .unwrap()
            .presentation(),
        StatusBadgePresentation::Dot
    );
    scene = Scene::new();
    text.drawn.clear();
    host.render(&mut scene, &mut text, frame, frame, palette)
        .expect("render updated failed dot badge");
    let failed_dots: Vec<_> = scene
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Quad(q) if q.rect.size.width == 6.0 && q.rect.size.height == 6.0 => Some(*q),
            _ => None,
        })
        .collect();
    assert_eq!(failed_dots.len(), 1);
    assert_eq!(
        failed_dots[0].fill,
        palette.color("c-status-dot-failed").unwrap()
    );
    assert_eq!(
        text.drawn.last().unwrap().3,
        palette.color("c-status-dot-label-failed").unwrap()
    );

    // Opt-in Capsule retains measured padding and pill background.
    badge.set_presentation(StatusBadgePresentation::Capsule);
    assert_eq!(badge.presentation(), StatusBadgePresentation::Capsule);
}

#[test]
fn custom_token_table_and_chromatic_accent_keep_expected_framework_boundaries() {
    use tekes_ui_tokens::CustomPaletteSource;

    // 1. Chromatic AccentSeed must NOT tint focus rings blue/chromatic.
    let blue_palette = Palette::from_accent_seed(Theme::LIGHT, [0, 122, 255]);
    let field = TextFieldContent::new("Focused", "");
    let mut host = ContentHost::new(Content::new(ComponentId(40), field)).expect("host");
    host.set_window_active(true);
    let _ = host.focus(Some(ComponentId(40)), true);
    let frame = Rect::new(20.0, 20.0, 200.0, 36.0);
    let mut text = RecordingText::default();
    let mut scene = Scene::new();
    host.render(&mut scene, &mut text, frame, frame, blue_palette)
        .expect("render focused field under chromatic seed");
    let neutral_focus = Palette::from(Theme::LIGHT).color("border-focused").unwrap();
    let stroke_w = proposal::metric("stroke", "c-focus-stroke-width").unwrap();
    let blue_accent = blue_palette.color("accent-outline").unwrap();
    assert!(
        scene.primitives().iter().any(|p| matches!(
            p,
            Primitive::Quad(q)
                if q.fill.a > 0.0
                    && q.border_width == stroke_w
                    && q.border_color == neutral_focus
        )),
        "Field focus stroke stays neutral border-focused under AccentSeed"
    );
    assert!(
        !scene.primitives().iter().any(|p| matches!(
            p,
            Primitive::Quad(q) if q.border_width > 0.0 && q.border_color == blue_accent
        )),
        "Chromatic AccentSeed must not tint Field focus border blue"
    );

    // 2. CustomPaletteSource overrides propagate through token aliases for focus & dot badges.
    fn custom_resolver(_id: usize, role: &str, _theme: Theme) -> Option<Rgba> {
        match role {
            "border-focused" => Some(Rgba::rgb8(90, 90, 90)),
            "c-status-dot-succeeded" => Some(Rgba::rgb8(16, 112, 64)),
            "status-failed" => Some(Rgba::rgb8(160, 48, 48)),
            _ => None,
        }
    }
    let custom = Palette::from_custom(
        Theme::LIGHT,
        CustomPaletteSource::new(900, "custom-tokens", custom_resolver),
    );
    let mut custom_scene = Scene::new();
    host.render(&mut custom_scene, &mut text, frame, frame, custom)
        .expect("render focused field under custom palette");
    let expected_custom_focus = custom.color("border-focused").unwrap();
    assert_eq!(expected_custom_focus.r, Rgba::rgb8(90, 90, 90).r);
    assert_eq!(expected_custom_focus.g, Rgba::rgb8(90, 90, 90).g);
    assert_eq!(expected_custom_focus.b, Rgba::rgb8(90, 90, 90).b);
    assert_eq!(expected_custom_focus.a, neutral_focus.a);
    assert!(custom_scene.primitives().iter().any(|p| matches!(
        p,
        Primitive::Quad(q)
            if q.fill.a > 0.0
                && q.border_width == stroke_w
                && q.border_color == expected_custom_focus
    )));
    assert_eq!(
        custom.color("c-status-dot-succeeded"),
        Some(Rgba::rgb8(16, 112, 64))
    );
    assert_eq!(
        custom.color("c-status-dot-failed"),
        Some(Rgba::rgb8(160, 48, 48))
    );
}
