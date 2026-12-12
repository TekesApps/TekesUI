use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextEditCommand, TextSurfaceHost,
    TextSurfaceTextRenderer,
    collections_view::DiffViewRuntime,
    composition::{
        AccessibilityAction, Component, ComponentId, Content, ContentEvent, ContentHost,
        ContentKeyEvent, ContentRole, DiffReviewContent, InputModifiers, RichDocument,
        TextFieldContent,
    },
    extended::{DiffHunkDecision, DiffView},
};
use tekes_ui_scene::{Point, Primitive, Rect, Scene, Size};
use tekes_ui_text::{FontInfo, Line, Paragraph, ShapedGlyph, ShapedRun};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

#[derive(Default)]
struct MetricsText {
    drawn: Vec<(String, Rgba, Rect)>,
    pushed: Vec<(String, Rgba, Rect)>,
}

impl ButtonTextRenderer for MetricsText {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }

    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let char_w = if role == proposal::TextRole::UiHeading {
            14.0
        } else if role == proposal::TextRole::UiCaption {
            6.0
        } else {
            8.0
        };
        let width = text.chars().count() as f32 * char_w;
        Size::new(width.min(max_width.max(0.0)), role.style().line_height)
    }

    fn draw(
        &mut self,
        _: &mut Scene,
        text: &str,
        _: proposal::TextRole,
        rect: Rect,
        _: ButtonTextAlign,
        ink: Rgba,
    ) {
        self.drawn.push((text.to_owned(), ink, rect));
    }
}

impl TextSurfaceHost for MetricsText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _width: Option<f32>,
    ) -> Rc<Paragraph> {
        let line_h = f64::from(role.style().line_height);
        let ascent = line_h * 0.78;
        let descent = line_h - ascent;
        let mut lines = Vec::new();
        let mut y = 0.0;
        let mut u16 = 0;
        let mut byte = 0;
        let mut max_w = 0.0_f64;
        for segment in text.split_inclusive('\n') {
            let has_nl = segment.ends_with('\n');
            let len_u16 = segment.encode_utf16().count();
            let mut glyphs = Vec::new();
            let mut carets = Vec::new();
            let mut x = 0.0;
            let mut cur = u16;
            for ch in segment.chars() {
                carets.push((cur, x));
                if ch != '\n' {
                    glyphs.push(ShapedGlyph {
                        id: ch as u16,
                        x,
                        y: 0.0,
                        utf16_index: cur,
                        cluster_utf16: cur..cur + ch.len_utf16(),
                    });
                    x += 8.0;
                }
                cur += ch.len_utf16();
            }
            carets.push((u16 + len_u16, x));
            max_w = max_w.max(x);
            lines.push(Line {
                index: lines.len(),
                utf16: u16..u16 + len_u16,
                bytes: byte..byte + segment.len(),
                ascent,
                descent,
                leading: 0.0,
                height: line_h,
                top: y,
                baseline_y: y + ascent,
                width: x,
                width_trimmed: x,
                runs: if glyphs.is_empty() {
                    vec![]
                } else {
                    vec![ShapedRun {
                        font: tekes_ui_scene::FontKey(1),
                        utf16: u16..u16 + len_u16,
                        glyphs,
                    }]
                },
                carets,
                graphemes: vec![],
                has_newline: has_nl,
            });
            y += line_h;
            u16 += len_u16;
            byte += segment.len();
        }
        if lines.is_empty() {
            lines.push(Line {
                index: 0,
                utf16: 0..0,
                bytes: 0..0,
                ascent,
                descent,
                leading: 0.0,
                height: line_h,
                top: 0.0,
                baseline_y: ascent,
                width: 0.0,
                width_trimmed: 0.0,
                runs: vec![],
                carets: vec![(0, 0.0)],
                graphemes: vec![],
                has_newline: false,
            });
        }
        Rc::new(Paragraph {
            lines,
            height: y.max(line_h),
            width: max_w,
            default_line_height: line_h,
            fonts: vec![FontInfo {
                key: tekes_ui_scene::FontKey(1),
                post_script_name: "Mock".into(),
                size: f64::from(role.style().size),
                is_color: false,
            }],
            utf16_len: text.encode_utf16().count(),
        })
    }
}

impl TextSurfaceTextRenderer for MetricsText {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        paragraph: &Paragraph,
        _: Point,
        color: Rgba,
        clip: Rect,
    ) {
        let mut s = String::new();
        for line in &paragraph.lines {
            for run in &line.runs {
                for g in &run.glyphs {
                    if let Some(ch) = char::from_u32(u32::from(g.id)) {
                        s.push(ch);
                    }
                }
            }
        }
        self.pushed.push((s, color, clip));
    }
}

