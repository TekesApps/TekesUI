#![cfg(target_os = "macos")]
#[path = "support/coretext.rs"]
mod coretext;

use tekes_ui_controls::collections_view::{
    ChartView, CodeBlockView, DiffViewRuntime, PassiveCollectionView,
};
use tekes_ui_controls::composition::{
    AccessibilityAction, ChartContent, ChartContentError, Component, ComponentId, Content,
    ContentActionKind, ContentEvent, ContentHost, ContentRole, ListContent, RichContent,
    RichDocument, ScrollContent, SelectableListContent,
};
use tekes_ui_controls::extended::{CodeBlock, DiffKind, DiffView};
use tekes_ui_controls::{BarChart, ChartDatum, ControlKey, ScrollArea, TextEditCommand};
use tekes_ui_macos_bridge::content_accessibility as bridge;
use tekes_ui_platform_macos::AccessibilityRole;
use tekes_ui_scene::{Point, Rect, Scene};
use tekes_ui_tokens::{Palette, Theme};

fn render_host(host: &mut ContentHost, text: &mut coretext::Text, frame: Rect) {
    host.render(
        &mut Scene::new(),
        text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
}

#[test]
fn chart_content_semantics_reports_role_label_selection_and_focus_states() {
    let empty_chart = ChartContent::try_new("Empty Series", vec![]).unwrap();
    let empty_sem = empty_chart.semantics();
    assert_eq!(empty_sem.role, ContentRole::Group);
    assert_eq!(empty_sem.name, "Empty Series");
    assert_eq!(empty_sem.value, None);

    assert_eq!(
        ChartContent::try_new("Bad", vec![ChartDatum::new("X", f64::NAN)]).unwrap_err(),
        ChartContentError::NonFiniteValue { index: 0 }
    );

    let data = vec![
        ChartDatum::new("", 4.0),
        ChartDatum::new("Q1", 12.0),
        ChartDatum::new("Q2", 24.0),
    ];
    let mut chart = ChartContent::try_new("Quarterly", data.clone()).unwrap();
    assert_eq!(chart.selected_index(), Some(0));
    let initial_sem = chart.semantics();
    assert_eq!(initial_sem.role, ContentRole::Group);
    assert_eq!(initial_sem.name, "Quarterly");
    assert_eq!(initial_sem.value.as_deref(), Some("4"));
    assert_eq!(
        chart.update_data(vec![ChartDatum::new("Bad", f64::INFINITY)]),
        Err(ChartContentError::NonFiniteValue { index: 0 })
    );

    const CHART_ID: ComponentId = ComponentId(9501);
    let mut host = ContentHost::new(Content::new(CHART_ID, chart)).unwrap();
    let mut text = coretext::Text::new(1.0);
    let frame = Rect::new(16.0, 16.0, 320.0, 240.0);
    render_host(&mut host, &mut text, frame);

    let sem_node = |h: &ContentHost| {
        h.semantics()
            .into_iter()
            .find(|node| node.id == CHART_ID)
            .unwrap()
    };
    let ax_node = |h: &ContentHost| {
        let key = bridge::content_key(h, CHART_ID, None).unwrap();
        bridge::content_nodes(h)
            .into_iter()
            .find(|node| node.key == key)
            .unwrap()
    };

    let before = sem_node(&host);
    assert!(!before.focused);
    assert_eq!(before.semantics.role, ContentRole::Group);
    assert_eq!(before.semantics.name, "Quarterly");
    assert_eq!(before.semantics.value.as_deref(), Some("4"));
    let ax_before = ax_node(&host);
    assert_eq!(ax_before.role, AccessibilityRole::Group);
    assert_eq!(ax_before.label, "Quarterly");
    assert_eq!(ax_before.value.as_deref(), Some("4"));
    assert!(!ax_before.focused);

    assert!(host.focus(Some(CHART_ID), true));
    assert!(sem_node(&host).focused);
    assert!(ax_node(&host).focused);

    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Right,
            down: true,
        })
        .consumed
    );
    assert_eq!(
        host.get(CHART_ID)
            .unwrap()
            .component::<ChartContent>()
            .unwrap()
            .selected_index(),
        Some(1)
    );
    let after_key = sem_node(&host);
    assert!(after_key.focused);
    assert_eq!(after_key.semantics.value.as_deref(), Some("Q1: 12"));
    let ax_after_key = ax_node(&host);
    assert!(ax_after_key.focused);
    assert_eq!(ax_after_key.value.as_deref(), Some("Q1: 12"));

    let mut ref_model = BarChart::new(data);
    let mut ref_view = ChartView::new();
    ref_view.arrange_owner(&mut text, &mut ref_model, frame, Some(frame));
    let bar2 = ref_view.layout().geometry.bars[2].rect.center();
    assert!(host.event(&ContentEvent::PointerDown(bar2)).consumed);
    host.event(&ContentEvent::PointerUp(bar2));

    let after_click = sem_node(&host);
    assert_eq!(after_click.semantics.value.as_deref(), Some("Q2: 24"));
    assert_eq!(ax_node(&host).value.as_deref(), Some("Q2: 24"));

    host.focus(None, false);
    assert!(!sem_node(&host).focused);
    assert!(!ax_node(&host).focused);
    assert_eq!(sem_node(&host).semantics.value.as_deref(), Some("Q2: 24"));
}

