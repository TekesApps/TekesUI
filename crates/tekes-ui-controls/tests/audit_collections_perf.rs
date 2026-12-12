use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, ScrollArea,
    collections_view::{DataTableView, ListView},
    composition::*,
    extended::*,
    layout::MeasuredChild,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

#[derive(Default)]
struct CountingText {
    measures: AtomicUsize,
    draws: AtomicUsize,
    drawn_labels: std::sync::Mutex<Vec<String>>,
    measured_labels: std::sync::Mutex<Vec<String>>,
}

impl CountingText {
    fn reset(&self) {
        self.measures.store(0, Ordering::SeqCst);
        self.draws.store(0, Ordering::SeqCst);
        self.drawn_labels.lock().unwrap().clear();
        self.measured_labels.lock().unwrap().clear();
    }
    fn measure_count(&self) -> usize {
        self.measures.load(Ordering::SeqCst)
    }
    fn drawn(&self) -> Vec<String> {
        self.drawn_labels.lock().unwrap().clone()
    }
    fn measured(&self) -> Vec<String> {
        self.measured_labels.lock().unwrap().clone()
    }
}

impl ButtonTextRenderer for CountingText {
    fn measure(&mut self, s: &str, _: proposal::TextRole, w: f32) -> Size {
        self.measures.fetch_add(1, Ordering::SeqCst);
        self.measured_labels.lock().unwrap().push(s.to_string());
        Size::new(
            (s.len() as f32 * 8.).min(w),
            if s.is_empty() {
                0.
            } else {
                20. + 20. * s.matches('\n').count() as f32
            },
        )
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
        self.draws.fetch_add(1, Ordering::SeqCst);
        self.drawn_labels.lock().unwrap().push(s.to_string());
    }
}

#[derive(Debug)]
struct ProbeCounters {
    measures: AtomicUsize,
    semantics: AtomicUsize,
    validates: AtomicUsize,
}

impl ProbeCounters {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            measures: AtomicUsize::new(0),
            semantics: AtomicUsize::new(0),
            validates: AtomicUsize::new(0),
        })
    }
}

#[derive(Debug)]
struct ProbeSlot {
    label: String,
    counters: Arc<ProbeCounters>,
}