fn key_input(key: ControlKey, modifiers: InputModifiers) -> ContentEvent {
    ContentEvent::KeyInput(ContentKeyEvent {
        key: Some(key),
        down: true,
        repeat: false,
        modifiers,
        native_code: 0,
        characters: String::new(),
        characters_ignoring_modifiers: String::new(),
    })
}

#[test]
fn issue_488_ghost_text_visibility_guards_and_paint() {
    let palette = Palette::from(Theme::LIGHT);
    let frame = Rect::new(0.0, 0.0, 320.0, 64.0);

    let mut plain_field = TextFieldContent::new("Prompt", "let x");
    let mut ghost_field = TextFieldContent::new("Prompt", "let x").with_ghost_text(" = 42;");

    // Unfocused: ghost_text is configured, but active_ghost_text is None and paint matches baseline.
    assert_eq!(ghost_field.ghost_text(), Some(" = 42;"));
    assert_eq!(ghost_field.active_ghost_text(), None);

    let mut plain_text = MetricsText::default();
    plain_field.arrange(&mut plain_text, frame, frame);
    plain_field.paint(
        &mut Scene::new(),
        &mut plain_text,
        frame,
        frame,
        palette.into(),
    );

    let mut ghost_text = MetricsText::default();
    ghost_field.arrange(&mut ghost_text, frame, frame);
    ghost_field.paint(
        &mut Scene::new(),
        &mut ghost_text,
        frame,
        frame,
        palette.into(),
    );
    assert_eq!(plain_text.pushed, ghost_text.pushed);

    // Focused with caret at 0 (< len): still hidden until caret reaches end of text.
    ghost_field.set_focus(true, true);
    assert_eq!(ghost_field.active_ghost_text(), None);

    // Focused with caret at end: active and painted.
    ghost_field.select(5, false);
    assert_eq!(ghost_field.active_ghost_text(), Some(" = 42;"));
    ghost_text.pushed.clear();
    ghost_field.arrange(&mut ghost_text, frame, frame);
    ghost_field.paint(
        &mut Scene::new(),
        &mut ghost_text,
        frame,
        frame,
        palette.into(),
    );
    assert!(
        ghost_text.pushed.iter().any(|(s, _, _)| s == " = 42;"),
        "expected ghost text glyphs in {:?}",
        ghost_text.pushed
    );

    // Disabled / read-only / selection / non-end caret suppress active_ghost_text.
    ghost_field.set_disabled(true);
    assert_eq!(ghost_field.active_ghost_text(), None);
    ghost_field.set_disabled(false);

    ghost_field.set_read_only(true);
    assert_eq!(ghost_field.active_ghost_text(), None);
    ghost_field.set_read_only(false);

    ghost_field.set_selection(0, 2);
    assert_eq!(ghost_field.active_ghost_text(), None);
    ghost_field.select(2, false);
    assert_eq!(ghost_field.active_ghost_text(), None);
    ghost_field.select(5, false);
    assert_eq!(ghost_field.active_ghost_text(), Some(" = 42;"));

    // IME preedit clears/hides ghost text.
    ghost_field.event(&ContentEvent::Preedit {
        text: "あ".into(),
        selection: 1..1,
        clauses: Vec::new(),
        replacement: None,
    });
    assert_eq!(ghost_field.active_ghost_text(), None);
    assert_eq!(ghost_field.ghost_text(), None);
}