#[test]
fn code_block_and_diff_view_collections_and_rich_content_interactive_transitions() {
    let mut text = coretext::Text::new(1.0);
    text.services = true;
    let palette = Palette::from(Theme::LIGHT);

    // 1. CodeBlockView: max-width reflow, line hit-rects, scroll-clip visibility, and cancel.
    let code_model = CodeBlock {
        language: "rust".into(),
        source: (0..10)
            .map(|i| {
                format!(
                    "let line_{i} = \"segment {i} with enough tokens to wrap under narrow width\";"
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
    };
    let mut code_view = CodeBlockView::new();
    let code_frame = Rect::new(0.0, 0.0, 420.0, 400.0);
    let wide = code_view.render(
        &mut Scene::new(),
        &mut text,
        &code_model,
        code_frame,
        Some(Rect::new(0.0, 0.0, 420.0, 70.0)),
        palette,
        1.0,
    );
    assert_eq!(wide.blocks.len(), 10);
    assert!(wide.blocks[0].visible.is_some());
    assert!(wide.blocks[9].visible.is_none());

    let line1_pt = wide.blocks[1].frame.center();
    let hit_id = wide
        .blocks
        .iter()
        .find(|b| b.frame.contains(line1_pt))
        .map(|b| b.id);
    assert_eq!(hit_id, Some(1));

    let shifted = code_view.render(
        &mut Scene::new(),
        &mut text,
        &code_model,
        Rect::new(0.0, -110.0, 420.0, 400.0),
        Some(Rect::new(0.0, 0.0, 420.0, 70.0)),
        palette,
        1.0,
    );
    assert!(shifted.blocks[0].visible.is_none());
    assert!(shifted.blocks[5..].iter().any(|b| b.visible.is_some()));

    code_view.set_max_width(Some(140.0));
    let narrow = code_view.render(
        &mut Scene::new(),
        &mut text,
        &code_model,
        code_frame,
        None,
        palette,
        1.0,
    );
    assert!(narrow.content_height > wide.content_height);
    let snapshot_before_cancel = code_view.layout().clone();
    code_view.cancel();
    assert_eq!(code_view.layout(), &snapshot_before_cancel);

    // 2. DiffViewRuntime: line hit-rects, max-width reflow, scroll-clip transitions, and cancel.
    let diff_model = DiffView::between(
        "line 0\nold line 1 with extra words for wrapping\nline 2\nline 3\nline 4\nline 5",
        "line 0\nnew line 1 with extra words for wrapping\nline 2\nline 3\nline 4\nline 5\nadded 6",
    );
    assert!(diff_model.lines.iter().any(|l| l.kind == DiffKind::Removed));
    assert!(diff_model.lines.iter().any(|l| l.kind == DiffKind::Added));

    let mut diff_view = DiffViewRuntime::new();
    let diff_frame = Rect::new(0.0, 0.0, 420.0, 320.0);
    let diff_top = diff_view.render(
        &mut Scene::new(),
        &mut text,
        &diff_model,
        diff_frame,
        Some(Rect::new(0.0, 0.0, 420.0, 56.0)),
        palette,
        1.0,
    );
    assert!(diff_top.blocks[0].visible.is_some());
    assert!(diff_top.blocks.last().unwrap().visible.is_none());

    let removed_idx = diff_model
        .lines
        .iter()
        .position(|l| l.kind == DiffKind::Removed)
        .unwrap();
    let removed_pt = diff_top.blocks[removed_idx].frame.center();
    let hit_diff_id = diff_top
        .blocks
        .iter()
        .find(|b| b.frame.contains(removed_pt))
        .map(|b| b.id);
    assert_eq!(hit_diff_id, Some(removed_idx));

    let last_y = diff_top.blocks.last().unwrap().frame.min_y();
    let diff_scrolled = diff_view.render(
        &mut Scene::new(),
        &mut text,
        &diff_model,
        Rect::new(0.0, -last_y, 420.0, 320.0),
        Some(Rect::new(0.0, 0.0, 420.0, 56.0)),
        palette,
        1.0,
    );
    assert!(diff_scrolled.blocks[0].visible.is_none());
    assert!(diff_scrolled.blocks.last().unwrap().visible.is_some());

    diff_view.set_max_width(Some(120.0));
    let diff_narrow = diff_view.render(
        &mut Scene::new(),
        &mut text,
        &diff_model,
        diff_frame,
        None,
        palette,
        1.0,
    );
    assert!(diff_narrow.content_height > diff_top.content_height);
    let diff_snapshot = diff_view.layout().clone();
    diff_view.cancel();
    assert_eq!(diff_view.layout(), &diff_snapshot);

    // 3. Interactive selection, keyboard extension, AX range geometry, and scroll on
    //    RichContent::from_code & RichContent::from_diff inside ScrollContent.
    const SCROLL_ID: ComponentId = ComponentId(9510);
    const CODE_ID: ComponentId = ComponentId(9511);
    const DIFF_ID: ComponentId = ComponentId(9512);

    let mut code_host = ContentHost::new(Content::new(
        SCROLL_ID,
        ScrollContent::new(
            ScrollArea::default(),
            Content::new(
                CODE_ID,
                RichContent::new("code-1", 1, RichDocument::from_code(&code_model)).unwrap(),
            ),
        ),
    ))
    .unwrap();
    let viewport = Rect::new(0.0, 0.0, 320.0, 110.0);
    render_host(&mut code_host, &mut text, viewport);

    let (from, to) = {
        let surface = code_host.text_surface(CODE_ID).unwrap();
        let paragraph = surface.paragraph().unwrap();
        let origin = surface.origin();
        let first = &paragraph.lines[0];
        let target = &paragraph.lines[3.min(paragraph.lines.len() - 1)];
        (
            Point::new(
                origin.x + 2.0,
                origin.y + first.top as f32 + first.height as f32 * 0.5,
            ),
            Point::new(
                origin.x + (target.width as f32).max(16.0),
                origin.y + target.top as f32 + target.height as f32 * 0.5,
            ),
        )
    };
    assert!(
        code_host
            .event(&ContentEvent::PointerDown(from))
            .capture_pointer
    );
    code_host.event(&ContentEvent::PointerMove(to));
    code_host.event(&ContentEvent::PointerUp(to));
    assert_eq!(code_host.focused(), Some(CODE_ID));
    let dragged = code_host
        .text_surface(CODE_ID)
        .unwrap()
        .input()
        .selected_text()
        .to_owned();
    assert!(
        dragged.contains('\n'),
        "dragged code selection spans lines: {dragged:?}"
    );

    code_host.event(&ContentEvent::TextCommand(
        TextEditCommand::MoveToBeginningOfDocument,
    ));
    code_host.event(&ContentEvent::TextCommand(
        TextEditCommand::MoveDownAndModifySelection,
    ));
    let kb_selected = code_host.text_surface(CODE_ID).unwrap().input().selection();
    assert!(kb_selected.end > kb_selected.start);

    let scroll_resp = code_host.event(&ContentEvent::Scroll {
        position: Point::new(40.0, 40.0),
        delta: Point::new(0.0, 40.0),
        precise: true,
        begin: true,
        end: true,
        momentum: false,
        time: 1.0,
    });
    assert!(scroll_resp.consumed);
    let offset_y = code_host
        .get(SCROLL_ID)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .scroll()
        .offset
        .y;
    assert!(offset_y > 0.0);

    let mut diff_host = ContentHost::new(Content::new(
        DIFF_ID,
        RichContent::new("diff-1", 1, RichDocument::from_diff(&diff_model)).unwrap(),
    ))
    .unwrap();
    render_host(&mut diff_host, &mut text, Rect::new(0.0, 0.0, 340.0, 220.0));
    let target_range = 0..12;
    assert!(
        diff_host
            .accessibility_action(
                DIFF_ID,
                None,
                AccessibilityAction::SetSelection(target_range.clone())
            )
            .consumed
    );
    assert_eq!(
        diff_host.text_surface(DIFF_ID).unwrap().input().selection(),
        target_range
    );
    let diff_key = bridge::content_key(&diff_host, DIFF_ID, None).unwrap();
    let layouts = bridge::content_text_layouts(&diff_host);
    let (_, _, rect_size) = layouts
        .get(&diff_key)
        .unwrap()
        .state
        .first_rect_for_range(0..6)
        .expect("diff AX text range rect");
    assert!(rect_size.width > 0.0);
}

#[test]
fn legacy_selectable_list_keyboard_navigation_and_ax_focused_parity() {
    const ROOT: ComponentId = ComponentId(9520);
    const ITEMS: ComponentId = ComponentId(9521);
    const LIST: ComponentId = ComponentId(9522);

    let list = SelectableListContent::new(
        "Legacy Items",
        vec!["Alpha".into(), "Beta".into(), "Gamma".into()],
    );
    let mut host = ContentHost::new(Content::new(
        ROOT,
        ListContent::scrollable("Container", ITEMS, vec![Content::new(LIST, list)]),
    ))
    .unwrap();
    host.set_action_events(true);
    let mut text = coretext::Text::new(1.0);
    render_host(&mut host, &mut text, Rect::new(0.0, 0.0, 360.0, 420.0));

    let assert_row_parity =
        |h: &ContentHost, expected_focused: Option<usize>, expected_selected: Option<usize>| {
            let sem = h
                .semantics()
                .into_iter()
                .find(|node| node.id == LIST)
                .unwrap();
            assert_eq!(sem.semantics.role, ContentRole::List);
            assert_eq!(sem.semantics.name, "Legacy Items");
            assert_eq!(sem.parts.len(), 3);

            let ax_nodes = bridge::content_nodes(h);
            let list_key = bridge::content_key(h, LIST, None).unwrap();
            let list_ax = ax_nodes.iter().find(|n| n.key == list_key).unwrap();
            assert_eq!(list_ax.role, AccessibilityRole::List);
            assert!(
                !list_ax.focused,
                "owner List AX focus transfers to the focused ListItem part"
            );

            for idx in 0..3 {
                let part = sem.parts.iter().find(|p| p.index == idx).unwrap();
                let is_focused = expected_focused == Some(idx);
                let is_selected = expected_selected == Some(idx);
                assert_eq!(
                    part.focused, is_focused,
                    "SemanticPart.focused mismatch at row {idx}"
                );
                assert_eq!(part.semantics.selected, is_selected);

                let row_key = bridge::content_key(h, LIST, Some(idx)).unwrap();
                let row_ax = ax_nodes
                    .iter()
                    .find(|n| n.key == row_key)
                    .expect("AX ListItem node");
                assert_eq!(row_ax.role, AccessibilityRole::ListItem);
                assert_eq!(
                    row_ax.focused, is_focused,
                    "AX node.focused mismatch at row {idx}"
                );
                assert_eq!(row_ax.selected, is_selected);
            }

            let selected_in_model = h
                .get(LIST)
                .unwrap()
                .component::<SelectableListContent>()
                .unwrap()
                .model
                .selected;
            assert_eq!(selected_in_model, expected_selected);
        };

    assert_row_parity(&host, None, None);

    assert!(host.focus(Some(LIST), true));
    assert_row_parity(&host, Some(0), None);

    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Down,
            down: true,
        })
        .consumed
    );
    assert_row_parity(&host, Some(1), Some(1));

    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::End,
            down: true,
        })
        .consumed
    );
    assert_row_parity(&host, Some(2), Some(2));

    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Up,
            down: true,
        })
        .consumed
    );
    assert_row_parity(&host, Some(1), Some(1));

    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Home,
            down: true,
        })
        .consumed
    );
    assert_row_parity(&host, Some(0), Some(0));

    let _ = host.drain_action_records();
    assert!(
        host.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        })
        .activated
    );
    let actions = host.drain_action_records();
    assert!(actions.iter().any(|record| {
        record.action.target == LIST && record.action.kind == ContentActionKind::Activate
    }));
    assert_row_parity(&host, Some(0), Some(0));

    host.focus(None, false);
    assert_row_parity(&host, None, Some(0));
}
