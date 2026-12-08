use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, composition::*, extended::*,
    layout_view::IconRenderer,
};
use tekes_ui_scene::{ImageId, Rect, Scene, Size};
use tekes_ui_tokens::{Rgba, Theme, proposal};

#[derive(Default)]
struct Icons;
impl IconRenderer for Icons {
    fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
    fn prepare_icon(
        &mut self,
        _: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        Ok(IconImage::new(ImageId(1), Rc::new(())))
    }
}

#[derive(Default)]
struct Text {
    icons: Icons,
}
impl ButtonTextRenderer for Text {
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(&mut self.icons)
    }
    fn measure(&mut self, s: &str, _: proposal::TextRole, w: f32) -> Size {
        Size::new((s.len() as f32 * 8.).min(w), 20.)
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

fn render(host: &mut ContentHost) {
    let frame = Rect::new(0., 0., 320., 300.);
    host.render(
        &mut Scene::new(),
        &mut Text::default(),
        frame,
        frame,
        Theme::LIGHT.into(),
    )
    .unwrap();
}

fn send_key(host: &mut ContentHost, key: ControlKey) -> ContentResponse {
    host.event(&ContentEvent::Key { key, down: true })
}

fn list_snapshot(keys: &[u64]) -> KeyedListSnapshot {
    KeyedListSnapshot {
        dataset: ListDatasetKey(1),
        items: keys
            .iter()
            .map(|&k| KeyedListItem {
                key: ListItemKey(k),
                name: format!("row{k}"),
            })
            .collect(),
        display_items: keys.iter().copied().map(ListItemKey).collect(),
    }
}

fn list_displays(s: &KeyedListSnapshot) -> Vec<ListRowDisplay> {
    s.items
        .iter()
        .map(|r| ListRowDisplay {
            key: r.key,
            row_id: ComponentId(100 + r.key.0),
            display: ListDisplayUpdate::Keep,
        })
        .collect()
}

fn list_budget() -> ListBudget {
    ListBudget {
        max_items: 100,
        max_display_items: 100,
        max_utf8_bytes: 1_000_000,
        max_staging_units: 100_000,
    }
}

fn build_list_host(keys: &[u64]) -> ContentHost {
    let s = list_snapshot(keys);
    let list =
        SelectableListContent::keyed("List", &s, &mut list_displays(&s), list_budget()).unwrap();
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        ListContent::new(
            "root",
            vec![
                Content::new(ComponentId(10), list),
                Content::new(ComponentId(20), Button::new("Next")),
            ],
        ),
    ))
    .unwrap();
    render(&mut host);
    host.set_action_events(true);
    host
}

fn list_parts(host: &ContentHost) -> Vec<SemanticPart> {
    host.semantics()
        .into_iter()
        .find(|n| n.id == ComponentId(10))
        .unwrap()
        .parts
}

fn tree_nodes(keys: &[u64]) -> Vec<TreeContentNode> {
    keys.iter()
        .map(|&k| TreeContentNode {
            row_id: ComponentId(1000 + k),
            node: KeyedTreeNode {
                key: TreeNodeKey(k),
                parent: None,
                label: format!("node{k}"),
                disabled: false,
                initially_expanded: false,
            },
            display: TreeDisplayUpdate::Keep,
        })
        .collect()
}

fn build_tree_host(keys: &[u64]) -> ContentHost {
    let tree = TreeContent::new("Tree", TreeDatasetKey(1), tree_nodes(keys)).unwrap();
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        ListContent::new(
            "root",
            vec![
                Content::new(ComponentId(10), tree),
                Content::new(ComponentId(20), Button::new("Next")),
            ],
        ),
    ))
    .unwrap();
    render(&mut host);
    host.set_action_events(true);
    host
}

fn tree_parts(host: &ContentHost) -> Vec<SemanticPart> {
    host.semantics()
        .into_iter()
        .find(|n| n.id == ComponentId(10))
        .unwrap()
        .parts
}