#[test]
fn issue_488_ghost_text_accept_word_dismiss_reconcile_and_semantics() {
    let palette = Palette::from(Theme::LIGHT);
    let frame = Rect::new(0.0, 0.0, 360.0, 80.0);

    // Tab accept + Undo
    let mut field = TextFieldContent::new("Prompt", "let x")
        .with_help("Type code")
        .with_ghost_text(" = 42;");
    field.select(5, false);
    let mut host = ContentHost::new(Content::new(ComponentId(1), field)).unwrap();
    host.render(
        &mut Scene::new(),
        &mut MetricsText::default(),
        frame,
        frame,
        palette,
    )
    .unwrap();
    host.focus(Some(ComponentId(1)), true);

    {
        let f = host
            .get(ComponentId(1))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        let sem = f.semantics();
        assert_eq!(sem.value.as_deref(), Some("let x"));
        assert_eq!(
            sem.description.as_deref(),
            Some("Type code — Suggestion:  = 42;")
        );
    }

    let tab_res = host.event(&key_input(
        ControlKey::Tab { reverse: false },
        InputModifiers::default(),
    ));
    assert!(tab_res.consumed && tab_res.changed);
    assert_eq!(
        host.get(ComponentId(1))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "let x = 42;"
    );
    assert_eq!(
        host.get(ComponentId(1))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .ghost_text(),
        None
    );

    let undo_res = host.event(&ContentEvent::TextCommand(TextEditCommand::Undo));
    assert!(undo_res.consumed && undo_res.changed);
    assert_eq!(
        host.get(ComponentId(1))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "let x"
    );

    // Right accept
    host.get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap()
        .set_ghost_text(Some(" = 99;"));
    let right_res = host.event(&key_input(ControlKey::Right, InputModifiers::default()));
    assert!(right_res.consumed && right_res.changed);
    assert_eq!(
        host.get(ComponentId(1))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "let x = 99;"
    );

    // Alt+Right word-by-word accept
    let mut word_field = TextFieldContent::new("Prompt", "hello").with_ghost_text(" world peace");
    word_field.select(5, false);
    let mut word_host = ContentHost::new(Content::new(ComponentId(2), word_field)).unwrap();
    word_host
        .render(
            &mut Scene::new(),
            &mut MetricsText::default(),
            frame,
            frame,
            palette,
        )
        .unwrap();
    word_host.focus(Some(ComponentId(2)), true);
    let alt = InputModifiers {
        alt: true,
        ..Default::default()
    };
    assert!(word_host.event(&key_input(ControlKey::Right, alt)).changed);
    {
        let f = word_host
            .get(ComponentId(2))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        assert_eq!(f.text(), "hello world");
        assert_eq!(f.active_ghost_text(), Some(" peace"));
    }
    assert!(word_host.event(&key_input(ControlKey::Right, alt)).changed);
    {
        let f = word_host
            .get(ComponentId(2))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        assert_eq!(f.text(), "hello world peace");
        assert_eq!(f.active_ghost_text(), None);
    }

    // Escape dismiss (in non-modal host)
    word_host
        .get_mut(ComponentId(2))
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap()
        .set_ghost_text(Some("!"));
    let esc_res = word_host.event(&key_input(ControlKey::Escape, InputModifiers::default()));
    assert!(esc_res.consumed && esc_res.changed);
    {
        let f = word_host
            .get(ComponentId(2))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        assert_eq!(f.text(), "hello world peace");
        assert_eq!(f.ghost_text(), None);
    }

    // Prefix advance vs mismatch clear
    word_host
        .get_mut(ComponentId(2))
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap()
        .set_ghost_text(Some(" today"));
    word_host.event(&ContentEvent::Commit {
        text: " to".into(),
        replacement: None,
    });
    assert_eq!(
        word_host
            .get(ComponentId(2))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .active_ghost_text(),
        Some("day")
    );
    word_host.event(&ContentEvent::Commit {
        text: "z".into(),
        replacement: None,
    });
    assert_eq!(
        word_host
            .get(ComponentId(2))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .ghost_text(),
        None
    );
}

#[test]
fn issue_489_diff_hunks_runtime_invariance_and_indicators() {
    let diff = DiffView::between("ctx\nold1\nmid\nold2", "ctx\nnew1\nmid\nnew2");
    let doc = RichDocument::from_diff(&diff);
    assert_eq!(doc.text(), "ctx\nold1\nnew1\nmid\nold2\nnew2");

    let hunks = diff.hunks();
    assert_eq!(hunks.len(), 2);
    assert_eq!(
        diff.resolve_with_decisions(&[DiffHunkDecision::Accepted, DiffHunkDecision::Rejected]),
        "ctx\nnew1\nmid\nold2"
    );

    let palette = Palette::from(Theme::LIGHT);
    let frame = Rect::new(0.0, 0.0, 400.0, 300.0);
    let mut runtime = DiffViewRuntime::new();
    let mut pending_text = MetricsText::default();
    let mut pending_scene = Scene::new();
    runtime.render(
        &mut pending_scene,
        &mut pending_text,
        &diff,
        frame,
        None,
        palette,
        1.0,
    );
    assert_eq!(runtime.hunk_bounds().len(), 2);
    assert!(
        pending_scene
            .primitives()
            .iter()
            .all(|p| !matches!(p, Primitive::Quad(_))),
        "Pending DiffViewRuntime must not emit extra quads"
    );
    let drawn_pending: Vec<&str> = pending_text
        .drawn
        .iter()
        .map(|(s, _, _)| s.as_str())
        .collect();
    assert_eq!(
        drawn_pending,
        vec!["  ctx", "− old1", "+ new1", "  mid", "− old2", "+ new2"]
    );

    runtime.set_hunk_decision(0, DiffHunkDecision::Accepted);
    runtime.set_hunk_decision(1, DiffHunkDecision::Rejected);
    let mut decided_text = MetricsText::default();
    let mut decided_scene = Scene::new();
    runtime.render(
        &mut decided_scene,
        &mut decided_text,
        &diff,
        frame,
        None,
        palette,
        1.0,
    );
    let drawn_decided: Vec<&str> = decided_text
        .drawn
        .iter()
        .map(|(s, _, _)| s.as_str())
        .collect();
    assert_eq!(
        drawn_decided,
        vec!["  ctx", "✓ old1", "✓ new1", "  mid", "× old2", "× new2"]
    );
    assert!(
        decided_scene
            .primitives()
            .iter()
            .any(|p| matches!(p, Primitive::Quad(_)))
    );
}