impl Component for ProbeSlot {
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn validate(&self) -> Result<(), CompositionError> {
        self.counters.validates.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn semantics(&self) -> ContentSemantics {
        self.counters.semantics.fetch_add(1, Ordering::SeqCst);
        ContentSemantics::new(ContentRole::Text, &self.label)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.counters.measures.fetch_add(1, Ordering::SeqCst);
        MeasuredChild::new(text.measure(&self.label, proposal::TextRole::UiBody, available.width))
    }
}

fn table_budget() -> TableBudget {
    TableBudget {
        max_units: 1_000_000,
        max_utf8_bytes: 200_000_000,
    }
}

fn table_snapshot(count: u64) -> KeyedTableSnapshot {
    KeyedTableSnapshot {
        dataset: TableDatasetKey(471),
        columns: vec![
            KeyedTableColumn {
                key: TableColumnKey(1),
                name: "Name".into(),
            },
            KeyedTableColumn {
                key: TableColumnKey(2),
                name: "Value".into(),
            },
        ],
        rows: (1..=count)
            .map(|k| KeyedTableRow {
                key: TableRowKey(k),
                name: format!("Row {k}"),
                cells: vec![format!("Row {k}"), format!("Val {k}")],
            })
            .collect(),
        display_rows: (1..=count).map(TableRowKey).collect(),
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
                id: ComponentId(10_000 + r.key.0),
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

fn list_budget() -> ListBudget {
    ListBudget {
        max_items: 10_000,
        max_display_items: 10_000,
        max_utf8_bytes: 200_000_000,
        max_staging_units: 1_000_000,
    }
}

fn list_snapshot(count: u64) -> KeyedListSnapshot {
    KeyedListSnapshot {
        dataset: ListDatasetKey(471),
        items: (1..=count)
            .map(|k| KeyedListItem {
                key: ListItemKey(k),
                name: format!("Item {k}"),
            })
            .collect(),
        display_items: (1..=count).map(ListItemKey).collect(),
    }
}

fn list_displays(s: &KeyedListSnapshot) -> Vec<ListRowDisplay> {
    s.items
        .iter()
        .map(|item| ListRowDisplay {
            key: item.key,
            row_id: ComponentId(20_000 + item.key.0),
            display: ListDisplayUpdate::Keep,
        })
        .collect()
}

fn render_host(host: &mut ContentHost, text: &mut dyn ButtonTextRenderer, frame: Rect) {
    host.render(&mut Scene::new(), text, frame, frame, Theme::LIGHT.into())
        .unwrap();
}

#[test]
fn datatable_keyboard_navigation_reveals_focused_row_in_scroll_content() {
    let snap = table_snapshot(60);
    let mut displays = table_displays(&snap);
    let table = DataTableContent::new("Table", &snap, &mut displays, table_budget()).unwrap();
    let table_id = ComponentId(10);
    let scroll_id = ComponentId(1);
    let mut host = ContentHost::new(Content::new(
        scroll_id,
        ScrollContent::new(ScrollArea::default(), Content::new(table_id, table)),
    ))
    .unwrap();
    host.set_action_events(true);
    let mut text = CountingText::default();
    let viewport = Rect::new(0., 0., 280., 180.);
    render_host(&mut host, &mut text, viewport);

    assert!(host.focus(Some(table_id), true));
    host.drain_action_records();

    fn scroll_offset(h: &ContentHost, id: ComponentId) -> f32 {
        h.get(id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset()
            .y
    }
    fn table_ref(h: &ContentHost, id: ComponentId) -> &DataTableContent {
        h.get(id).unwrap().component::<DataTableContent>().unwrap()
    }

    assert_eq!(scroll_offset(&host, scroll_id), 0.);

    // Down navigation past viewport height scrolls the focused row into view.
    for _ in 0..20 {
        let resp = host.event(&ContentEvent::Key {
            key: ControlKey::Down,
            down: true,
        });
        assert!(resp.consumed && resp.changed);
    }
    let actions = host.drain_action_records();
    assert_eq!(actions.len(), 20);
    assert!(actions.iter().all(|a| matches!(
        a.payload,
        Some(ContentActionPayload::TableIntent(TableIntent {
            kind: TableIntentKind::SelectionChanged,
            ..
        }))
    )));

    render_host(&mut host, &mut text, viewport);
    assert!(scroll_offset(&host, scroll_id) > 0.);
    let outcome = table_ref(&host, table_id)
        .navigation_reveal_result()
        .expect("Down navigation should record reveal outcome")
        .expect("Down navigation reveal should succeed");
    assert!(outcome.revealed && !outcome.animated);
    assert_eq!(
        table_ref(&host, table_id).selected_key(),
        Some(TableRowKey(21))
    );
    assert_eq!(
        table_ref(&host, table_id).focused_row_key(),
        Some(TableRowKey(21))
    );
    let row21 = host.get(ComponentId(10_021)).unwrap();
    assert_eq!(row21.visible(), Some(row21.frame()));

    // End jumps to last row and reveals it.
    let end_resp = host.event(&ContentEvent::Key {
        key: ControlKey::End,
        down: true,
    });
    assert!(end_resp.consumed && end_resp.changed);
    render_host(&mut host, &mut text, viewport);
    let end_outcome = table_ref(&host, table_id)
        .navigation_reveal_result()
        .unwrap()
        .unwrap();
    assert!(end_outcome.revealed);
    assert_eq!(
        table_ref(&host, table_id).selected_key(),
        Some(TableRowKey(60))
    );
    assert_eq!(
        table_ref(&host, table_id).focused_row_key(),
        Some(TableRowKey(60))
    );
    let row60 = host.get(ComponentId(10_060)).unwrap();
    assert_eq!(row60.visible(), Some(row60.frame()));
    let bottom_offset = scroll_offset(&host, scroll_id);
    assert!(bottom_offset > 0.);

    // Home jumps back to first row and reveals it.
    let home_resp = host.event(&ContentEvent::Key {
        key: ControlKey::Home,
        down: true,
    });
    assert!(home_resp.consumed && home_resp.changed);
    render_host(&mut host, &mut text, viewport);
    let home_outcome = table_ref(&host, table_id)
        .navigation_reveal_result()
        .unwrap()
        .unwrap();
    assert!(home_outcome.revealed);
    assert_eq!(
        table_ref(&host, table_id).selected_key(),
        Some(TableRowKey(1))
    );
    assert_eq!(
        table_ref(&host, table_id).focused_row_key(),
        Some(TableRowKey(1))
    );
    let row1 = host.get(ComponentId(10_001)).unwrap();
    assert_eq!(row1.visible(), Some(row1.frame()));
    assert!(scroll_offset(&host, scroll_id) < bottom_offset);

    // Wheel scroll row 1 offscreen, then press Up at boundary: reveals row 1 without duplicate intent.
    assert!(
        host.event(&ContentEvent::Scroll {
            position: Point::new(40., 40.),
            delta: Point::new(0., 600.),
            precise: false,
            begin: false,
            end: false,
            momentum: false,
            time: 1.,
        })
        .consumed
    );
    render_host(&mut host, &mut text, viewport);
    assert!(scroll_offset(&host, scroll_id) > 0.);
    host.drain_action_records();

    let boundary_resp = host.event(&ContentEvent::Key {
        key: ControlKey::Up,
        down: true,
    });
    assert!(boundary_resp.consumed && boundary_resp.changed);
    assert!(host.drain_action_records().is_empty());
    render_host(&mut host, &mut text, viewport);
    let row1 = host.get(ComponentId(10_001)).unwrap();
    assert_eq!(row1.visible(), Some(row1.frame()));
}

#[test]
fn datatable_slot_metrics_cache_hits_across_scroll_measure_and_arrange() {
    let snap = table_snapshot(3);
    let mut displays = table_displays(&snap);
    let probe = ProbeCounters::new();
    displays.rows[0].cells[0].display = TableDisplayUpdate::Replace(Content::new(
        ComponentId(50_001),
        ProbeSlot {
            label: "probe-cell".into(),
            counters: probe.clone(),
        },
    ));
    let mut table = DataTableContent::new("Table", &snap, &mut displays, table_budget()).unwrap();
    let mut text = CountingText::default();

    // Direct measure at 1e8 height followed by arrange at real height shares slot_metrics_cache.
    let measured = Component::measure(&mut table, &mut text, Size::new(280., 1e8));
    assert_eq!(probe.measures.load(Ordering::SeqCst), 1);
    probe.measures.store(0, Ordering::SeqCst);
    text.reset();
    Component::arrange(
        &mut table,
        &mut text,
        Rect::new(0., 0., 280., measured.size.height),
        Rect::new(0., 0., 280., 120.),
    );
    assert_eq!(
        probe.measures.load(Ordering::SeqCst),
        0,
        "arrange at real height must hit slot_metrics_cache populated at 1e8 height"
    );
    assert_eq!(
        text.measure_count(),
        0,
        "arrange must also reuse DataTableView pending_measure with 0 text measures"
    );

    // Full ContentHost + ScrollContent frame: ScrollContent::arrange measures at 1e8 then arranges at real height.
    let probe2 = ProbeCounters::new();
    let mut displays2 = table_displays(&snap);
    displays2.rows[0].cells[0].display = TableDisplayUpdate::Replace(Content::new(
        ComponentId(50_002),
        ProbeSlot {
            label: "scroll-probe".into(),
            counters: probe2.clone(),
        },
    ));
    let scroll_table =
        DataTableContent::new("ScrollTable", &snap, &mut displays2, table_budget()).unwrap();
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        ScrollContent::new(
            ScrollArea::default(),
            Content::new(ComponentId(2), scroll_table),
        ),
    ))
    .unwrap();
    let mut host_text = CountingText::default();
    render_host(&mut host, &mut host_text, Rect::new(0., 0., 320., 400.));
    assert_eq!(
        probe2.measures.load(Ordering::SeqCst),
        1,
        "ScrollContent measure(1e8) + arrange(real_height) must measure custom slot once"
    );
}

#[test]
fn keyed_datatable_display_ordinal_and_snapshot_update_scale_to_2000_rows() {
    let mut snap = table_snapshot(2000);
    snap.display_rows.reverse();
    // Hide every 10th row to verify filtered-out rows return None.
    snap.display_rows.retain(|k| k.0 % 10 != 0);

    let mut table = KeyedDataTable::new(snap.clone(), table_budget()).unwrap();
    for (ord, key) in snap.display_rows.iter().enumerate() {
        assert_eq!(table.display_ordinal(*key), Some(ord));
    }
    for k in (10..=2000).step_by(10) {
        assert_eq!(table.display_ordinal(TableRowKey(k)), None);
    }
    assert_eq!(table.display_ordinal(TableRowKey(999_999)), None);

    // Snapshot update via DataTableContent inside ContentHost updates active rows accurately.
    let mut displays = table_displays(&snap);
    let content = DataTableContent::new("BigTable", &snap, &mut displays, table_budget()).unwrap();
    let mut host = ContentHost::new(Content::new(ComponentId(10), content)).unwrap();
    let mut snap2 = snap.clone();
    snap2.display_rows.reverse();
    let mut displays2 = table_displays(&snap2);
    host.replace_table_snapshot(ComponentId(10), &snap2, &mut displays2, None)
        .unwrap();

    let updated = host
        .get(ComponentId(10))
        .unwrap()
        .component::<DataTableContent>()
        .unwrap();
    for (ord, key) in snap2.display_rows.iter().enumerate() {
        assert_eq!(updated.model().display_ordinal(*key), Some(ord));
    }
    assert_eq!(updated.model().display_ordinal(TableRowKey(10)), None);
    // Row 10 (hidden) wrapper is inactive, Row 1 (displayed) wrapper is active.
    assert!(host.get(ComponentId(10_001)).is_some());
    assert!(!table.select_key(TableRowKey(10)));
    assert!(table.select_key(TableRowKey(1)));
}

#[test]
fn paint_partition_point_culls_offscreen_rows_at_2000_rows() {
    let count = 2000usize;
    let viewport = Rect::new(0., 0., 360., 220.);
    let palette = Palette::from(Theme::LIGHT);

    // 1. DataTableView at 2000 rows: top clip and mid-table clip only draw visible rows.
    let table_model = DataTable::new(count, 1);
    let headers = vec!["Col".to_string()];
    let rows: Vec<Vec<String>> = (0..count).map(|i| vec![format!("t-row-{i}")]).collect();
    let order: Vec<usize> = (0..count).collect();
    let mut table_view = DataTableView::new();
    let mut text = CountingText::default();

    let full_frame = Rect::new(0., 0., 360., 100_000.);
    let table_layout = table_view.render(
        &mut Scene::new(),
        &mut text,
        &table_model,
        &headers,
        &rows,
        &order,
        full_frame,
        Some(viewport),
        palette,
    );
    let top_drawn = text.drawn();
    assert!(
        top_drawn.len() < 30,
        "DataTableView painted {} strings for 2000 rows; expected only visible rows",
        top_drawn.len()
    );
    assert!(top_drawn.iter().any(|s| s == "t-row-0"));
    assert!(!top_drawn.iter().any(|s| s == "t-row-1000"));
    assert!(!top_drawn.iter().any(|s| s == "t-row-1999"));

    // Scrolled to row 1000
    text.reset();
    let mid_clip = Rect::new(0., table_layout.rows[1000].frame.min_y(), 360., 220.);
    table_view.render(
        &mut Scene::new(),
        &mut text,
        &table_model,
        &headers,
        &rows,
        &order,
        full_frame,
        Some(mid_clip),
        palette,
    );
    let mid_drawn = text.drawn();
    assert!(mid_drawn.len() < 30);
    assert!(!mid_drawn.iter().any(|s| s == "t-row-0"));
    assert!(!mid_drawn.iter().any(|s| s == "t-row-1999"));
    assert!(mid_drawn.iter().any(|s| s == "t-row-1000"));

    // 2. ListView at 2000 rows: top clip and mid-list clip only draw visible rows.
    let list_model = List::new(count);
    let labels: Vec<String> = (0..count).map(|i| format!("l-row-{i}")).collect();
    let mut list_view = ListView::new();
    text.reset();
    let list_layout = list_view.render(
        &mut Scene::new(),
        &mut text,
        &list_model,
        &labels,
        full_frame,
        Some(viewport),
        palette,
    );
    let list_top_drawn = text.drawn();
    assert!(
        list_top_drawn.len() < 30,
        "ListView painted {} strings for 2000 rows; expected only visible rows",
        list_top_drawn.len()
    );
    assert!(list_top_drawn.iter().any(|s| s == "l-row-0"));
    assert!(!list_top_drawn.iter().any(|s| s == "l-row-1000"));
    assert!(!list_top_drawn.iter().any(|s| s == "l-row-1999"));

    text.reset();
    let list_mid_clip = Rect::new(0., list_layout.items[1000].frame.min_y(), 360., 220.);
    list_view.render(
        &mut Scene::new(),
        &mut text,
        &list_model,
        &labels,
        full_frame,
        Some(list_mid_clip),
        palette,
    );
    let list_mid_drawn = text.drawn();
    assert!(list_mid_drawn.len() < 30);
    assert!(!list_mid_drawn.iter().any(|s| s == "l-row-0"));
    assert!(!list_mid_drawn.iter().any(|s| s == "l-row-1999"));
    assert!(list_mid_drawn.iter().any(|s| s == "l-row-1000"));

    // 3. KeyedSelectableListContent & DataTableContent at 2000 rows inside ScrollContent.
    let list_snap = list_snapshot(2000);
    let mut l_displays = list_displays(&list_snap);
    let keyed_list =
        KeyedSelectableListContent::new("BigList", &list_snap, &mut l_displays, list_budget())
            .unwrap();
    let mut list_host = ContentHost::new(Content::new(
        ComponentId(1),
        ScrollContent::new(
            ScrollArea::default(),
            Content::new(ComponentId(10), keyed_list),
        ),
    ))
    .unwrap();
    text.reset();
    render_host(&mut list_host, &mut text, viewport);
    let keyed_list_drawn = text.drawn();
    assert!(keyed_list_drawn.len() < 30);
    assert!(keyed_list_drawn.iter().any(|s| s == "Item 1"));
    assert!(!keyed_list_drawn.iter().any(|s| s == "Item 1000"));

    let tbl_snap = table_snapshot(2000);
    let mut t_displays = table_displays(&tbl_snap);
    let keyed_table =
        DataTableContent::new("BigKeyedTable", &tbl_snap, &mut t_displays, table_budget()).unwrap();
    let mut table_host = ContentHost::new(Content::new(
        ComponentId(1),
        ScrollContent::new(
            ScrollArea::default(),
            Content::new(ComponentId(10), keyed_table),
        ),
    ))
    .unwrap();
    text.reset();
    render_host(&mut table_host, &mut text, viewport);
    let keyed_table_drawn = text.drawn();
    assert!(keyed_table_drawn.len() < 40);
    assert!(keyed_table_drawn.iter().any(|s| s == "Row 1"));
    assert!(!keyed_table_drawn.iter().any(|s| s == "Row 1000"));
}

#[test]
fn keyed_selectable_list_caches_traversal_skips_filtered_items_and_reuses_measure() {
    let mut snap = list_snapshot(10);
    // Only display items 2, 5, 9; filter out 1, 3, 4, 6, 7, 8, 10.
    snap.display_items = vec![ListItemKey(2), ListItemKey(5), ListItemKey(9)];

    let visible_probe = ProbeCounters::new();
    let hidden_probe = ProbeCounters::new();
    let mut displays = list_displays(&snap);
    for row in &mut displays {
        if row.key == ListItemKey(2) {
            row.display = ListDisplayUpdate::Replace(Content::new(
                ComponentId(30_002),
                ProbeSlot {
                    label: "visible-item".into(),
                    counters: visible_probe.clone(),
                },
            ));
        } else if row.key == ListItemKey(1) || row.key == ListItemKey(7) {
            row.display = ListDisplayUpdate::Replace(Content::new(
                ComponentId(30_000 + row.key.0),
                ProbeSlot {
                    label: format!("hidden-item-{}", row.key.0),
                    counters: hidden_probe.clone(),
                },
            ));
        }
    }

    let mut list =
        KeyedSelectableListContent::new("Filtered", &snap, &mut displays, list_budget()).unwrap();

    // 1. Repeated children() calls do not re-run O(N) traversal() after clean commit/first check.
    let sem_before = visible_probe.semantics.load(Ordering::SeqCst);
    let hidden_sem_before = hidden_probe.semantics.load(Ordering::SeqCst);
    for _ in 0..50 {
        assert_eq!(Component::children(&list).len(), 10);
    }
    assert_eq!(visible_probe.semantics.load(Ordering::SeqCst), sem_before);
    assert_eq!(
        hidden_probe.semantics.load(Ordering::SeqCst),
        hidden_sem_before
    );

    // children_mut() invalidates the cache so the next children() re-runs traversal once, then caches again.
    assert!(Component::children_mut(&mut list).is_some());
    assert_eq!(Component::children(&list).len(), 10);
    let sem_after_first = visible_probe.semantics.load(Ordering::SeqCst);
    assert!(sem_after_first > sem_before);
    for _ in 0..20 {
        assert_eq!(Component::children(&list).len(), 10);
    }
    assert_eq!(
        visible_probe.semantics.load(Ordering::SeqCst),
        sem_after_first
    );

    // 2. Filtered-out items are never measured, and displayed items reuse measure across measure(1e8)+arrange(real_height).
    let mut text = CountingText::default();
    Component::lifecycle(&mut list, Lifecycle::Mounted);
    let measured = Component::measure(&mut list, &mut text, Size::new(260., 1e8));
    assert_eq!(
        hidden_probe.measures.load(Ordering::SeqCst),
        0,
        "filtered-out items must not be measured"
    );
    assert_eq!(visible_probe.measures.load(Ordering::SeqCst), 1);
    let measured_plain_count = text.measure_count();
    assert_eq!(
        measured_plain_count, 3,
        "only the 3 displayed items (1 probe + 2 plain labels) should be measured"
    );
    assert!(!text.measured().iter().any(|s| s.starts_with("hidden-item")));

    text.reset();
    Component::arrange(
        &mut list,
        &mut text,
        Rect::new(0., 0., 260., measured.size.height),
        Rect::new(0., 0., 260., 120.),
    );
    assert_eq!(hidden_probe.measures.load(Ordering::SeqCst), 0);
    assert_eq!(
        visible_probe.measures.load(Ordering::SeqCst),
        1,
        "arrange at real height must reuse measure(1e8) custom slot sizes"
    );
    assert_eq!(
        text.measure_count(),
        0,
        "arrange must reuse ListView pending_measure with 0 text measures"
    );

    // 3. Verify inside ContentHost + ScrollContent too.
    let host_vis_probe = ProbeCounters::new();
    let host_hid_probe = ProbeCounters::new();
    let mut host_displays = list_displays(&snap);
    host_displays[1].display = ListDisplayUpdate::Replace(Content::new(
        ComponentId(40_002),
        ProbeSlot {
            label: "host-visible".into(),
            counters: host_vis_probe.clone(),
        },
    ));
    host_displays[0].display = ListDisplayUpdate::Replace(Content::new(
        ComponentId(40_001),
        ProbeSlot {
            label: "host-hidden".into(),
            counters: host_hid_probe.clone(),
        },
    ));
    let host_list =
        KeyedSelectableListContent::new("HostFiltered", &snap, &mut host_displays, list_budget())
            .unwrap();
    let mut host = ContentHost::new(Content::new(
        ComponentId(1),
        ScrollContent::new(
            ScrollArea::default(),
            Content::new(ComponentId(10), host_list),
        ),
    ))
    .unwrap();
    let mut host_text = CountingText::default();
    render_host(&mut host, &mut host_text, Rect::new(0., 0., 280., 300.));
    assert_eq!(host_hid_probe.measures.load(Ordering::SeqCst), 0);
    assert_eq!(host_vis_probe.measures.load(Ordering::SeqCst), 1);
}