fn table_snapshot(keys: &[u64]) -> KeyedTableSnapshot {
    KeyedTableSnapshot {
        dataset: TableDatasetKey(1),
        columns: vec![KeyedTableColumn {
            key: TableColumnKey(1),
            name: "name".into(),
        }],
        rows: keys
            .iter()
            .map(|&k| KeyedTableRow {
                key: TableRowKey(k),
                name: format!("row{k}"),
                cells: vec![format!("row{k}")],
            })
            .collect(),
        display_rows: keys.iter().copied().map(TableRowKey).collect(),
    }
}

fn table_displays(s: &KeyedTableSnapshot) -> TableDisplays {
    TableDisplays {
        headers: s
            .columns
            .iter()
            .map(|c| TableHeaderDisplay {
                key: c.key,
                display: TableDisplayUpdate::Keep,
            })
            .collect(),
        rows: s
            .rows
            .iter()
            .map(|r| TableRowDisplay {
                key: r.key,
                id: ComponentId(100 + r.key.0),
                replace_wrapper: false,
                cells: s
                    .columns
                    .iter()
                    .map(|c| TableCellDisplay {
                        column: c.key,
                        display: TableDisplayUpdate::Keep,
                        accessory: TableDisplayUpdate::Keep,
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn table_budget() -> TableBudget {
    TableBudget {
        max_units: 100_000,
        max_utf8_bytes: 100_000_000,
    }
}

fn build_table_host(keys: &[u64]) -> ContentHost {
    let s = table_snapshot(keys);
    let table =
        DataTableContent::new("Table", &s, &mut table_displays(&s), table_budget()).unwrap();
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        ListContent::new(
            "root",
            vec![
                Content::new(ComponentId(10), table),
                Content::new(ComponentId(20), Button::new("Next")),
            ],
        ),
    ))
    .unwrap();
    render(&mut host);
    host.set_action_events(true);
    host
}

fn table_row_parts(host: &ContentHost) -> Vec<SemanticPart> {
    host.semantics()
        .into_iter()
        .find(|n| n.id == ComponentId(10))
        .unwrap()
        .parts
        .into_iter()
        .filter(|p| matches!(p.semantics.role, ContentRole::TableRow { .. }))
        .collect()
}

#[test]
fn issue_459_keyed_list_delete_focused_row_supports_recovery_navigation_and_reorder() {
    // 1. Delete focused row B -> Enter Ignored, Home -> A, Down -> C, Enter -> Activated(C)
    let mut host = build_list_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    assert_eq!(host.focused(), Some(ComponentId(10)));
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    let parts_before = list_parts(&host);
    assert!(parts_before[1].focused);
    let old_b_part = parts_before[1].index;
    let old_b_point = parts_before[1].frame.center();
    let old_c_point = parts_before[2].frame.center();
    host.drain_action_records();

    let s_ac = list_snapshot(&[1, 3]);
    host.replace_keyed_list(ComponentId(10), &s_ac, &mut list_displays(&s_ac), None)
        .unwrap();
    assert!(!host.event(&ContentEvent::PointerDown(old_b_point)).consumed);
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(old_b_part),
                AccessibilityAction::Press
            )
            .consumed
    );
    render(&mut host);
    assert!(host.drain_action_records().is_empty());
    assert_eq!(host.focused(), Some(ComponentId(10)));
    assert!(!host.event(&ContentEvent::PointerDown(old_c_point)).consumed);
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(old_b_part),
                AccessibilityAction::Press
            )
            .consumed
    );
    assert!(!send_key(&mut host, ControlKey::Enter).consumed);
    assert!(host.drain_action_records().is_empty());

    assert!(send_key(&mut host, ControlKey::Home).consumed);
    assert!(list_parts(&host)[0].focused);
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    assert!(list_parts(&host)[1].focused);
    host.drain_action_records();

    let enter = send_key(&mut host, ControlKey::Enter);
    assert!(enter.consumed && enter.activated);
    let records = host.drain_action_records();
    assert_eq!(records.len(), 1);
    match records[0].payload.as_ref().unwrap() {
        ContentActionPayload::ListIntent(i) => {
            assert_eq!(i.key, ListItemKey(3));
            assert_eq!(i.kind, ListIntentKind::Activated);
        }
        other => panic!("unexpected payload: {other:?}"),
    }

    // 2. Down-first after deleting focused B selects & focuses A
    let mut host = build_list_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    send_key(&mut host, ControlKey::Down);
    let s_ac = list_snapshot(&[1, 3]);
    host.replace_keyed_list(ComponentId(10), &s_ac, &mut list_displays(&s_ac), None)
        .unwrap();
    render(&mut host);
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    let p = list_parts(&host);
    assert!(p[0].focused && p[0].semantics.selected);

    // 3. Ordinary reorder keeping B preserves focus on B
    let mut host = build_list_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    send_key(&mut host, ControlKey::Down);
    host.drain_action_records();
    let s_cba = list_snapshot(&[3, 2, 1]);
    host.replace_keyed_list(ComponentId(10), &s_cba, &mut list_displays(&s_cba), None)
        .unwrap();
    render(&mut host);
    let enter = send_key(&mut host, ControlKey::Enter);
    assert!(enter.consumed && enter.activated);
    let records = host.drain_action_records();
    assert_eq!(records.len(), 1);
    match records[0].payload.as_ref().unwrap() {
        ContentActionPayload::ListIntent(i) => {
            assert_eq!(i.key, ListItemKey(2));
            assert_eq!(i.kind, ListIntentKind::Activated);
        }
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn issue_459_tree_delete_focused_row_supports_recovery_navigation_and_reorder() {
    // 1. Delete focused row B -> Enter Ignored, Home -> A, Down -> C, Enter -> Activated(C)
    let mut host = build_tree_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    assert_eq!(host.focused(), Some(ComponentId(10)));
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    let parts_before = tree_parts(&host);
    assert!(parts_before[1].focused);
    let old_b_part = parts_before[1].index;
    let old_b_point = parts_before[1].frame.center();
    let old_c_point = parts_before[2].frame.center();
    host.drain_action_records();

    host.replace_tree_nodes(ComponentId(10), TreeDatasetKey(1), tree_nodes(&[1, 3]))
        .unwrap();
    assert!(!host.event(&ContentEvent::PointerDown(old_b_point)).consumed);
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(old_b_part),
                AccessibilityAction::Press
            )
            .consumed
    );
    render(&mut host);
    assert!(host.drain_action_records().is_empty());
    assert_eq!(host.focused(), Some(ComponentId(10)));
    assert!(!host.event(&ContentEvent::PointerDown(old_c_point)).consumed);
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(old_b_part),
                AccessibilityAction::Press
            )
            .consumed
    );
    assert!(!send_key(&mut host, ControlKey::Enter).consumed);
    assert!(host.drain_action_records().is_empty());

    assert!(send_key(&mut host, ControlKey::Home).consumed);
    assert!(tree_parts(&host)[0].focused);
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    assert!(tree_parts(&host)[1].focused);
    host.drain_action_records();

    let enter = send_key(&mut host, ControlKey::Enter);
    assert!(enter.consumed && enter.activated);
    let records = host.drain_action_records();
    assert_eq!(records.len(), 1);
    match records[0].payload.as_ref().unwrap() {
        ContentActionPayload::TreeIntent(i) => {
            assert_eq!(i.key, TreeNodeKey(3));
            assert_eq!(i.kind, TreeIntentKind::Activated);
        }
        other => panic!("unexpected payload: {other:?}"),
    }

    // 2. Down-first after deleting focused B selects & focuses A
    let mut host = build_tree_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    send_key(&mut host, ControlKey::Down);
    host.replace_tree_nodes(ComponentId(10), TreeDatasetKey(1), tree_nodes(&[1, 3]))
        .unwrap();
    render(&mut host);
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    let p = tree_parts(&host);
    assert!(p[0].focused && p[0].semantics.selected);

    // 3. Ordinary reorder keeping B preserves focus on B
    let mut host = build_tree_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    send_key(&mut host, ControlKey::Down);
    host.drain_action_records();
    host.replace_tree_nodes(ComponentId(10), TreeDatasetKey(1), tree_nodes(&[3, 2, 1]))
        .unwrap();
    render(&mut host);
    let enter = send_key(&mut host, ControlKey::Enter);
    assert!(enter.consumed && enter.activated);
    let records = host.drain_action_records();
    assert_eq!(records.len(), 1);
    match records[0].payload.as_ref().unwrap() {
        ContentActionPayload::TreeIntent(i) => {
            assert_eq!(i.key, TreeNodeKey(2));
            assert_eq!(i.kind, TreeIntentKind::Activated);
        }
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn issue_459_datatable_delete_focused_row_supports_recovery_navigation_and_reorder() {
    // 1. Delete focused row B -> Enter Ignored, Home -> A, Down -> C, Enter -> Activated(C)
    let mut host = build_table_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    assert_eq!(host.focused(), Some(ComponentId(10)));
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    let rows_before = table_row_parts(&host);
    assert!(rows_before[1].focused);
    let old_b_part = rows_before[1].index;
    let old_b_point = rows_before[1].frame.center();
    let old_c_point = rows_before[2].frame.center();
    host.drain_action_records();

    let s_ac = table_snapshot(&[1, 3]);
    host.replace_table_snapshot(ComponentId(10), &s_ac, &mut table_displays(&s_ac), None)
        .unwrap();
    assert!(!host.event(&ContentEvent::PointerDown(old_b_point)).consumed);
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(old_b_part),
                AccessibilityAction::Press
            )
            .consumed
    );
    render(&mut host);
    assert!(host.drain_action_records().is_empty());
    assert_eq!(host.focused(), Some(ComponentId(10)));
    assert!(!host.event(&ContentEvent::PointerDown(old_c_point)).consumed);
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(old_b_part),
                AccessibilityAction::Press
            )
            .consumed
    );
    assert!(!send_key(&mut host, ControlKey::Enter).consumed);
    assert!(host.drain_action_records().is_empty());

    assert!(send_key(&mut host, ControlKey::Home).consumed);
    assert!(table_row_parts(&host)[0].focused);
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    assert!(table_row_parts(&host)[1].focused);
    host.drain_action_records();

    let enter = send_key(&mut host, ControlKey::Enter);
    assert!(enter.consumed && enter.activated);
    let records = host.drain_action_records();
    assert_eq!(records.len(), 1);
    match records[0].payload.as_ref().unwrap() {
        ContentActionPayload::TableIntent(i) => {
            assert_eq!(i.target, TableIntentTarget::Row(TableRowKey(3)));
            assert_eq!(i.kind, TableIntentKind::Activated);
        }
        other => panic!("unexpected payload: {other:?}"),
    }

    // 2. Down-first after deleting focused B selects & focuses A
    let mut host = build_table_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    send_key(&mut host, ControlKey::Down);
    let s_ac = table_snapshot(&[1, 3]);
    host.replace_table_snapshot(ComponentId(10), &s_ac, &mut table_displays(&s_ac), None)
        .unwrap();
    render(&mut host);
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    let r = table_row_parts(&host);
    assert!(r[0].focused && r[0].semantics.selected);

    // 3. Ordinary reorder keeping B preserves focus on B
    let mut host = build_table_host(&[1, 2, 3]);
    send_key(&mut host, ControlKey::Tab { reverse: false });
    send_key(&mut host, ControlKey::Down);
    host.drain_action_records();
    let s_cba = table_snapshot(&[3, 2, 1]);
    host.replace_table_snapshot(ComponentId(10), &s_cba, &mut table_displays(&s_cba), None)
        .unwrap();
    render(&mut host);
    let enter = send_key(&mut host, ControlKey::Enter);
    assert!(enter.consumed && enter.activated);
    let records = host.drain_action_records();
    assert_eq!(records.len(), 1);
    match records[0].payload.as_ref().unwrap() {
        ContentActionPayload::TableIntent(i) => {
            assert_eq!(i.target, TableIntentTarget::Row(TableRowKey(2)));
            assert_eq!(i.kind, TableIntentKind::Activated);
        }
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn issue_459_views_use_selected_row_as_fallback_when_focus_is_none() {
    use tekes_ui_controls::collections_view::{
        CollectionEvent as E, DataTableView, ListView, TreeView,
    };

    let bounds = Rect::new(0., 0., 240., 160.);
    let mut text = Text::default();

    // ListView: selected = Some(0), focused = None -> Down goes to 1, Up from 1 goes to 0
    let mut list_model = List::new(3);
    list_model.select(0);
    let mut list_view = ListView::new();
    list_view.render(
        &mut Scene::new(),
        &mut text,
        &list_model,
        &["A".into(), "B".into(), "C".into()],
        bounds,
        None,
        Theme::LIGHT.into(),
    );
    assert_eq!(
        list_view.key(ControlKey::Enter, true, &mut list_model),
        E::Ignored
    );
    assert_eq!(
        list_view.key(ControlKey::Down, true, &mut list_model),
        E::Changed
    );
    assert_eq!(list_model.selected, Some(1));
    assert_eq!(
        list_view.key(ControlKey::Enter, true, &mut list_model),
        E::Activated(1)
    );

    // TreeView: selected = Some(0), focused = None -> Down goes to 1
    let mut tree_model = Tree::default();
    let a = tree_model.add("A", None).unwrap();
    let b = tree_model.add("B", None).unwrap();
    tree_model.add("C", None).unwrap();
    tree_model.select(a);
    let mut tree_view = TreeView::new();
    tree_view.render(
        &mut Scene::new(),
        &mut text,
        &tree_model,
        bounds,
        None,
        Theme::LIGHT.into(),
    );
    assert_eq!(
        tree_view.key(ControlKey::Left, true, &mut tree_model),
        E::Ignored
    );
    assert_eq!(
        tree_view.key(ControlKey::Down, true, &mut tree_model),
        E::Changed
    );
    assert_eq!(tree_model.selected, Some(b));
    assert_eq!(
        tree_view.key(ControlKey::Enter, true, &mut tree_model),
        E::Activated(b)
    );

    // DataTableView: selected_row = Some(0), focused = None -> Down goes to 1
    let mut table_model = DataTable::new(3, 1);
    table_model.select_row(0);
    let mut table_view = DataTableView::new();
    table_view.render(
        &mut Scene::new(),
        &mut text,
        &table_model,
        &["Col".into()],
        &[vec!["A".into()], vec!["B".into()], vec!["C".into()]],
        &[0, 1, 2],
        bounds,
        None,
        Theme::LIGHT.into(),
    );
    assert_eq!(
        table_view.key(ControlKey::Enter, true, &mut table_model),
        E::Ignored
    );
    assert_eq!(
        table_view.key(ControlKey::Down, true, &mut table_model),
        E::Changed
    );
    assert_eq!(table_model.selected_row, Some(1));
    assert_eq!(
        table_view.key(ControlKey::Enter, true, &mut table_model),
        E::Activated(1)
    );
}

#[derive(Default)]
struct RecordingText {
    icons: Icons,
    drawn: Vec<String>,
}
impl ButtonTextRenderer for RecordingText {
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(&mut self.icons)
    }
    fn measure(&mut self, s: &str, _: proposal::TextRole, w: f32) -> Size {
        Size::new((s.len() as f32 * 8.).min(w), 20.)
    }
    fn draw(
        &mut self,
        _: &mut Scene,
        s: &str,
        _: proposal::TextRole,
        _: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
        self.drawn.push(s.to_owned());
    }
}