#[test]
fn issue_489_diff_review_content_full_host_workflow() {
    let diff = DiffView::between("a\nold1\nb\nold2\nc", "a\nnew1\nb\nnew2\nc");
    let review = DiffReviewContent::new(diff);
    let mut host = ContentHost::new(Content::new(ComponentId(10), review)).unwrap();
    let palette = Palette::from(Theme::LIGHT);
    let frame = Rect::new(0.0, 0.0, 520.0, 320.0);
    let mut text = MetricsText::default();
    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
        .unwrap();

    // Focus via Tab -> hunk 0 focused
    host.event(&key_input(
        ControlKey::Tab { reverse: false },
        InputModifiers::default(),
    ));
    assert_eq!(
        host.get(ComponentId(10))
            .unwrap()
            .component::<DiffReviewContent>()
            .unwrap()
            .focused_hunk(),
        Some(0)
    );

    // Enter accepts hunk 0
    let r = host.event(&key_input(ControlKey::Enter, InputModifiers::default()));
    assert!(r.consumed && r.changed && r.activated);
    assert_eq!(
        host.get(ComponentId(10))
            .unwrap()
            .component::<DiffReviewContent>()
            .unwrap()
            .resolved_text(),
        "a\nnew1\nb\nold2\nc"
    );

    // Down moves to hunk 1; Enter accepts hunk 1; Backspace resets hunk 1
    host.event(&key_input(ControlKey::Down, InputModifiers::default()));
    assert_eq!(
        host.get(ComponentId(10))
            .unwrap()
            .component::<DiffReviewContent>()
            .unwrap()
            .focused_hunk(),
        Some(1)
    );
    host.event(&key_input(ControlKey::Enter, InputModifiers::default()));
    assert_eq!(
        host.get(ComponentId(10))
            .unwrap()
            .component::<DiffReviewContent>()
            .unwrap()
            .resolved_text(),
        "a\nnew1\nb\nnew2\nc"
    );
    host.event(&ContentEvent::TextCommand(TextEditCommand::DeleteBackward));
    assert_eq!(
        host.get(ComponentId(10))
            .unwrap()
            .component::<DiffReviewContent>()
            .unwrap()
            .hunks()[1]
            .decision,
        DiffHunkDecision::Pending
    );

    // Pointer click on hunk 1 Accept badge
    let parts = host
        .get(ComponentId(10))
        .unwrap()
        .component::<DiffReviewContent>()
        .unwrap()
        .semantic_parts();
    assert_eq!(parts.len(), 4);
    assert_eq!(parts[0].semantics.name, "Accept hunk 1");
    assert_eq!(parts[1].semantics.name, "Reject hunk 1");
    assert_eq!(parts[2].semantics.name, "Accept hunk 2");
    assert_eq!(parts[3].semantics.name, "Reject hunk 2");

    let accept2_pt = parts[2].frame.center();
    let down = host.event(&ContentEvent::PointerDown(accept2_pt));
    assert!(down.consumed && down.capture_pointer);
    let up = host.event(&ContentEvent::PointerUp(accept2_pt));
    assert!(up.consumed && up.changed && up.activated);
    assert_eq!(
        host.get(ComponentId(10))
            .unwrap()
            .component::<DiffReviewContent>()
            .unwrap()
            .hunks()[1]
            .decision,
        DiffHunkDecision::Accepted
    );

    // Accessibility action press on Reject hunk 2 (part = 3)
    let ax_res = host.accessibility_action(ComponentId(10), Some(3), AccessibilityAction::Press);
    assert!(ax_res.consumed && ax_res.changed && ax_res.activated);
    let review_ref = host
        .get(ComponentId(10))
        .unwrap()
        .component::<DiffReviewContent>()
        .unwrap();
    assert_eq!(review_ref.hunks()[1].decision, DiffHunkDecision::Rejected);
    assert_eq!(review_ref.resolved_text(), "a\nnew1\nb\nold2\nc");
    let sem = review_ref.semantics();
    assert_eq!(sem.role, ContentRole::Group);
    assert_eq!(sem.name, "Diff Review");
    assert_eq!(sem.value.as_deref(), Some("1/2 accepted, 1 rejected"));
}
