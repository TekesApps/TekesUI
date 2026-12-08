#![cfg(all(feature = "fs-store", feature = "ui"))]

use std::path::PathBuf;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, TextEditCommand, TextSurfaceHost, TextSurfaceTextRenderer,
    composition::{ComponentId, ContentEvent},
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_settings::{Draft, FileProvider, Schema, SettingsForm, Snapshot};
use tekes_ui_tokens::{Rgba, Theme, proposal};

fn layout_schema() -> Schema {
    Schema::parse(include_str!("fixtures/layout.schema.toml")).unwrap()
}

fn temp_settings_path(tag: &str) -> PathBuf {
    std::env::temp_dir()
        .join(format!(
            "tekes-settings-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
        .join("settings.toml")
}

#[derive(Default)]
struct Metrics;

impl Metrics {
    fn shape_paragraph(
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> tekes_ui_text::Paragraph {
        let char_w = 8.;
        let line_h = f64::from(role.style().line_height);
        let natural = text.chars().count() as f32 * char_w;
        let max_w = width.filter(|w| w.is_finite()).unwrap_or(f32::MAX);
        let line_count = if max_w <= 0. || natural <= max_w {
            1
        } else {
            (natural / max_w.max(char_w)).ceil().max(1.) as usize
        };
        let para_w = f64::from(natural.min(max_w));
        let u16_len = text.encode_utf16().count();
        let lines = (0..line_count)
            .map(|idx| tekes_ui_text::Line {
                index: idx,
                utf16: 0..u16_len,
                bytes: 0..text.len(),
                ascent: line_h * 0.8,
                descent: line_h * 0.2,
                leading: 0.,
                height: line_h,
                top: idx as f64 * line_h,
                baseline_y: idx as f64 * line_h + line_h * 0.8,
                width: para_w,
                width_trimmed: para_w,
                runs: vec![],
                carets: (0..=u16_len)
                    .map(|i| (i, i as f64 * f64::from(char_w)))
                    .collect(),
                graphemes: vec![],
                has_newline: false,
            })
            .collect();
        tekes_ui_text::Paragraph {
            lines,
            height: line_count as f64 * line_h,
            width: para_w,
            default_line_height: line_h,
            fonts: vec![],
            utf16_len: u16_len,
        }
    }
}

impl TextSurfaceTextRenderer for Metrics {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        _: &tekes_ui_text::Paragraph,
        _: Point,
        _: Rgba,
        _: Rect,
    ) {
    }
}

impl TextSurfaceHost for Metrics {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> std::rc::Rc<tekes_ui_text::Paragraph> {
        std::rc::Rc::new(Self::shape_paragraph(text, role, width))
    }

    fn shape_label(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: f32,
        _: tekes_ui_text::LabelOptions,
    ) -> Option<std::rc::Rc<tekes_ui_text::LabelLayout>> {
        Some(std::rc::Rc::new(tekes_ui_text::LabelLayout::new(
            text,
            Self::shape_paragraph(text, role, Some(width)),
            f64::from(width),
            0.,
            vec![],
        )))
    }
}

impl ButtonTextRenderer for Metrics {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }

    fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
        let p = Self::shape_paragraph(value, role, Some(width));
        Size::new(p.width as f32, p.height as f32)
    }

    fn draw(
        &mut self,
        _: &mut Scene,
        _: &str,
        _: proposal::TextRole,
        _: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
    }
}

fn render_form(form: &mut SettingsForm, text: &mut Metrics) {
    let frame = Rect::new(0., 0., 640., 600.);
    form.render(
        &mut Scene::new(),
        text,
        frame,
        tekes_ui_tokens::Palette::from(Theme::LIGHT),
    )
    .unwrap();
}

fn commit_field_text(
    form: &mut SettingsForm,
    text: &mut Metrics,
    schema: &Schema,
    draft: &mut Draft,
    id: ComponentId,
    value: &str,
) {
    if form.host().focused() != Some(id) {
        assert!(form.focus(Some(id), true));
    }
    form.event(
        &ContentEvent::TextCommand(TextEditCommand::SelectAll),
        text,
        schema,
        draft,
    )
    .unwrap();
    form.event(
        &ContentEvent::Commit {
            text: value.into(),
            replacement: None,
        },
        text,
        schema,
        draft,
    )
    .unwrap();
}

