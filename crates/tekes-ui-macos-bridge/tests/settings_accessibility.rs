#![cfg(target_os = "macos")]

use std::collections::HashMap;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, TextSurfaceHost, TextSurfacePresentation,
    TextSurfaceTextRenderer,
    composition::{
        ComponentId, Content, ContentHost, GroupedFormRowContent, MenuContent, MenuEntry,
        StackContent, SwitchContent, TextContent, TextFieldContent,
    },
};
use tekes_ui_macos_bridge::content_accessibility::{
    ContentAccessibilitySnapshot, content_action, content_key,
};
use tekes_ui_platform_macos::{AccessibilityAction as NativeAction, AccessibilityRole};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::{Rgba, Theme, proposal};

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

    fn count_drawn(&self) -> HashMap<&str, usize> {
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

fn render(host: &mut ContentHost, text: &mut RecordingText) {
    let frame = Rect::new(0., 0., 640., 400.);
    host.render(&mut Scene::new(), text, frame, frame, Theme::LIGHT.into())
        .unwrap();
}

#[test]
fn settings_controls_publish_accessible_names_and_values_without_duplicate_visible_labels() {
    let switch_id = ComponentId(10);
    let menu_id = ComponentId(11);
    let text_id = ComponentId(12);

    let switch = SwitchContent::new("", true).with_accessible_name("默认展开推理过程");
    let mut menu = MenuContent::new("跟随系统", vec![]);
    menu.set_trigger_accessible_name(Some("外观".into()));
    menu.set_semantic_value(Some("跟随系统".into()));
    menu.set_entries(vec![
        MenuEntry::item("system", "跟随系统"),
        MenuEntry::item("light", "浅色"),
        MenuEntry::item("dark", "深色"),
    ])
    .unwrap();
    let field = TextFieldContent::new("默认实例 ID", "default")
        .with_show_metadata(false)
        .with_surface_presentation(TextSurfacePresentation::Content);

    let root = Content::new(
        ComponentId(1),
        StackContent::vertical(
            0.,
            vec![
                Content::new(
                    ComponentId(2),
                    GroupedFormRowContent::new(
                        "默认展开推理过程",
                        Content::new(ComponentId(3), TextContent::new("默认展开推理过程")),
                        Content::new(switch_id, switch),
                    )
                    .in_group(true, false),
                ),
                Content::new(
                    ComponentId(4),
                    GroupedFormRowContent::new(
                        "外观",
                        Content::new(ComponentId(5), TextContent::new("外观")),
                        Content::new(menu_id, menu),
                    )
                    .in_group(false, false),
                ),
                Content::new(
                    ComponentId(6),
                    GroupedFormRowContent::new(
                        "默认实例 ID",
                        Content::new(ComponentId(7), TextContent::new("默认实例 ID")),
                        Content::new(text_id, field),
                    )
                    .in_group(false, true),
                ),
            ],
        ),
    );
    let mut host = ContentHost::new(root).unwrap();
    let mut text = RecordingText::default();
    render(&mut host, &mut text);

    let counts = text.count_drawn();
    for label in ["默认展开推理过程", "外观", "默认实例 ID"] {
        assert_eq!(
            counts.get(label).copied(),
            Some(1),
            "label {label} drawn once"
        );
    }

    let snapshot = ContentAccessibilitySnapshot::from_host(&host).unwrap();
    let switch_key = content_key(&host, switch_id, None).unwrap();
    let menu_key = content_key(&host, menu_id, None).unwrap();
    let text_key = content_key(&host, text_id, None).unwrap();

    let switch_node = snapshot
        .nodes()
        .iter()
        .find(|n| n.key == switch_key)
        .unwrap();
    assert_eq!(switch_node.role, AccessibilityRole::Switch);
    assert_eq!(switch_node.label, "默认展开推理过程");
    assert!(switch_node.selected);

    let menu_node = snapshot.nodes().iter().find(|n| n.key == menu_key).unwrap();
    assert_eq!(menu_node.role, AccessibilityRole::MenuButton);
    assert_eq!(menu_node.label, "外观");
    assert_eq!(menu_node.value.as_deref(), Some("跟随系统"));

    let text_node = snapshot.nodes().iter().find(|n| n.key == text_key).unwrap();
    assert_eq!(text_node.role, AccessibilityRole::TextField);
    assert_eq!(text_node.label, "默认实例 ID");
    assert_eq!(text_node.value.as_deref(), Some("default"));

    // Selecting a menu item updates semantics immediately; replacing semantic_value overrides it.
    assert!(content_action(&mut host, menu_key, NativeAction::Press).consumed);
    render(&mut host, &mut text);
    let dark_key = snapshot_find_item(&host, menu_id, "深色");
    assert!(content_action(&mut host, dark_key, NativeAction::Press).activated);
    render(&mut host, &mut text);
    let after_select = ContentAccessibilitySnapshot::from_host(&host).unwrap();
    let menu_node = after_select
        .nodes()
        .iter()
        .find(|n| n.key == menu_key)
        .unwrap();
    assert_eq!(menu_node.label, "外观");
    assert_eq!(menu_node.value.as_deref(), Some("深色"));

    let menu = host
        .get_mut(menu_id)
        .unwrap()
        .component_mut::<MenuContent>()
        .unwrap();
    menu.close();
    menu.set_selected(None);
    menu.set_trigger_label("浅色");
    menu.set_semantic_value(Some("浅色".into()));
    render(&mut host, &mut text);
    let after_replace = ContentAccessibilitySnapshot::from_host(&host).unwrap();
    let menu_node = after_replace
        .nodes()
        .iter()
        .find(|n| n.key == menu_key)
        .unwrap();
    assert_eq!(menu_node.label, "外观");
    assert_eq!(menu_node.value.as_deref(), Some("浅色"));
}

fn snapshot_find_item(
    host: &ContentHost,
    menu_id: ComponentId,
    label: &str,
) -> tekes_ui_platform_macos::AccessibilityKey {
    let snapshot = ContentAccessibilitySnapshot::from_host(host).unwrap();
    snapshot
        .nodes()
        .iter()
        .find(|node| {
            node.key.component == content_key(host, menu_id, None).unwrap().component
                && node.key.part.is_some()
                && node.role == AccessibilityRole::MenuItem
                && node.label == label
        })
        .unwrap()
        .key
}
