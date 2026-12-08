#![cfg(target_os = "macos")]

use std::collections::HashMap;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, TextSurfaceHost, TextSurfaceTextRenderer,
    composition::{ComponentId, ContentEvent, MenuContent},
};
use tekes_ui_macos_bridge::content_accessibility::{ContentAccessibilitySnapshot, content_key};
use tekes_ui_platform_macos::AccessibilityRole;
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_settings::{Draft, Schema, SettingsForm, Snapshot};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

const TEKES_CHINESE_SCHEMA: &str = r#"
schema_version = 1
namespace = "tekes.settings"
provider = "tekes.settings"

[[pages]]
id = "general"
label = "通用"

[[groups]]
id = "general"
page = "general"
label = "基本设置"

[[groups.items]]
id = "preferences"
label = "偏好设置"

[[groups.items.fields]]
id = "appearance"
path = ["general", "appearance"]
label = "外观"
description = "应用到所有 App 窗口。"
type = "enum"
default = "system"
options = [
  { value = "system", label = "跟随系统" },
  { value = "light", label = "浅色" },
  { value = "dark", label = "深色" },
]

[[groups.items.fields]]
id = "text-size"
path = ["general", "text_size_percent"]
label = "文字大小"
description = "文字缩放百分比，可直接输入；每次增减 10%。"
type = "integer"
default = 100
min = 50
max = 300
step = 10
suffix = "%"

[[groups.items.fields]]
id = "expand-reasoning"
path = ["general", "expand_reasoning"]
label = "默认展开推理过程"
description = "开启后默认展开推理细节。"
type = "boolean"
default = false

[[groups.items.fields]]
id = "diff-context-lines"
path = ["general", "diff_context_lines"]
label = "Diff 上下文行数"
description = "代码变更展示的上下文行数。"
type = "integer"
default = 3
min = 0
max = 20

[[groups.items.fields]]
id = "default-instance-id"
path = ["general", "default_instance_id"]
label = "默认实例 ID"
description = "默认连接的实例标识。"
type = "string"
default = "default"

[[groups.items.fields]]
id = "kernel-bin-dir"
path = ["general", "kernel_bin_dir"]
label = "Kernel 二进制目录（可选覆盖）"
description = "留空则使用内置路径。"
type = "string"
default = ""

[[groups.items.fields]]
id = "show-adapter-status"
path = ["general", "show_adapter_status"]
label = "在状态摘要显示 Pi / DSH 适配状态"
description = "在状态摘要中展示适配器健康状态。"
type = "boolean"
default = true
"#;

#[derive(Default)]
struct RecordingText {
    drawn: Vec<String>,
    shaped_labels: Vec<(std::rc::Rc<tekes_ui_text::LabelLayout>, String)>,
    shaped_surfaces: Vec<(std::rc::Rc<tekes_ui_text::Paragraph>, String)>,
}

impl RecordingText {
    fn shape_paragraph(
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> tekes_ui_text::Paragraph {
        let char_w = 8.;
        let line_h = f64::from(role.style().line_height);
        let natural = text.chars().count() as f32 * char_w;
        let max_w = width.filter(|w| w.is_finite()).unwrap_or(f32::MAX);
        let para_w = f64::from(natural.min(max_w));
        let u16_len = text.encode_utf16().count();
        let line = tekes_ui_text::Line {
            index: 0,
            utf16: 0..u16_len,
            bytes: 0..text.len(),
            ascent: line_h * 0.8,
            descent: line_h * 0.2,
            leading: 0.,
            height: line_h,
            top: 0.,
            baseline_y: line_h * 0.8,
            width: para_w,
            width_trimmed: para_w,
            runs: vec![],
            carets: (0..=u16_len)
                .map(|i| (i, i as f64 * f64::from(char_w)))
                .collect(),
            graphemes: vec![],
            has_newline: false,
        };
        tekes_ui_text::Paragraph {
            lines: vec![line],
            height: line_h,
            width: para_w,
            default_line_height: line_h,
            fonts: vec![],
            utf16_len: u16_len,
        }
    }

    fn label_counts(&self) -> HashMap<&str, usize> {
        let mut counts = HashMap::new();
        for text in &self.drawn {
            *counts.entry(text.as_str()).or_insert(0) += 1;
        }
        counts
    }
}

impl TextSurfaceTextRenderer for RecordingText {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        paragraph: &tekes_ui_text::Paragraph,
        _: Point,
        _: Rgba,
        _: Rect,
    ) {
        if let Some((_, text)) = self
            .shaped_labels
            .iter()
            .find(|(layout, _)| std::ptr::eq(paragraph, layout.paragraph()))
        {
            self.drawn.push(text.clone());
        } else if let Some((_, text)) = self
            .shaped_surfaces
            .iter()
            .find(|(p, _)| std::ptr::eq(paragraph, p.as_ref()))
        {
            self.drawn.push(text.clone());
        }
    }
}