fn render_viewport(host: &mut ContentHost, viewport: Rect) -> Vec<String> {
    let mut text = RecordingText::default();
    host.render(
        &mut Scene::new(),
        &mut text,
        viewport,
        viewport,
        Theme::LIGHT.into(),
    )
    .unwrap();
    text.drawn
}

#[test]
fn issue_462_tree_keyboard_navigation_reveals_offscreen_rows_in_scroll_content() {
    use tekes_ui_controls::ScrollArea;

    let viewport = Rect::new(0., 0., 320., 88.);
    let keys: Vec<u64> = (1..=16).collect();
    let tree = TreeContent::new("Tree", TreeDatasetKey(1), tree_nodes(&keys)).unwrap();
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        ScrollContent::new(ScrollArea::default(), Content::new(ComponentId(10), tree)),
    ))
    .unwrap();
    host.set_action_events(true);

    let drawn_initial = render_viewport(&mut host, viewport);
    assert_eq!(drawn_initial, vec!["node1", "node2", "node3"]);
    fn scroll_y(host: &ContentHost) -> f32 {
        host.get(ComponentId(1))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset()
            .y
    }
    assert_eq!(scroll_y(&host), 0.);
    let initial_parts = tree_parts(&host);
    assert_eq!(initial_parts.len(), 16);
    assert_eq!(
        initial_parts[15].frame.size.width * initial_parts[15].frame.size.height,
        0.
    );
    let row1_token = initial_parts[0].index;
    let row16_token = initial_parts[15].index;

    assert!(host.focus(Some(ComponentId(10)), true));
    assert!(send_key(&mut host, ControlKey::End).consumed);
    let drawn_after_end = render_viewport(&mut host, viewport);
    let end_scroll_y = scroll_y(&host);
    assert!(end_scroll_y > 0.);
    assert!(drawn_after_end.iter().any(|s| s == "node16"));

    let parts_after_end = tree_parts(&host);
    let row1_after_end = &parts_after_end[0];
    let row16_after_end = &parts_after_end[15];
    assert_eq!(
        row1_after_end.frame.size.width * row1_after_end.frame.size.height,
        0.
    );
    assert!(
        viewport
            .intersection(&row16_after_end.frame)
            .is_some_and(|r| !r.is_empty())
    );
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(row1_token),
                AccessibilityAction::Press
            )
            .consumed
    );
    assert!(
        !host
            .event(&ContentEvent::PointerDown(row1_after_end.frame.center()))
            .consumed
    );

    host.drain_action_records();
    let enter = send_key(&mut host, ControlKey::Enter);
    assert!(enter.consumed && enter.activated);
    let records = host.drain_action_records();
    assert_eq!(records.len(), 1);
    match records[0].payload.as_ref().unwrap() {
        ContentActionPayload::TreeIntent(i) => {
            assert_eq!(i.key, TreeNodeKey(16));
            assert_eq!(i.kind, TreeIntentKind::Activated);
        }
        other => panic!("unexpected payload: {other:?}"),
    }

    assert!(send_key(&mut host, ControlKey::Home).consumed);
    let drawn_after_home = render_viewport(&mut host, viewport);
    assert!(scroll_y(&host) < end_scroll_y);
    assert!(drawn_after_home.iter().any(|s| s == "node1"));
    let parts_after_home = tree_parts(&host);
    let row1_after_home = &parts_after_home[0];
    let row16_after_home = &parts_after_home[15];
    assert!(
        viewport
            .intersection(&row1_after_home.frame)
            .is_some_and(|r| !r.is_empty())
    );
    assert_eq!(
        row16_after_home.frame.size.width * row16_after_home.frame.size.height,
        0.
    );
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(row16_token),
                AccessibilityAction::Press
            )
            .consumed
    );
    assert!(
        !host
            .event(&ContentEvent::PointerDown(row16_after_home.frame.center()))
            .consumed
    );

    // Combined #459 + #462: delete focused row then End reveals and activates row 16
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    let remaining: Vec<u64> = std::iter::once(1).chain(3..=16).collect();
    host.replace_tree_nodes(ComponentId(10), TreeDatasetKey(1), tree_nodes(&remaining))
        .unwrap();
    render_viewport(&mut host, viewport);
    assert!(send_key(&mut host, ControlKey::End).consumed);
    let drawn_after_delete_end = render_viewport(&mut host, viewport);
    assert!(scroll_y(&host) > 0.);
    assert!(drawn_after_delete_end.iter().any(|s| s == "node16"));
    host.drain_action_records();
    let enter = send_key(&mut host, ControlKey::Enter);
    assert!(enter.consumed && enter.activated);
    let records = host.drain_action_records();
    assert_eq!(records.len(), 1);
    match records[0].payload.as_ref().unwrap() {
        ContentActionPayload::TreeIntent(i) => {
            assert_eq!(i.key, TreeNodeKey(16));
            assert_eq!(i.kind, TreeIntentKind::Activated);
        }
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[derive(Default)]
struct CountingIcons {
    prepared: Vec<(String, Rgba)>,
}
impl IconRenderer for CountingIcons {
    fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
    fn prepare_icon(
        &mut self,
        name: &str,
        _: f32,
        _: f32,
        tint: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        self.prepared.push((name.to_owned(), tint));
        Ok(IconImage::new(
            ImageId(self.prepared.len() as u32),
            Rc::new(()),
        ))
    }
}

#[derive(Default)]
struct TextOnly {
    drawn: Vec<(String, Rect)>,
}
impl ButtonTextRenderer for TextOnly {
    fn measure(&mut self, s: &str, _: proposal::TextRole, w: f32) -> Size {
        Size::new((s.len() as f32 * 8.).min(w), 20.)
    }
    fn draw(
        &mut self,
        _: &mut Scene,
        s: &str,
        _: proposal::TextRole,
        rect: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
        self.drawn.push((s.to_owned(), rect));
    }
}

#[test]
fn issue_463_inactive_window_preserves_tree_labels_icons_selection_and_rejects_input() {
    use tekes_ui_scene::Primitive;

    let nodes = vec![
        TreeContentNode {
            row_id: ComponentId(1001),
            node: KeyedTreeNode {
                key: TreeNodeKey(1),
                parent: None,
                label: "Branch".into(),
                disabled: false,
                initially_expanded: true,
            },
            display: TreeDisplayUpdate::DefaultLabel,
        },
        TreeContentNode {
            row_id: ComponentId(1002),
            node: KeyedTreeNode {
                key: TreeNodeKey(2),
                parent: Some(TreeNodeKey(1)),
                label: "Child".into(),
                disabled: false,
                initially_expanded: false,
            },
            display: TreeDisplayUpdate::DefaultLabel,
        },
        TreeContentNode {
            row_id: ComponentId(1003),
            node: KeyedTreeNode {
                key: TreeNodeKey(3),
                parent: None,
                label: "Leaf".into(),
                disabled: false,
                initially_expanded: false,
            },
            display: TreeDisplayUpdate::DefaultLabel,
        },
        TreeContentNode {
            row_id: ComponentId(1004),
            node: KeyedTreeNode {
                key: TreeNodeKey(4),
                parent: None,
                label: "CustomIgnored".into(),
                disabled: false,
                initially_expanded: false,
            },
            display: TreeDisplayUpdate::Replace(Content::new(
                ComponentId(200),
                TextContent::new("CustomRow"),
            )),
        },
    ];
    let tree = TreeContent::new("Tree", TreeDatasetKey(1), nodes).unwrap();
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        ListContent::new(
            "root",
            vec![
                Content::new(ComponentId(10), tree),
                Content::new(ComponentId(20), Button::new("Neighbor")),
            ],
        ),
    ))
    .unwrap();
    host.set_action_events(true);

    let frame = Rect::new(0., 0., 320., 300.);
    let paint_frame = |h: &mut ContentHost| {
        let mut scene = Scene::new();
        let mut text = TextOnly::default();
        let mut icons = CountingIcons::default();
        {
            let mut renderer = WithIconRenderer::new(&mut text, &mut icons);
            h.render(&mut scene, &mut renderer, frame, frame, Theme::LIGHT.into())
                .unwrap();
        }
        (scene, text.drawn, icons.prepared)
    };

    // Initial render, focus tree, move to Leaf (row 3) so it is both selected and keyboard-focused
    paint_frame(&mut host);
    assert!(host.focus(Some(ComponentId(10)), true));
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    assert!(send_key(&mut host, ControlKey::Down).consumed);
    let leaf_part = tree_parts(&host)[2].clone();
    assert!(leaf_part.focused && leaf_part.semantics.selected);
    let leaf_rect = leaf_part.frame;

    let count_focus_rings = |scene: &Scene| {
        scene
            .primitives()
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    Primitive::Quad(q)
                        if q.border_width > 0.
                            && q.rect.min_x() < leaf_rect.min_x()
                            && q.rect.max_x() > leaf_rect.max_x()
                            && q.rect.min_y() < leaf_rect.min_y()
                            && q.rect.max_y() > leaf_rect.max_y()
                )
            })
            .count()
    };
    let count_selection_fills = |scene: &Scene| {
        scene
            .primitives()
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    Primitive::Quad(q)
                        if q.fill.a > 0.
                            && (q.rect.min_y() - leaf_rect.min_y()).abs() < 1.
                            && (q.rect.size.height - leaf_rect.size.height).abs() < 1.
                )
            })
            .count()
    };

    let count_images = |scene: &Scene| {
        scene
            .primitives()
            .iter()
            .filter(|p| matches!(p, Primitive::Image(_)))
            .count()
    };

    // Frame 1 (active)
    let (scene1, text1, icons1) = paint_frame(&mut host);
    let custom_rect1 = host.get(ComponentId(200)).unwrap().frame();
    let labels1: Vec<&str> = text1.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(
        labels1,
        vec!["Branch", "Child", "Leaf", "CustomRow", "Neighbor"]
    );
    assert_eq!(icons1.len(), 1);
    assert_eq!(icons1[0].0, "tekes-expand");
    assert_eq!(count_images(&scene1), 1);
    assert!(count_focus_rings(&scene1) >= 1);
    assert!(count_selection_fills(&scene1) >= 1);

    // Frame 2 (inactive)
    host.set_window_active(false);
    let (scene2, text2, icons2) = paint_frame(&mut host);
    let custom_rect2 = host.get(ComponentId(200)).unwrap().frame();
    let labels2: Vec<&str> = text2.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(labels2, labels1);
    assert_eq!(text2.len(), text1.len());
    assert_eq!(icons2.len(), icons1.len());
    assert_eq!(icons2[0].0, "tekes-expand");
    assert_eq!(count_images(&scene2), 1);
    assert_eq!(custom_rect2, custom_rect1);
    assert_eq!(count_focus_rings(&scene2), 0);
    assert!(count_selection_fills(&scene2) >= 1);

    // Reject pointer, key, and AX interactions while inactive
    assert!(tree_parts(&host).is_empty());
    assert!(
        !host
            .event(&ContentEvent::PointerDown(leaf_rect.center()))
            .consumed
    );
    assert!(!send_key(&mut host, ControlKey::Down).consumed);
    assert!(!send_key(&mut host, ControlKey::Enter).consumed);
    assert!(
        !host
            .accessibility_action(
                ComponentId(10),
                Some(leaf_part.index),
                AccessibilityAction::Press
            )
            .consumed
    );

    // Frame 3 (reactivated)
    host.set_window_active(true);
    let (scene3, text3, icons3) = paint_frame(&mut host);
    let custom_rect3 = host.get(ComponentId(200)).unwrap().frame();
    let labels3: Vec<&str> = text3.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(labels3, labels1);
    assert_eq!(text3.len(), text1.len());
    assert_eq!(icons3.len(), icons1.len());
    assert_eq!(icons3[0].0, "tekes-expand");
    assert_eq!(count_images(&scene3), 1);
    assert_eq!(custom_rect3, custom_rect1);
    assert!(count_selection_fills(&scene3) >= 1);
}
