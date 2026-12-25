//! Local ops/v1 case picker. Row keys are indices in CASES, independent of display order.
use super::CASES;
use tekes_ui_controls::{
    composition::{
        ComponentId, Content, ContentHost, DataTableContent, TableCellDisplay, TableDisplayUpdate,
        TableDisplays, TableHeaderDisplay, TableRowDisplay,
    },
    extended::{
        KeyedTableColumn, KeyedTableRow, KeyedTableSnapshot, SortDirection, TableBudget,
        TableColumnKey, TableDatasetKey, TableRowKey,
    },
};
use tekes_ui_dynamic::{
    BuildContext, CatalogComponentAdapter, RuntimeError, RuntimeErrorKind, UpdateOutcome,
};

#[derive(Debug)]
pub(super) struct CaseTableAdapter;

impl CatalogComponentAdapter for CaseTableAdapter {
    fn component_type(&self) -> &str {
        "GalleryCaseTable"
    }

    fn is_interactive(&self) -> bool {
        true
    }

    fn allowed_children(&self) -> Option<&[&str]> {
        Some(&[])
    }

    fn build(
        &self,
        _: &BuildContext<'_>,
        id: ComponentId,
        _: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        case_table(id)
    }

    fn update(&self, _: &BuildContext<'_>, _: &mut Content) -> Result<UpdateOutcome, RuntimeError> {
        // All rows are local constants. Retain table selection, focus and sort order.
        Ok(UpdateOutcome::Applied)
    }
}

fn case_table(id: ComponentId) -> Result<Content, RuntimeError> {
    let rows: Vec<_> = CASES
        .iter()
        .enumerate()
        .map(|(i, &(scenario, data, action))| {
            let cells = vec![scenario.to_owned(), data.to_owned(), action.to_owned()];
            KeyedTableRow {
                key: TableRowKey(i as u64),
                name: cells.join(" · "),
                cells,
            }
        })
        .collect();
    let snapshot = KeyedTableSnapshot {
        dataset: TableDatasetKey(id.0),
        columns: ["业务场景", "示例数据", "可试操作"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| KeyedTableColumn {
                key: TableColumnKey(i as u64),
                name: name.into(),
            })
            .collect(),
        display_rows: rows.iter().map(|row| row.key).collect(),
        rows,
    };
    let table = DataTableContent::new(
        "交互案例",
        &snapshot,
        &mut displays(&snapshot),
        TableBudget {
            max_units: 100_000,
            max_utf8_bytes: 1_000_000,
        },
    )
    .map_err(|error| {
        RuntimeError::new(
            RuntimeErrorKind::CompositionViolation,
            format!("GalleryCaseTable: {error:?}"),
        )
    })?;
    Ok(Content::new(id, table.with_compact(true)))
}

fn displays(snapshot: &KeyedTableSnapshot) -> TableDisplays {
    TableDisplays {
        headers: snapshot
            .columns
            .iter()
            .map(|column| TableHeaderDisplay {
                key: column.key,
                display: TableDisplayUpdate::Keep,
            })
            .collect(),
        rows: snapshot
            .rows
            .iter()
            .map(|row| TableRowDisplay {
                key: row.key,
                // Private wrappers in the Gallery fixture range, outside the surface's node IDs.
                id: ComponentId(97_300 + row.key.0),
                replace_wrapper: false,
                cells: snapshot
                    .columns
                    .iter()
                    .map(|column| TableCellDisplay {
                        column: column.key,
                        display: TableDisplayUpdate::Keep,
                        accessory: TableDisplayUpdate::Keep,
                    })
                    .collect(),
            })
            .collect(),
    }
}

pub(super) fn selection(host: &mut ContentHost, id: ComponentId) -> Option<usize> {
    let table = host.get(id)?.component::<DataTableContent>()?;
    let selected = table.selected_key().map(|key| key.0 as usize);
    let model = table.model();
    if let Some((column, direction)) = model.original().sort {
        let snapshot = model.snapshot();
        let mut order: [usize; CASES.len()] = std::array::from_fn(|i| i);
        order.sort_by(|&a, &b| {
            let cmp = snapshot.rows[a].cells[column].cmp(&snapshot.rows[b].cells[column]);
            match direction {
                SortDirection::Ascending => cmp,
                SortDirection::Descending => cmp.reverse(),
            }
        });
        // A read-only host visit must preserve the current geometry and AX publication.
        if model.display_indices() != order {
            let mut sorted = snapshot.clone();
            sorted.display_rows = order.iter().map(|&i| snapshot.rows[i].key).collect();
            host.replace_table_snapshot(id, &sorted, &mut displays(&sorted), None)
                .expect("same seven Gallery cases in sorted order");
        }
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gallery::text::TextEngine;
    use tekes_ui_controls::{
        ControlKey,
        composition::{AccessibilityAction, ContentEvent, ContentRole},
    };
    use tekes_ui_scene::{Point, Rect, Scene};
    use tekes_ui_tokens::Theme;

    #[test]
    fn gallery_a2ui_case_table_tracks_source_rows_after_sort() {
        let id = ComponentId(1);
        let mut host = ContentHost::new(case_table(id).unwrap()).unwrap();
        let mut text = TextEngine::new();
        let frame = Rect::new(0., 0., 700., 540.);
        let mut render = |host: &mut ContentHost| {
            host.render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
            host.semantics()
                .into_iter()
                .find(|node| node.id == id)
                .unwrap()
                .parts
        };
        let parts = render(&mut host);
        assert_eq!(selection(&mut host, id), None);
        assert_eq!(
            parts
                .iter()
                .filter(|p| matches!(p.semantics.role, ContentRole::TableRow { .. })
                    && !p.frame.is_empty())
                .count(),
            CASES.len()
        );
        let row = parts
            .iter()
            .find(|p| p.semantics.role == ContentRole::TableRow { index: 1 })
            .unwrap()
            .frame;
        let point = Point::new(
            row.min_x() + row.size.width * 0.5,
            row.min_y() + row.size.height * 0.5,
        );
        host.event(&ContentEvent::PointerDown(point));
        host.event(&ContentEvent::PointerUp(point));
        assert_eq!(selection(&mut host, id), Some(1));
        let mut order: Vec<_> = (0..CASES.len()).collect();
        order.sort_by_key(|&i| CASES[i].0);
        for _ in 0..2 {
            let header = render(&mut host)
                .into_iter()
                .find(|p| {
                    matches!(
                        p.semantics.role,
                        ContentRole::TableColumnHeader { index: 0, .. }
                    )
                })
                .unwrap();
            assert!(
                host.accessibility_action(id, Some(header.index), AccessibilityAction::Press)
                    .consumed
            );
            assert_eq!(selection(&mut host, id), Some(1));
            assert_eq!(
                host.get(id)
                    .unwrap()
                    .component::<DataTableContent>()
                    .unwrap()
                    .model()
                    .display_indices(),
                order
            );
            order.reverse();
        }
        let first = render(&mut host)
            .into_iter()
            .find(|p| p.semantics.role == ContentRole::TableRow { index: 0 })
            .unwrap();
        assert!(
            host.accessibility_action(id, Some(first.index), AccessibilityAction::Press)
                .consumed
        );
        assert_eq!(selection(&mut host, id), order.last().copied());
        for key in [ControlKey::End, ControlKey::Enter] {
            host.event(&ContentEvent::Key { key, down: true });
            host.event(&ContentEvent::Key { key, down: false });
        }
        assert_eq!(selection(&mut host, id), order.first().copied());
    }
}