impl TextSurfaceHost for RecordingText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> std::rc::Rc<tekes_ui_text::Paragraph> {
        let p = std::rc::Rc::new(Self::shape_paragraph(text, role, width));
        self.shaped_surfaces.push((p.clone(), text.to_owned()));
        p
    }

    fn shape_label(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: f32,
        _: tekes_ui_text::LabelOptions,
    ) -> Option<std::rc::Rc<tekes_ui_text::LabelLayout>> {
        let paragraph = Self::shape_paragraph(text, role, Some(width));
        let layout = std::rc::Rc::new(tekes_ui_text::LabelLayout::new(
            text,
            paragraph,
            f64::from(width),
            0.,
            vec![],
        ));
        self.shaped_labels.push((layout.clone(), text.to_owned()));
        Some(layout)
    }
}

impl ButtonTextRenderer for RecordingText {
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
        text: &str,
        _: proposal::TextRole,
        _: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
        self.drawn.push(text.to_owned());
    }
}

#[test]
fn settings_form_seven_field_chinese_schema_accessibility_and_single_labels() {
    let full = Schema::parse(TEKES_CHINESE_SCHEMA).unwrap();
    let schema = full.for_item("general/preferences").unwrap();
    assert_eq!(schema.settings.len(), 7);

    let mut draft = Draft::new(Snapshot::default());
    let mut form = SettingsForm::new_autosave(&schema, &draft).unwrap();
    let mut text = RecordingText::default();
    let frame = Rect::new(0., 0., 800., 900.);
    form.render(
        &mut Scene::new(),
        &mut text,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();

    // Every field label must be drawn exactly once (no duplicate visible labels).
    let counts = text.label_counts();
    for field in &schema.settings {
        assert_eq!(
            counts.get(field.label.as_str()).copied(),
            Some(1),
            "field label {:?} must be drawn exactly once; drawn={:?}",
            field.label,
            text.drawn
        );
    }

    let snapshot = ContentAccessibilitySnapshot::from_host(form.host()).unwrap();
    let expected = [
        (
            "外观",
            AccessibilityRole::MenuButton,
            false,
            Some("跟随系统"),
        ),
        (
            "文字大小",
            AccessibilityRole::TextField,
            false,
            Some("100%"),
        ),
        ("默认展开推理过程", AccessibilityRole::Switch, false, None),
        (
            "Diff 上下文行数",
            AccessibilityRole::TextField,
            false,
            Some("3"),
        ),
        (
            "默认实例 ID",
            AccessibilityRole::TextField,
            false,
            Some("default"),
        ),
        (
            "Kernel 二进制目录（可选覆盖）",
            AccessibilityRole::TextField,
            false,
            Some(""),
        ),
        (
            "在状态摘要显示 Pi / DSH 适配状态",
            AccessibilityRole::Switch,
            true,
            None,
        ),
    ];

    for (idx, (label, role, selected, value)) in expected.iter().enumerate() {
        let key = content_key(form.host(), ComponentId(100 + idx as u64), None).unwrap();
        let node = snapshot
            .nodes()
            .iter()
            .find(|n| n.key == key)
            .expect("actionable control node present");
        assert_eq!(node.label, *label, "node {idx} label mismatch");
        assert_eq!(node.role, *role, "node {idx} ({label}) role mismatch");
        assert_eq!(
            node.selected, *selected,
            "node {idx} ({label}) selected mismatch"
        );
        assert_eq!(
            node.value.as_deref(),
            *value,
            "node {idx} ({label}) value mismatch"
        );
    }

    // Switch "外观" to "深色" via menu selection.
    let appearance_key = content_key(form.host(), ComponentId(100), None).unwrap();
    let trigger_center = form.host().get(ComponentId(100)).unwrap().frame().center();
    form.event(
        &ContentEvent::PointerDown(trigger_center),
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    form.event(
        &ContentEvent::PointerUp(trigger_center),
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    form.render(
        &mut Scene::new(),
        &mut text,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    let dark_center = form
        .host()
        .get(ComponentId(100))
        .unwrap()
        .component::<MenuContent>()
        .unwrap()
        .popup_layout()
        .unwrap()
        .items[2]
        .frame
        .center();
    form.event(
        &ContentEvent::PointerDown(dark_center),
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    form.event(
        &ContentEvent::PointerUp(dark_center),
        &mut text,
        &schema,
        &mut draft,
    )
    .unwrap();
    assert_eq!(draft.display(&schema.settings[0]), "dark");

    form.render(
        &mut Scene::new(),
        &mut text,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    let after_select = ContentAccessibilitySnapshot::from_host(form.host()).unwrap();
    let appearance_node = after_select
        .nodes()
        .iter()
        .find(|n| n.key == appearance_key)
        .unwrap();
    assert_eq!(appearance_node.label, "外观");
    assert_eq!(appearance_node.value.as_deref(), Some("深色"));

    // replace_values to "浅色" ("light").
    draft.edit(&schema.settings[0], "light".into());
    form.replace_values(&schema, &draft);
    form.render(
        &mut Scene::new(),
        &mut text,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    let after_replace = ContentAccessibilitySnapshot::from_host(form.host()).unwrap();
    let appearance_node = after_replace
        .nodes()
        .iter()
        .find(|n| n.key == appearance_key)
        .unwrap();
    assert_eq!(appearance_node.label, "外观");
    assert_eq!(appearance_node.value.as_deref(), Some("浅色"));
}