#[test]
fn leading_zero_plain_integer_save_does_not_re_dirty_on_pointer_move() {
    let schema = layout_schema();
    let font_size_field = &schema.settings[3];
    assert_eq!(font_size_field.label, "字号");
    let font_size_id = ComponentId(103);

    let path = temp_settings_path("461-leading-zero");
    let provider = FileProvider::open(path.clone(), schema.namespace.clone()).unwrap();
    let mut draft = Draft::new(Snapshot::default());
    let mut form = SettingsForm::new_autosave(&schema, &draft).unwrap();
    let mut text = Metrics;
    render_form(&mut form, &mut text);

    commit_field_text(
        &mut form,
        &mut text,
        &schema,
        &mut draft,
        font_size_id,
        "015",
    );
    assert!(draft.dirty());

    let sub = draft.submit(&schema, "sub-015".into()).unwrap();
    let saved = provider.commit(&sub).unwrap();
    draft.accept(&schema, &sub, saved).unwrap();

    assert!(!draft.dirty());
    let loaded = provider.load().unwrap();
    assert_eq!(loaded.revision, 1);
    assert_eq!(
        loaded.overrides["reading"]["font_size"].as_integer(),
        Some(15)
    );
    let gen_after_accept = draft.generation;

    for i in 0..3 {
        form.event(
            &ContentEvent::PointerMove(Point::new(10. + i as f32, 10.)),
            &mut text,
            &schema,
            &mut draft,
        )
        .unwrap();
        let _ = form.collect(&schema, &mut draft);
        assert!(
            !draft.dirty(),
            "PointerMove/collect must not re-dirty after canonical integer save"
        );
        assert_eq!(draft.generation, gen_after_accept);
    }

    let after_moves = provider.load().unwrap();
    assert_eq!(after_moves.revision, 1);

    drop(provider);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn plain_string_preedit_and_cancel_leave_draft_and_generation_untouched() {
    let schema = layout_schema();
    let workspace_field = &schema.settings[0];
    assert_eq!(workspace_field.label, "工作区名称");
    let workspace_id = ComponentId(100);

    let mut draft = Draft::new(Snapshot::default());
    let mut form = SettingsForm::new_autosave(&schema, &draft).unwrap();
    let mut text = Metrics;
    render_form(&mut form, &mut text);

    assert!(form.focus(Some(workspace_id), true));
    let gen0 = draft.generation;
    let initial = draft.display(workspace_field);

    // 1. Non-empty preedit + empty Preedit cancel (replacement: None).
    form.event(
        &ContentEvent::Preedit {
            text: "ni".into(),
            selection: 2..2,
            clauses: std::iter::once(0..2).collect(),
            replacement: None,
        },
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    assert_eq!(draft.display(workspace_field), initial);
    assert!(!draft.dirty());
    assert_eq!(draft.generation, gen0);

    form.event(
        &ContentEvent::Preedit {
            text: String::new(),
            selection: 0..0,
            clauses: Default::default(),
            replacement: None,
        },
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    assert_eq!(draft.display(workspace_field), initial);
    assert!(!draft.dirty());
    assert_eq!(draft.generation, gen0);

    // 2. Non-empty preedit + Escape (CancelOperation).
    form.event(
        &ContentEvent::Preedit {
            text: "hao".into(),
            selection: 3..3,
            clauses: std::iter::once(0..3).collect(),
            replacement: None,
        },
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    assert_eq!(draft.display(workspace_field), initial);
    assert!(!draft.dirty());
    assert_eq!(draft.generation, gen0);

    form.event(
        &ContentEvent::TextCommand(TextEditCommand::CancelOperation),
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    assert_eq!(draft.display(workspace_field), initial);
    assert!(!draft.dirty());
    assert_eq!(draft.generation, gen0);

    // 3. Preedit + Commit bumps draft.generation by exactly 1.
    form.event(
        &ContentEvent::Preedit {
            text: "zhong".into(),
            selection: 5..5,
            clauses: std::iter::once(0..5).collect(),
            replacement: None,
        },
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    assert_eq!(draft.generation, gen0);
    form.event(
        &ContentEvent::Commit {
            text: "中".into(),
            replacement: None,
        },
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    assert!(draft.dirty());
    assert_eq!(draft.display(workspace_field), format!("中{initial}"));
    assert_eq!(draft.generation, gen0 + 1);
}

#[test]
fn late_receipt_preserves_newer_plain_text_input_across_pointer_move() {
    let schema = layout_schema();
    let font_size_field = &schema.settings[3];
    assert_eq!(font_size_field.label, "字号");
    let font_size_id = ComponentId(103);

    let path = temp_settings_path("461-late-receipt");
    let provider = FileProvider::open(path.clone(), schema.namespace.clone()).unwrap();
    let mut draft = Draft::new(Snapshot::default());
    let mut form = SettingsForm::new_autosave(&schema, &draft).unwrap();
    let mut text = Metrics;
    render_form(&mut form, &mut text);

    commit_field_text(
        &mut form,
        &mut text,
        &schema,
        &mut draft,
        font_size_id,
        "015",
    );
    let sub1 = draft.submit(&schema, "sub1".into()).unwrap();
    let saved1 = provider.commit(&sub1).unwrap();

    // Newer input arrives before sub1's receipt is accepted.
    commit_field_text(
        &mut form,
        &mut text,
        &schema,
        &mut draft,
        font_size_id,
        "16",
    );
    assert_eq!(draft.display(font_size_field), "16");

    draft.accept(&schema, &sub1, saved1).unwrap();
    assert!(draft.dirty());
    assert_eq!(draft.display(font_size_field), "16");

    form.event(
        &ContentEvent::PointerMove(Point::new(12., 12.)),
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    let _ = form.collect(&schema, &mut draft);
    assert!(draft.dirty());
    assert_eq!(draft.display(font_size_field), "16");

    let sub2 = draft.submit(&schema, "sub2".into()).unwrap();
    let saved2 = provider.commit(&sub2).unwrap();
    draft.accept(&schema, &sub2, saved2).unwrap();
    assert!(!draft.dirty());
    let loaded = provider.load().unwrap();
    assert_eq!(loaded.revision, 2);
    assert_eq!(
        loaded.overrides["reading"]["font_size"].as_integer(),
        Some(16)
    );

    form.event(
        &ContentEvent::PointerMove(Point::new(14., 14.)),
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    let _ = form.collect(&schema, &mut draft);
    assert!(!draft.dirty());
    assert_eq!(provider.load().unwrap().revision, 2);

    drop(provider);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
