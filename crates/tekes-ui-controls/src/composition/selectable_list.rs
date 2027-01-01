//! Finite passive rows over the original KeyedList and ListView.
use super::*;
use crate::collections_view::{CollectionEvent, ListView};
pub use crate::collections_view::{ListRowAction, ListTrailingAction};
use crate::extended::{
    KeyedList, KeyedListSnapshot, ListBudget, ListDatasetKey as D, ListItemKey as K, ListStage,
    ListUpdateError,
};
use crate::{ReadingDocumentVersion, ReadingUpdateError};
use std::{collections::BTreeMap, sync::Arc};

/// High-bit tag for per-row trailing action semantic parts (`…` context menu button).
/// Disjoint from `MenuContent`'s `1 << (BITS - 1)` identity namespace and sequential exposures.
pub(super) const TRAILING_ACTION_PART_BIT: usize = 1usize << (usize::BITS - 2);
/// High-bit tag for per-row direct auxiliary action semantic parts (e.g. `[pin]`).
/// Disjoint from both `TRAILING_ACTION_PART_BIT` and `MenuContent`'s namespace.
pub(super) const AUXILIARY_ACTION_PART_BIT: usize = 1usize << (usize::BITS - 3);

#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum ListDisplayUpdate {
    Keep,
    DefaultLabel,
    Replace(Content),
}
#[derive(Debug)]
pub struct ListRowDisplay {
    pub key: K,
    pub row_id: ComponentId,
    pub display: ListDisplayUpdate,
}
#[derive(Debug)]
pub struct ListReadingUpdate {
    pub owner: ComponentId,
    pub expected: ReadingDocumentVersion,
    pub revision: u64,
    pub items: Vec<ComponentId>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListIntentKind {
    SelectionChanged,
    Activated,
}
#[derive(Clone, Debug)]
pub struct ListIntent {
    origin: Arc<()>,
    pub dataset: D,
    pub key: K,
    pub incarnation: u64,
    pub exposure: usize,
    pub activity_epoch: u64,
    pub model_revision: u64,
    pub selected_key: Option<K>,
    pub kind: ListIntentKind,
}
impl PartialEq for ListIntent {
    fn eq(&self, b: &Self) -> bool {
        Arc::ptr_eq(&self.origin, &b.origin)
            && self.dataset == b.dataset
            && self.key == b.key
            && self.incarnation == b.incarnation
            && self.exposure == b.exposure
            && self.activity_epoch == b.activity_epoch
            && self.model_revision == b.model_revision
            && self.selected_key == b.selected_key
            && self.kind == b.kind
    }
}
impl Eq for ListIntent {}
/// Owned intent emitted when a row's direct auxiliary action button is triggered.
#[derive(Clone, Debug)]
pub struct ListRowActionIntent {
    origin: Arc<()>,
    pub dataset: D,
    pub key: K,
    pub action_id: String,
    pub incarnation: u64,
    pub exposure: usize,
    pub activity_epoch: u64,
    pub model_revision: u64,
}
impl PartialEq for ListRowActionIntent {
    fn eq(&self, b: &Self) -> bool {
        Arc::ptr_eq(&self.origin, &b.origin)
            && self.dataset == b.dataset
            && self.key == b.key
            && self.action_id == b.action_id
            && self.incarnation == b.incarnation
            && self.exposure == b.exposure
            && self.activity_epoch == b.activity_epoch
            && self.model_revision == b.model_revision
    }
}
impl Eq for ListRowActionIntent {}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListContentError {
    Model(ListUpdateError),
    Composition(CompositionError),
    Reading(ReadingUpdateError),
    InvalidStructure,
    InvalidDisplays,
    RowIdentityChanged {
        key: K,
    },
    InteractiveDisplay {
        key: K,
        child: ComponentId,
    },
    UnknownTransactionHooks {
        child: ComponentId,
    },
    BudgetExceeded {
        kind: &'static str,
        key: Option<K>,
        child: Option<ComponentId>,
    },
    Overflow,
    HostTransactionRequired,
    InvalidTarget(ComponentId),
    ReadingOwner,
    ReadingItems,
    TokenCapacity,
    MountCapacity,
}
impl From<ListUpdateError> for ListContentError {
    fn from(e: ListUpdateError) -> Self {
        Self::Model(e)
    }
}
impl From<CompositionError> for ListContentError {
    fn from(e: CompositionError) -> Self {
        Self::Composition(e)
    }
}
impl From<ReadingUpdateError> for ListContentError {
    fn from(e: ReadingUpdateError) -> Self {
        Self::Reading(e)
    }
}
fn add(a: usize, b: usize) -> Result<usize, ListContentError> {
    a.checked_add(b).ok_or(ListContentError::Overflow)
}
fn mul(a: usize, b: usize) -> Result<usize, ListContentError> {
    a.checked_mul(b).ok_or(ListContentError::Overflow)
}
#[derive(Debug)]
pub(super) struct ListRowSlot {
    owner: Arc<()>,
    display: Option<ComponentId>,
    children: Vec<Content>,
    ink: Option<(Rgba, Rgba)>,
    arranged: bool,
    content_hovered: bool,
}
impl Component for ListRowSlot {
    fn host_reveal_passthrough(&self) -> bool {
        self.arranged
            && self.display.is_some()
            && self.children.len() == 1
            && self.children.first().map(Content::id) == self.display
    }
    fn fixed_slots(&self) -> bool {
        true
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
        MeasuredChild::new(Size::default())
    }
    fn child_theme(&self, t: ContentTheme) -> ContentTheme {
        let base = self
            .ink
            .map_or(t, |(foreground, icon_foreground)| ContentTheme {
                foreground: Some(foreground),
                icon_foreground: Some(icon_foreground),
                ..t
            });
        ContentTheme {
            in_list_row: true,
            list_row_content_hovered: self.content_hovered,
            ..base
        }
    }
}
#[derive(Clone, Copy, Debug)]
struct Exposure {
    token: usize,
    incarnation: u64,
}
#[derive(Debug)]
struct Prepared {
    model: ListStage,
    view: ListView,
    exposures: BTreeMap<K, Exposure>,
    next: usize,
    ids: BTreeSet<ComponentId>,
    mounts: usize,
}
type ListMetricsKey = (u32, u32, u32, usize, u64, bool, bool, bool);

const CACHE_DIRTY: u8 = 0;
const CACHE_TRAVERSAL_CLEAN: u8 = 1;
const CACHE_FULL_CLEAN: u8 = 2;

struct ListValidationCache {
    state: std::sync::atomic::AtomicU8,
    revision: std::sync::atomic::AtomicU64,
}
impl ListValidationCache {
    fn new() -> Self {
        Self {
            state: std::sync::atomic::AtomicU8::new(CACHE_DIRTY),
            revision: std::sync::atomic::AtomicU64::new(0),
        }
    }
    fn mark_dirty(&self) {
        self.state
            .store(CACHE_DIRTY, std::sync::atomic::Ordering::Release);
    }
    fn mark_traversal_clean(&self, revision: u64) {
        self.revision
            .store(revision, std::sync::atomic::Ordering::Release);
        self.state
            .store(CACHE_TRAVERSAL_CLEAN, std::sync::atomic::Ordering::Release);
    }
    fn mark_full_clean(&self, revision: u64) {
        self.revision
            .store(revision, std::sync::atomic::Ordering::Release);
        self.state
            .store(CACHE_FULL_CLEAN, std::sync::atomic::Ordering::Release);
    }
    fn is_traversal_clean(&self, revision: u64) -> bool {
        self.state.load(std::sync::atomic::Ordering::Acquire) >= CACHE_TRAVERSAL_CLEAN
            && self.revision.load(std::sync::atomic::Ordering::Acquire) == revision
    }
    fn is_full_clean(&self, revision: u64) -> bool {
        self.state.load(std::sync::atomic::Ordering::Acquire) == CACHE_FULL_CLEAN
            && self.revision.load(std::sync::atomic::Ordering::Acquire) == revision
    }
}
impl std::fmt::Debug for ListValidationCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ListValidationCache")
    }
}

/// All limits are one-dimensional. max_staging_units also caps target nodes,
/// depth, parts and the conservative simultaneous structural staging peak.
/// max_utf8_bytes bounds retained and staged text (not process memory/OOM).
#[derive(Debug)]
pub struct KeyedSelectableListContent {
    name: String,
    model: KeyedList,
    view: ListView,
    children: Vec<Content>,
    registered: BTreeMap<K, (ComponentId, Arc<()>)>,
    exposures: BTreeMap<K, Exposure>,
    next: usize,
    mounted: bool,
    window_active: bool,
    disabled: bool,
    needs_exposure: bool,
    activity_epoch: u64,
    exhausted: bool,
    validation_cache: ListValidationCache,
    custom_slots: Vec<usize>,
    last_intent: Option<ListIntent>,
    row_auxiliary_actions: BTreeMap<K, ListRowAction>,
    row_progress: BTreeMap<K, String>,
    last_row_action: Option<ListRowActionIntent>,
    navigation_reveal: Option<Result<HostRevealOutcome, HostRevealError>>,
    slot_metrics_cache: Option<(ListMetricsKey, f32, bool, Vec<Option<Size>>)>,
    last_hovered_content_row: Option<usize>,
    last_reduced_motion: bool,
}
impl SelectableListContent {
    pub fn keyed(
        name: impl Into<String>,
        s: &KeyedListSnapshot,
        rows: &mut Vec<ListRowDisplay>,
        budget: ListBudget,
    ) -> Result<KeyedSelectableListContent, ListContentError> {
        KeyedSelectableListContent::new(name, s, rows, budget)
    }

    /// Compute a finite, overflow-safe `ListBudget` scaled to the actual snapshot
    /// and passive row display trees so large UTF-8 items or high row counts are
    /// never silently rejected by a fixed constant limit.
    pub fn budget_for_rows(
        name: &str,
        snapshot: &KeyedListSnapshot,
        rows: &[ListRowDisplay],
    ) -> ListBudget {
        fn measure_passive(c: &Content, depth: usize) -> (usize, usize, usize) {
            let p = &*c.component;
            let sem = p.semantics();
            let mut nodes = 1usize;
            let mut bytes = sem
                .name
                .len()
                .saturating_add(sem.value.as_ref().map_or(0, String::len))
                .saturating_add(sem.description.as_ref().map_or(0, String::len));
            let mut max_depth = depth;
            for child in p.children() {
                let (cn, cb, cd) = measure_passive(child, depth.saturating_add(1));
                nodes = nodes.saturating_add(cn);
                bytes = bytes.saturating_add(cb);
                max_depth = max_depth.max(cd);
            }
            (nodes, bytes, max_depth)
        }

        let item_name_cap_bytes = snapshot.items.iter().fold(0usize, |acc, item| {
            acc.saturating_add(item.name.capacity().max(item.name.len()))
        });
        let (display_nodes, display_bytes, max_depth) =
            rows.iter().fold((0usize, 0usize, 2usize), |acc, row| {
                let ListDisplayUpdate::Replace(content) = &row.display else {
                    return acc;
                };
                let (n, b, d) = measure_passive(content, 2);
                (
                    acc.0.saturating_add(n),
                    acc.1.saturating_add(b),
                    acc.2.max(d),
                )
            });
        let max_items = snapshot.items.len().max(64);
        let max_display_items = snapshot.display_items.len().max(max_items);
        let max_utf8_bytes = name
            .len()
            .saturating_add(item_name_cap_bytes.saturating_mul(6))
            .saturating_add(display_bytes.saturating_mul(4))
            .saturating_add(65_536)
            .max(65_536);
        let max_staging_units = snapshot
            .items
            .len()
            .saturating_mul(32)
            .saturating_add(snapshot.display_items.len().saturating_mul(8))
            .saturating_add(display_nodes.saturating_mul(10))
            .saturating_add(max_depth)
            .saturating_add(4_096)
            .max(4_096);
        ListBudget {
            max_items,
            max_display_items,
            max_utf8_bytes,
            max_staging_units,
        }
    }
}
impl KeyedSelectableListContent {
    /// Borrow through the entire preflight. Every Err retains all caller inputs,
    /// including Unknown trees whose Drop may have ordinary dynamic behavior.
    pub fn new(
        name: impl Into<String>,
        s: &KeyedListSnapshot,
        rows: &mut Vec<ListRowDisplay>,
        budget: ListBudget,
    ) -> Result<Self, ListContentError> {
        let mut c = Self {
            name: name.into(),
            model: KeyedList::new(
                KeyedListSnapshot {
                    dataset: s.dataset,
                    items: vec![],
                    display_items: vec![],
                },
                budget,
            )?,
            view: ListView::new(),
            children: vec![],
            registered: BTreeMap::new(),
            exposures: BTreeMap::new(),
            next: 0,
            mounted: false,
            window_active: true,
            disabled: false,
            needs_exposure: true,
            activity_epoch: 0,
            exhausted: false,
            validation_cache: ListValidationCache::new(),
            custom_slots: Vec::new(),
            last_intent: None,
            row_auxiliary_actions: BTreeMap::new(),
            row_progress: BTreeMap::new(),
            last_row_action: None,
            navigation_reveal: None,
            slot_metrics_cache: None,
            last_hovered_content_row: None,
            last_reduced_motion: false,
        };
        let p = c.prepare(s, rows, (0, 0))?;
        let mut range = actions::reserve_mounts(p.mounts).ok_or(ListContentError::MountCapacity)?;
        c.commit(p, std::mem::take(rows), &mut range);
        Ok(c)
    }
    /// Use the shared navigation row geometry without exposing collection state.
    pub fn set_navigation_layout(&mut self, value: bool) {
        self.view.set_navigation_layout(value);
        self.slot_metrics_cache = None;
    }
    pub fn with_compact(mut self, compact: bool) -> Self {
        self.view.set_compact(compact);
        self
    }
    pub fn set_compact(&mut self, compact: bool) {
        if self.view.compact() != compact {
            self.view.set_compact(compact);
            self.view.invalidate_list_layout(&self.model);
            self.slot_metrics_cache = None;
        }
    }
    pub fn compact(&self) -> bool {
        self.view.compact()
    }
    /// Use the shared navigation selection treatment.
    pub fn set_navigation_selection_fill_only(&mut self, value: bool) {
        self.view.set_navigation_selection_fill_only(value);
    }
    /// Opt list rows into emitting [`ListIntentKind::Activated`] on mouse click.
    pub fn set_activate_on_click(&mut self, activate: bool) {
        self.view.set_activate_on_click(activate);
    }
    /// Opt list rows into a fixed trailing context-menu action button (e.g. `…`).
    /// Clicking it opens the row's bound context menu without selecting or activating the row.
    pub fn set_trailing_context_action(&mut self, action: Option<ListTrailingAction>) {
        self.view.set_trailing_action(action);
        self.slot_metrics_cache = None;
    }
    pub fn trailing_context_action(&self) -> Option<&ListTrailingAction> {
        self.view.trailing_action()
    }
    pub fn trailing_action_rect_for_row(&self, row_id: ComponentId) -> Option<Rect> {
        if !self.available() {
            return None;
        }
        let idx = self
            .children
            .iter()
            .position(|child| child.id() == row_id)?;
        self.view.trailing_action_rect_for_id(idx)
    }
    /// Replace trailing controls on busy rows with a non-interactive spinner.
    /// Each value is the localized status announced on the row. Passing an
    /// empty map restores the configured actions without changing selection.
    pub fn set_row_progress(&mut self, labels: BTreeMap<K, String>) {
        self.row_progress = labels;
        self.sync_row_progress();
        self.slot_metrics_cache = None;
    }
    fn sync_row_progress(&mut self) {
        let busy = self
            .model
            .snapshot()
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| self.row_progress.contains_key(&item.key).then_some(i))
            .collect();
        self.view.set_progress_rows(busy);
    }
    /// Set generic per-row direct auxiliary actions (e.g. direct pin/toggle icon)
    /// keyed by `ListItemKey`. Passing an empty map removes all auxiliary slots.
    pub fn set_row_auxiliary_actions(&mut self, actions: BTreeMap<K, ListRowAction>) {
        self.row_auxiliary_actions = actions;
        self.sync_row_auxiliary_actions();
        self.slot_metrics_cache = None;
    }
    fn sync_row_auxiliary_actions(&mut self) {
        let items = self.model.snapshot().items.as_slice();
        let mut by_idx = Vec::with_capacity(items.len());
        for item in items {
            by_idx.push(self.row_auxiliary_actions.get(&item.key).cloned());
        }
        self.view.set_row_auxiliary_actions(by_idx);
    }
    pub fn auxiliary_action_rect_for_row(&self, row_id: ComponentId) -> Option<Rect> {
        if !self.available() {
            return None;
        }
        let idx = self
            .children
            .iter()
            .position(|child| child.id() == row_id)?;
        self.view.auxiliary_action_rect_for_id(idx)
    }
    pub(super) fn is_row_auxiliary_part(&self, part: usize) -> bool {
        (part & AUXILIARY_ACTION_PART_BIT) != 0
    }
    fn row_action_intent_is_current(&self, i: &ListRowActionIntent) -> bool {
        self.available()
            && Arc::ptr_eq(&i.origin, &self.model.view_identity())
            && self.model.snapshot().dataset == i.dataset
            && self.activity_epoch == i.activity_epoch
            && self.model.revision() == i.model_revision
            && self
                .exposures
                .get(&i.key)
                .is_some_and(|e| e.incarnation == i.incarnation && e.token == i.exposure)
            && self
                .row_auxiliary_actions
                .get(&i.key)
                .is_some_and(|a| !a.disabled && a.id == i.action_id)
    }
    fn build_row_action_intent(&self, key: K, action_id: String) -> Option<ListRowActionIntent> {
        let e = self.exposures.get(&key)?;
        Some(ListRowActionIntent {
            origin: self.model.view_identity(),
            dataset: self.model.snapshot().dataset,
            key,
            action_id,
            incarnation: e.incarnation,
            exposure: e.token,
            activity_epoch: self.activity_epoch,
            model_revision: self.model.revision(),
        })
    }
    pub(super) fn trailing_action_hit(&self, point: Point) -> Option<(ComponentId, Rect)> {
        if !self.available() {
            return None;
        }
        let (idx, rect) = self.view.trailing_action_hit_id(point)?;
        let row_id = self.children.get(idx)?.id();
        Some((row_id, rect))
    }
    pub(super) fn trailing_action_target_for_part(
        &self,
        part: usize,
    ) -> Option<(ComponentId, Rect)> {
        if (part & TRAILING_ACTION_PART_BIT) == 0 || !self.publishable() {
            return None;
        }
        let base_token = part & !TRAILING_ACTION_PART_BIT;
        let (&key, _) = self.exposures.iter().find(|(_, e)| e.token == base_token)?;
        let idx = self.model.item_index(key)?;
        let rect = self.view.trailing_action_rect_for_id(idx)?;
        let row_id = self.children.get(idx)?.id();
        Some((row_id, rect))
    }
    pub(super) fn set_active_trailing_row_id(&mut self, row_id: Option<ComponentId>) {
        let idx =
            row_id.and_then(|target| self.children.iter().position(|child| child.id() == target));
        self.view.set_active_trailing_id(idx);
    }
    /// Current exposed semantic identity for a visible row key.
    pub fn semantic_part_for_key(&self, key: K) -> Option<usize> {
        let token = self.exposures.get(&key)?.token;
        self.semantic_parts()
            .iter()
            .any(|part| part.index == token)
            .then_some(token)
    }
    /// Resolve a current exposed semantic identity without assuming row order.
    pub fn key_for_semantic_part(&self, part: usize) -> Option<K> {
        if !self
            .semantic_parts()
            .iter()
            .any(|current| current.index == part)
        {
            return None;
        }
        self.exposures
            .iter()
            .find_map(|(key, exposure)| (exposure.token == part).then_some(*key))
    }
    pub fn model(&self) -> &KeyedList {
        &self.model
    }
    pub fn selected_key(&self) -> Option<K> {
        self.validate_all_cached().ok()?;
        self.model.selected_key()
    }
    /// Last keyboard-navigation reveal attempt on this original owner. A new
    /// request or revoked focus clears it; planner refusal is retained verbatim.
    pub fn navigation_reveal_result(&self) -> Option<Result<HostRevealOutcome, HostRevealError>> {
        self.navigation_reveal
    }
    // Unlike semantic_parts, this original mount identity includes offscreen rows.
    pub(super) fn focused_row_id(&self) -> Option<ComponentId> {
        let key = self.focused_key()?;
        self.registered.get(&key).map(|(id, _)| *id)
    }
    pub fn focused_key(&self) -> Option<K> {
        self.available()
            .then(|| self.view.focused_keyed(&self.model))
            .flatten()
    }
    pub fn select_key(&mut self, k: K) -> Result<bool, ListContentError> {
        self.validate_all_cached()?;
        Ok(self.model.select_key(k))
    }
    pub fn clear_selection(&mut self) -> Result<bool, ListContentError> {
        self.validate_all_cached()?;
        Ok(self.model.clear_selection())
    }
    pub fn replace_keyed(
        &mut self,
        s: &KeyedListSnapshot,
        rows: &mut Vec<ListRowDisplay>,
    ) -> Result<(), ListContentError> {
        self.structure()?;
        if self.mounted {
            return Err(ListContentError::HostTransactionRequired);
        }
        let p = self.prepare(s, rows, (0, 0))?;
        let mut range = actions::reserve_mounts(p.mounts).ok_or(ListContentError::MountCapacity)?;
        self.commit(p, std::mem::take(rows), &mut range);
        Ok(())
    }
    fn structure(&self) -> Result<(), ListContentError> {
        let res = self.structure_impl();
        if res.is_err() {
            self.validation_cache.mark_dirty();
        }
        res
    }
    fn structure_impl(&self) -> Result<(), ListContentError> {
        if self.children.len() != self.model.original().count
            || self.registered.len() != self.children.len()
        {
            return Err(ListContentError::InvalidStructure);
        }
        for (item, c) in self.model.snapshot().items.iter().zip(&self.children) {
            let Some((id, owner)) = self.registered.get(&item.key) else {
                return Err(ListContentError::InvalidStructure);
            };
            let Some(slot) = c.component::<ListRowSlot>() else {
                return Err(ListContentError::InvalidStructure);
            };
            if c.id() != *id
                || !Arc::ptr_eq(owner, &slot.owner)
                || slot.children.len() != usize::from(slot.display.is_some())
                || slot.children.first().map(Content::id) != slot.display
            {
                return Err(ListContentError::InvalidStructure);
            }
        }
        Ok(())
    }
    fn passive(
        &self,
        c: &Content,
        key: K,
        validate: bool,
        depth: usize,
    ) -> Result<(usize, usize), ListContentError> {
        let limit = self.model.budget().max_staging_units;
        if depth > limit {
            return Err(ListContentError::BudgetExceeded {
                kind: "depth",
                key: Some(key),
                child: Some(c.id()),
            });
        }
        let p = &*c.component;
        if p.interactive()
            || p.focusable()
            || p.text_surface().is_some()
            || p.text_input_snapshot().is_some()
            || p.reading_scroll_source()
            || p.composing()
            || p.overlay_scope().is_some()
            || p.overlay_open()
            || p.overlay_presented()
        {
            return Err(ListContentError::InteractiveDisplay { key, child: c.id() });
        }
        if precheck_dispatch::table_transaction_compatibility(p)
            != TableTransactionCompatibility::StableHooks
        {
            return Err(ListContentError::UnknownTransactionHooks { child: c.id() });
        }
        if validate {
            p.validate()?;
        }
        let sem = p.semantics();
        let mut units = 1;
        let mut bytes = add(
            add(sem.name.len(), sem.value.as_ref().map_or(0, String::len))?,
            sem.description.as_ref().map_or(0, String::len),
        )?;
        for child in p.children() {
            let (n, b) = self.passive(child, key, validate, add(depth, 1)?)?;
            units = add(units, n)?;
            bytes = add(bytes, b)?;
            if units > limit {
                return Err(ListContentError::BudgetExceeded {
                    kind: "nodes",
                    key: Some(key),
                    child: Some(child.id()),
                });
            }
        }
        Ok((units, bytes))
    }
    fn traversal(&self) -> Result<(), ListContentError> {
        self.structure()?;
        for (item, c) in self.model.snapshot().items.iter().zip(&self.children) {
            self.passive(c, item.key, false, 1)?;
        }
        Ok(())
    }
    fn traversal_cached(&self) -> Result<(), ListContentError> {
        let revision = self.model.revision();
        if self.validation_cache.is_traversal_clean(revision) {
            return Ok(());
        }
        self.traversal()?;
        self.validation_cache.mark_traversal_clean(revision);
        Ok(())
    }
    fn validate_all_cached(&self) -> Result<(), ListContentError> {
        let revision = self.model.revision();
        if self.validation_cache.is_full_clean(revision) {
            if !self.custom_slots.is_empty() {
                let items = &self.model.snapshot().items;
                for &idx in &self.custom_slots {
                    let Some(c) = self.children.get(idx) else {
                        self.validation_cache.mark_dirty();
                        return Err(ListContentError::InvalidStructure);
                    };
                    let Some(item) = items.get(idx) else {
                        self.validation_cache.mark_dirty();
                        return Err(ListContentError::InvalidStructure);
                    };
                    if let Err(err) = self.passive(c, item.key, true, 1) {
                        self.validation_cache.mark_dirty();
                        return Err(err);
                    }
                }
            }
            return Ok(());
        }
        self.validate_all()?;
        self.validation_cache.mark_full_clean(revision);
        Ok(())
    }
    fn validate_all(&self) -> Result<(), ListContentError> {
        self.structure()?;
        let mut ids = BTreeSet::new();
        for (item, c) in self.model.snapshot().items.iter().zip(&self.children) {
            self.passive(c, item.key, true, 1)?;
            c.ids(&mut ids)?;
        }
        Ok(())
    }
    fn old_display(&self, key: K) -> Option<&Content> {
        self.children
            .get(self.model.item_index(key)?)?
            .component::<ListRowSlot>()?
            .children
            .first()
    }
    fn target<'a>(&'a self, key: K, u: &'a ListDisplayUpdate, same: bool) -> Option<&'a Content> {
        match u {
            ListDisplayUpdate::Replace(c) => Some(c),
            ListDisplayUpdate::Keep if same => self.old_display(key),
            _ => None,
        }
    }
    fn limit(&self, units: usize, bytes: usize) -> Result<(), ListContentError> {
        let b = self.model.budget();
        if units > b.max_staging_units {
            return Err(ListContentError::BudgetExceeded {
                kind: "staging",
                key: None,
                child: None,
            });
        }
        if bytes > b.max_utf8_bytes {
            return Err(ListContentError::BudgetExceeded {
                kind: "utf8",
                key: None,
                child: None,
            });
        }
        Ok(())
    }
    fn plan_exposures(
        &self,
        s: &KeyedListSnapshot,
        inc: &[u64],
        reuse: bool,
    ) -> Result<(BTreeMap<K, Exposure>, usize), ListContentError> {
        let mut next = self.next;
        let mut map = BTreeMap::new();
        let display_set: std::collections::HashSet<K> = s.display_items.iter().copied().collect();
        // All V capacity is checked before constructing the first replacement.
        let needed = s
            .items
            .iter()
            .zip(inc)
            .filter(|(i, n)| {
                display_set.contains(&i.key)
                    && (!reuse
                        || self
                            .exposures
                            .get(&i.key)
                            .is_none_or(|e| e.incarnation != **n))
            })
            .count();
        self.next
            .checked_add(needed)
            .ok_or(ListContentError::TokenCapacity)?;
        for (item, incarnation) in s.items.iter().zip(inc) {
            if !display_set.contains(&item.key) {
                continue;
            }
            let exposure = if reuse {
                self.exposures
                    .get(&item.key)
                    .filter(|e| e.incarnation == *incarnation)
                    .copied()
            } else {
                None
            };
            map.insert(
                item.key,
                exposure.unwrap_or_else(|| {
                    next += 1;
                    Exposure {
                        token: next,
                        incarnation: *incarnation,
                    }
                }),
            );
        }
        Ok((map, next))
    }
    fn prepare(
        &self,
        s: &KeyedListSnapshot,
        rows: &[ListRowDisplay],
        extra: (usize, usize),
    ) -> Result<Prepared, ListContentError> {
        self.structure()?;
        if self.exhausted {
            return Err(ListContentError::TokenCapacity);
        }
        if rows.len() != s.items.len() || rows.iter().zip(&s.items).any(|(a, b)| a.key != b.key) {
            return Err(ListContentError::InvalidDisplays);
        }
        let same = s.dataset == self.model.dataset_key();
        // Deterministic simultaneous structural peak, never Table R*C.
        let mut units = add(
            extra.0,
            add(
                mul(add(s.items.len(), self.children.len())?, 12)?,
                mul(s.display_items.len(), 5)?,
            )?,
        )?;
        let mut bytes = add(extra.1, self.name.len())?;
        for item in self.model.snapshot().items.iter().chain(&s.items) {
            bytes = add(bytes, mul(item.name.capacity(), 3)?)?;
        }
        for (item, c) in self.model.snapshot().items.iter().zip(&self.children) {
            let (n, b) = self.passive(c, item.key, false, 1)?;
            units = add(units, n)?;
            bytes = add(bytes, b)?;
        }
        let mut nodes = rows.len();
        for row in rows {
            if same
                && self
                    .registered
                    .get(&row.key)
                    .is_some_and(|(id, _)| *id != row.row_id)
            {
                return Err(ListContentError::RowIdentityChanged { key: row.key });
            }
            if let Some(c) = self.target(row.key, &row.display, same) {
                let (n, b) = self.passive(c, row.key, false, 2)?;
                nodes = add(nodes, n)?;
                units = add(units, mul(n, 5)?)?;
                bytes = add(bytes, mul(b, 2)?)?;
            }
        }
        units = add(units, mul(nodes, 2)?)?;
        self.limit(units, bytes)?;
        self.validate_all()?;
        let mut ids = BTreeSet::new();
        for row in rows {
            if !ids.insert(row.row_id) {
                return Err(CompositionError::DuplicateId(row.row_id).into());
            }
            if let Some(c) = self.target(row.key, &row.display, same) {
                self.passive(c, row.key, true, 2)?;
                c.ids(&mut ids)?;
            }
        }
        let model = self.model.prepare_list_replace(s.clone())?;
        let publish = self.mounted && self.window_active && !self.disabled;
        let (exposures, next) = if publish {
            self.plan_exposures(s, &model.incarnations, same && !self.needs_exposure)?
        } else {
            (BTreeMap::new(), self.next)
        };
        let mut mounts = 0;
        if self.mounted {
            let mut target_rows = std::collections::HashMap::new();
            if same {
                target_rows.reserve(rows.len());
                for r in rows {
                    target_rows.insert(r.key, r);
                }
            }
            for (item, c) in self.model.snapshot().items.iter().zip(&self.children) {
                let target_row = same.then(|| target_rows.get(&item.key).copied()).flatten();
                let retained = target_row.is_some();
                let kept = target_row.is_some_and(|r| matches!(r.display, ListDisplayUpdate::Keep));
                if !retained {
                    mounts = add(mounts, 1)?;
                }
                if !kept
                    && let Some(d) = c
                        .component::<ListRowSlot>()
                        .and_then(|w| w.children.first())
                {
                    mounts = add(mounts, self.passive(d, item.key, false, 2)?.0)?;
                }
            }
        }
        for row in rows {
            let new = !(same && self.registered.contains_key(&row.key));
            if new {
                mounts = add(mounts, 1 + usize::from(self.mounted))?;
            }
            if self.mounted
                && let Some(c) = self.target(row.key, &row.display, same)
                && (new || matches!(row.display, ListDisplayUpdate::Replace(_)))
            {
                mounts = add(mounts, self.passive(c, row.key, false, 2)?.0)?;
            }
        }
        let view = self.view.prepare_list_update(&self.model, &model);
        Ok(Prepared {
            model,
            view,
            exposures,
            next,
            ids,
            mounts,
        })
    }
    fn commit(&mut self, p: Prepared, rows: Vec<ListRowDisplay>, range: &mut actions::MountRange) {
        let same = self.model.dataset_key() == p.model_dataset();
        let mut old: BTreeMap<K, Content> = self
            .model
            .snapshot()
            .items
            .iter()
            .map(|i| i.key)
            .zip(std::mem::take(&mut self.children))
            .collect();
        let mut discarded = Vec::new();
        let mut custom_slots = Vec::new();
        self.registered.clear();
        for row in rows {
            let retained = if same { old.remove(&row.key) } else { None };
            let new = retained.is_none();
            let mut wrapper = retained.unwrap_or_else(|| {
                Content::new_with_mount(
                    row.row_id,
                    ListRowSlot {
                        owner: Arc::new(()),
                        display: None,
                        children: vec![],
                        ink: None,
                        arranged: false,
                        content_hovered: false,
                    },
                    range.take(),
                )
            });
            let slot = wrapper
                .component_mut::<ListRowSlot>()
                .expect("preflight slot");
            let display = match row.display {
                ListDisplayUpdate::Keep if same => slot.children.pop(),
                ListDisplayUpdate::Replace(mut c) => {
                    c.suppress_semantics();
                    if self.mounted && !new {
                        c.lifecycle_reserved(Lifecycle::Mounted, range);
                        c.refresh_activity(self.window_active);
                    }
                    Some(c)
                }
                _ => None,
            };
            discarded.append(&mut slot.children);
            slot.display = display.as_ref().map(Content::id);
            slot.children = display.into_iter().collect();
            slot.ink = None;
            slot.arranged = false;
            if slot.display.is_some() {
                custom_slots.push(self.children.len());
            }
            self.registered
                .insert(row.key, (row.row_id, slot.owner.clone()));
            wrapper.suppress_semantics();
            if self.mounted && new {
                wrapper.lifecycle_reserved(Lifecycle::Mounted, range);
                wrapper.refresh_activity(self.window_active);
            }
            self.children.push(wrapper);
        }
        if self.mounted {
            for mut c in discarded {
                c.lifecycle_reserved(Lifecycle::Unmounted, range);
            }
            for mut c in old.into_values() {
                c.lifecycle_reserved(Lifecycle::Unmounted, range);
            }
        }
        self.model.commit_list_replace(p.model);
        self.exposures = p.exposures;
        self.next = p.next;
        self.needs_exposure = !(self.mounted && self.window_active && !self.disabled);
        self.view = p.view;
        self.last_intent = None;
        self.last_row_action = None;
        self.sync_row_progress();
        self.sync_row_auxiliary_actions();
        self.custom_slots = custom_slots;
        self.validation_cache.mark_full_clean(self.model.revision());
        self.slot_metrics_cache = None;
        for (item, c) in self.model.snapshot().items.iter().zip(&mut self.children) {
            c.set_composition_active(self.model.display_ordinal(item.key).is_some());
        }
        debug_assert!(range.exhausted());
    }
    fn revoke(&mut self) {
        if let Some(prev) = self.last_hovered_content_row.take()
            && let Some(child) = self.children.get_mut(prev)
        {
            if let Some(slot) = child.component_mut::<ListRowSlot>() {
                slot.content_hovered = false;
            }
            child.reset_marquee_subtree();
        }
        self.navigation_reveal = None;
        self.slot_metrics_cache = None;
        self.exposures.clear();
        self.needs_exposure = true;
        self.view.blur();
        self.view.clear_auxiliary_press();
        self.view.invalidate_list_layout(&self.model);
        self.last_intent = None;
        self.last_row_action = None;
        if let Some(n) = self.activity_epoch.checked_add(1) {
            self.activity_epoch = n;
        } else {
            self.exhausted = true;
        }
    }
    /// Fallible full-V capacity reservation after mount/activity/enable. Failure
    /// leaves authorization withdrawn and never publishes a partial token map.
    pub fn prepare_exposure(&mut self) -> Result<(), ListContentError> {
        self.validate_all_cached()?;
        if self.exhausted {
            return Err(ListContentError::TokenCapacity);
        }
        if !self.needs_exposure || !self.mounted || !self.window_active || self.disabled {
            return Ok(());
        }
        self.next
            .checked_add(self.model.display_indices().len())
            .ok_or(ListContentError::TokenCapacity)?;
        let inc = (0..self.model.original().count)
            .map(|i| self.model.item_incarnation(i).expect("validated model"))
            .collect::<Vec<_>>();
        let (map, next) = self.plan_exposures(self.model.snapshot(), &inc, false)?;
        self.exposures = map;
        self.next = next;
        self.needs_exposure = false;
        Ok(())
    }
    pub fn set_disabled(&mut self, value: bool) -> Result<bool, ListContentError> {
        self.validate_all_cached()?;
        if self.disabled == value {
            return Ok(false);
        }
        self.activity_epoch
            .checked_add(1)
            .ok_or(ListContentError::TokenCapacity)?;
        self.revoke();
        self.disabled = value;
        self.view.set_disabled(value);
        Ok(true)
    }
    fn publishable(&self) -> bool {
        self.mounted
            && self.window_active
            && !self.exhausted
            && !self.needs_exposure
            && self.validate_all_cached().is_ok()
    }
    fn available(&self) -> bool {
        self.publishable() && !self.disabled
    }
    pub fn intent_is_current(&self, i: &ListIntent) -> bool {
        self.available()
            && Arc::ptr_eq(&i.origin, &self.model.view_identity())
            && i.dataset == self.model.dataset_key()
            && i.activity_epoch == self.activity_epoch
            && self
                .exposures
                .get(&i.key)
                .is_some_and(|e| e.token == i.exposure && e.incarnation == i.incarnation)
    }
    fn emit(&mut self, key: K, kind: ListIntentKind) {
        self.last_intent = self.exposures.get(&key).map(|e| ListIntent {
            origin: self.model.view_identity(),
            dataset: self.model.dataset_key(),
            key,
            incarnation: e.incarnation,
            exposure: e.token,
            activity_epoch: self.activity_epoch,
            model_revision: self.model.revision(),
            selected_key: self.model.selected_key(),
            kind,
        });
    }
    fn response(&mut self, event: CollectionEvent, before: Option<K>) -> ContentResponse {
        if let CollectionEvent::Activated(i) = event {
            if let Some(k) = self.model.item_key(i) {
                self.emit(k, ListIntentKind::Activated);
            }
        } else if self.model.selected_key() != before
            && let Some(k) = self.model.selected_key()
        {
            self.emit(k, ListIntentKind::SelectionChanged);
        }
        ContentResponse {
            consumed: event != CollectionEvent::Ignored,
            changed: matches!(
                event,
                CollectionEvent::Changed | CollectionEvent::Activated(_)
            ),
            activated: matches!(event, CollectionEvent::Activated(_)),
            ..Default::default()
        }
    }
    fn slot_metrics_key(&self, text: &mut dyn ButtonTextRenderer, width: f32) -> ListMetricsKey {
        (
            width.max(0.).to_bits(),
            text.resolved_font_size(proposal::TextRole::UiBody)
                .to_bits(),
            text.backing_scale().to_bits(),
            Arc::as_ptr(&self.model.view_identity()) as usize,
            self.model.revision(),
            self.disabled,
            self.view.compact(),
            self.view.navigation_layout(),
        )
    }
    fn measured(&mut self, text: &mut dyn ButtonTextRenderer, a: Size) -> Vec<Option<Size>> {
        let w = self
            .view
            .effective_content_width(&mut TextAdapter(text), a.width);
        let mut sizes = vec![None; self.children.len()];
        for &idx in self.model.display_indices() {
            sizes[idx] = self.children[idx]
                .component_mut::<ListRowSlot>()
                .and_then(|slot| slot.children.first_mut())
                .map(|c| c.measure(text, Size::new(w, a.height)).size);
        }
        sizes
    }
}
impl Prepared {
    fn model_dataset(&self) -> D {
        self.model.snapshot.dataset
    }
}
impl KeyedSelectableListContent {
    pub(super) fn prepare_keyed_list_action(
        &self,
        request: ComponentActionRequest<'_>,
    ) -> ActionPreparation {
        action_preparation::prepare_original(
            self,
            request,
            Self::decide_action,
            Self::apply_action,
            |d| {
                let focus = if d.auxiliary_press.is_some()
                    || d.auxiliary_blocked
                    || d.auxiliary_trigger.is_some()
                {
                    PreparedActionFocus::None
                } else if d.response.consumed {
                    PreparedActionFocus::Owner
                } else {
                    PreparedActionFocus::None
                };
                (d.response, focus)
            },
        )
    }
}
impl Component for KeyedSelectableListContent {
    fn host_reveal_passthrough(&self) -> bool {
        self.publishable() && self.view.layout_keyed(&self.model).is_some()
    }
    fn host_reveal_local_clip(&self) -> Option<Rect> {
        if !self.publishable() {
            return None;
        }
        self.view
            .layout_keyed(&self.model)
            .map(|layout| layout.frame)
    }

    fn fixed_slots(&self) -> bool {
        true
    }
    fn interactive(&self) -> bool {
        true
    }
    fn validate(&self) -> Result<(), CompositionError> {
        self.validate_all_cached()
            .map_err(|_| CompositionError::InvalidSlotCount)
    }
    fn children(&self) -> &[Content] {
        if self.traversal_cached().is_ok() {
            &self.children
        } else {
            &[]
        }
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        self.traversal_cached().is_ok().then(|| {
            self.validation_cache.mark_dirty();
            &mut self.children
        })
    }
    fn focusable(&self) -> bool {
        self.available() && !self.model.display_indices().is_empty()
    }
    fn window_active_changed(&mut self, active: bool) {
        if self.window_active != active {
            if !active {
                self.revoke();
            }
            self.window_active = active;
            self.view.set_window_active(active);
        }
    }
    // Clip-only presentation changes never revoke logical identity or focus.
    fn lifecycle(&mut self, event: Lifecycle) {
        self.revoke();
        self.mounted = event == Lifecycle::Mounted;
    }
    fn set_focus(&mut self, focused: bool, keyboard: bool) {
        if !focused {
            self.navigation_reveal = None;
            self.view.blur();
            if let Some(prev) = self.last_hovered_content_row.take()
                && let Some(child) = self.children.get_mut(prev)
            {
                if let Some(slot) = child.component_mut::<ListRowSlot>() {
                    slot.content_hovered = false;
                }
                child.reset_marquee_subtree();
            }
        } else if self.available() {
            if let Some(k) = self.view.focused_keyed(&self.model) {
                self.view.focus_item_keyed(k, keyboard, &self.model);
            } else {
                self.view.focus_keyed(keyboard, &self.model);
            }
        }
    }
    fn accessibility_focus_requested(&self) -> bool {
        true
    }
    fn action_kinds(&self, _: &ContentResponse) -> Vec<ContentActionKind> {
        if self.last_intent.is_some() || self.last_row_action.is_some() {
            vec![ContentActionKind::Activate]
        } else {
            vec![]
        }
    }
    fn action_payload(&self, _: ContentActionKind) -> Option<ContentActionPayload> {
        if let Some(action) = self.last_row_action.clone() {
            Some(ContentActionPayload::ListRowAction(action))
        } else {
            self.last_intent
                .clone()
                .map(ContentActionPayload::ListIntent)
        }
    }
    fn action_payload_current(&self, p: &ContentActionPayload) -> bool {
        match p {
            ContentActionPayload::ListIntent(i) => self.intent_is_current(i),
            ContentActionPayload::ListRowAction(i) => self.row_action_intent_is_current(i),
            _ => true,
        }
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, a: Size) -> MeasuredChild {
        if self.validate_all_cached().is_err() {
            return MeasuredChild::new(Size::default());
        }
        let key = self.slot_metrics_key(text, a.width);
        let sizes = self.measured(text, a);
        let has_custom = sizes.iter().any(Option::is_some);
        self.slot_metrics_cache = Some((key, a.height, has_custom, sizes.clone()));
        MeasuredChild::new(self.view.measure_content_keyed(
            &mut TextAdapter(text),
            &self.model,
            a.width,
            &sizes,
        ))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, f: Rect, c: Rect) {
        for child in &mut self.children {
            if let Some(slot) = child.component_mut::<ListRowSlot>() {
                slot.arranged = false;
            }
        }
        if self.prepare_exposure().is_err() {
            self.view.invalidate_list_layout(&self.model);
            return;
        }
        let key = self.slot_metrics_key(text, f.size.width);
        // Single-pass handoff only: consume the pending measurement from this
        // pass so subsequent renders with updated text renderers re-measure.
        let sizes = if let Some((cached_key, cached_height, has_custom, cached)) =
            self.slot_metrics_cache.take()
            && cached_key == key
            && (!has_custom
                || cached_height >= 1e8
                || !cached_height.is_finite()
                || cached_height.max(0.).to_bits() == f.size.height.max(0.).to_bits())
        {
            cached
        } else {
            self.measured(text, f.size)
        };
        self.view
            .arrange_content_keyed(&mut TextAdapter(text), &self.model, f, Some(c), &sizes);
        let Some(layout) = self.view.layout_keyed(&self.model) else {
            return;
        };
        let layout = layout.clone();
        let clip = c.intersection(&f).unwrap_or_default();
        for (ordinal, row) in layout.items.iter().enumerate() {
            let wrapper = &mut self.children[row.id];
            wrapper.frame = row.frame;
            wrapper.clip = clip;
            if let Some(slot) = wrapper.component_mut::<ListRowSlot>()
                && let Some(child) = slot.children.first_mut()
                && let Some(frame) = self.view.list_content_frame_at(ordinal)
            {
                child.arrange(
                    text,
                    frame,
                    clip.intersection(&row.frame).unwrap_or_default(),
                );
                slot.arranged = true;
            }
        }
    }
    fn paint(
        &mut self,
        s: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        _: Rect,
        _: Rect,
        t: ContentTheme,
    ) {
        if !self.mounted || self.exhausted || self.validate_all_cached().is_err() {
            return;
        }
        let surface = t.surface_declared.then_some(t.surface());
        self.last_reduced_motion = text.motion_context().is_some_and(|m| m.reduced_motion);
        let hovered_content = self.view.hovered_content_row_id();
        if self.last_hovered_content_row != hovered_content {
            if let Some(prev) = self.last_hovered_content_row.take()
                && let Some(child) = self.children.get_mut(prev)
            {
                if let Some(slot) = child.component_mut::<ListRowSlot>() {
                    slot.content_hovered = false;
                }
                child.reset_marquee_subtree();
            }
            self.last_hovered_content_row = hovered_content;
        }
        self.view
            .paint_content_keyed(s, &mut TextAdapter(text), &self.model, t.palette, surface);
        let visible_range = self.view.visible_row_range();
        let display_indices = self.model.display_indices();
        for ordinal in visible_range {
            if let Some(&item_idx) = display_indices.get(ordinal)
                && let Some(w) = self
                    .children
                    .get_mut(item_idx)
                    .and_then(|c| c.component_mut::<ListRowSlot>())
            {
                w.ink = self.view.list_row_ink_at(ordinal, t.palette, surface);
                w.content_hovered = hovered_content == Some(item_idx);
            }
        }
    }
    fn semantic_hidden(&self) -> bool {
        self.validate_all_cached().is_err()
            || self
                .view
                .layout_keyed(&self.model)
                .is_none_or(|l| l.visible.is_none())
    }
    fn pointer_regions(&self, _: Rect, _: Rect) -> Vec<Rect> {
        if !self.available() {
            return vec![];
        }
        self.view
            .layout_keyed(&self.model)
            .map(|l| l.items.iter().filter_map(|r| r.visible).collect())
            .unwrap_or_default()
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(ContentRole::List, &self.name);
        s.disabled = !self.available();
        s
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        if !self.publishable() {
            return vec![];
        }
        let Some(l) = self.view.layout_keyed(&self.model) else {
            return vec![];
        };
        let trailing_spec = self.view.trailing_action();
        let mut out =
            Vec::with_capacity(l.items.len() * if trailing_spec.is_some() { 2 } else { 1 });
        for row in &l.items {
            let Some(frame) = row
                .visible
                .filter(|v| v.size.width > 0. && v.size.height > 0.)
            else {
                continue;
            };
            let Some(item) = self.model.snapshot().items.get(row.id) else {
                continue;
            };
            let Some(e) = self.exposures.get(&item.key) else {
                continue;
            };
            let mut semantics = ContentSemantics::new(ContentRole::ListItem, &item.name);
            semantics.value = self.row_progress.get(&item.key).cloned();
            semantics.selected = self.model.selected_key() == Some(item.key);
            semantics.disabled = self.disabled;
            out.push(SemanticPart {
                index: e.token,
                frame,
                focused: self.view.focused_keyed(&self.model) == Some(item.key),
                semantics,
            });
            if let Some(aux) = self.row_auxiliary_actions.get(&item.key)
                && let Some(aux_frame) = self.view.auxiliary_action_rect_for_id(row.id)
            {
                let mut aux_semantics = ContentSemantics::new(
                    ContentRole::Button,
                    format!("{}: {}", aux.accessible_name, item.name),
                );
                aux_semantics.disabled = self.disabled || aux.disabled;
                out.push(SemanticPart {
                    index: e.token | AUXILIARY_ACTION_PART_BIT,
                    frame: aux_frame,
                    focused: false,
                    semantics: aux_semantics,
                });
            }
            if let Some(spec) = trailing_spec
                && let Some(btn_frame) = self.view.trailing_action_rect_for_id(row.id)
            {
                let mut btn_semantics = ContentSemantics::new(
                    ContentRole::Button,
                    format!("{}: {}", spec.accessible_name, item.name),
                );
                btn_semantics.disabled = self.disabled;
                out.push(SemanticPart {
                    index: e.token | TRAILING_ACTION_PART_BIT,
                    frame: btn_frame,
                    focused: false,
                    semantics: btn_semantics,
                });
            }
        }
        out
    }
    fn semantic_part_parent(&self, part: usize) -> Option<usize> {
        if (part & TRAILING_ACTION_PART_BIT) != 0 {
            Some(part & !TRAILING_ACTION_PART_BIT)
        } else if (part & AUXILIARY_ACTION_PART_BIT) != 0 {
            Some(part & !AUXILIARY_ACTION_PART_BIT)
        } else {
            None
        }
    }
    fn semantic_part_is_auxiliary_action(&self, part: usize) -> bool {
        (part & (TRAILING_ACTION_PART_BIT | AUXILIARY_ACTION_PART_BIT)) != 0
    }
    fn semantic_part_help(&self, part: usize) -> Option<(&str, u64)> {
        if !self.last_reduced_motion
            || (part & (TRAILING_ACTION_PART_BIT | AUXILIARY_ACTION_PART_BIT)) != 0
        {
            return None;
        }
        let key = self
            .exposures
            .iter()
            .find_map(|(k, e)| (e.token == part).then_some(*k))?;
        let idx = self.model.item_index(key)?;
        if !self
            .children
            .get(idx)
            .is_some_and(Content::has_truncated_marquee_label)
        {
            return None;
        }
        let item = self.model.snapshot().items.get(idx)?;
        Some((item.name.as_str(), self.model.revision()))
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        self.last_intent = None;
        self.last_row_action = None;
        let Some(d) = self.decide_action(&action_preparation::OwnedActionRequest::Accessibility(
            part,
            action.clone(),
        )) else {
            return ContentResponse::default();
        };
        let r = d.response;
        self.apply_action(d);
        r
    }
    fn event(&mut self, e: &ContentEvent) -> ContentResponse {
        self.last_intent = None;
        self.last_row_action = None;
        if matches!(e, ContentEvent::PointerDown(_)) {
            let Some(d) =
                self.decide_action(&action_preparation::OwnedActionRequest::Pointer(e.clone()))
            else {
                return ContentResponse::default();
            };
            let r = d.response;
            self.apply_action(d);
            return r;
        }

        if matches!(e, ContentEvent::Cancel) {
            if let Some(prev) = self.last_hovered_content_row.take()
                && let Some(child) = self.children.get_mut(prev)
            {
                if let Some(slot) = child.component_mut::<ListRowSlot>() {
                    slot.content_hovered = false;
                }
                child.reset_marquee_subtree();
            }
            self.navigation_reveal = None;
            self.view.cancel();
            return ContentResponse::default();
        }
        if !self.available() {
            self.view.clear_auxiliary_press();
            return ContentResponse::default();
        }
        if let ContentEvent::PointerUp(p) = e
            && self.view.has_auxiliary_press()
        {
            if let Some((idx, action_id)) = self.view.finish_auxiliary_press(*p)
                && let Some(key) = self.model.item_key(idx)
                && let Some(intent) = self.build_row_action_intent(key, action_id)
            {
                self.last_row_action = Some(intent);
                return ContentResponse {
                    consumed: true,
                    changed: true,
                    activated: true,
                    ..Default::default()
                };
            }
            return ContentResponse::consumed(true);
        }
        let before = self.model.selected_key();
        let event = match e {
            ContentEvent::PointerMove(p) => {
                return ContentResponse {
                    changed: self.view.pointer_move_keyed(*p, &self.model),
                    ..Default::default()
                };
            }
            ContentEvent::PointerUp(p) => self.view.pointer_up_keyed(*p, &mut self.model),
            // The owning ContentHost moves focus between components on Tab.
            // ListView's catch-all key handling must not consume that traversal.
            ContentEvent::Key {
                key: ControlKey::Tab { .. },
                ..
            } => return ContentResponse::default(),
            ContentEvent::Key { key, down } => self.view.key_keyed(*key, *down, &mut self.model),
            _ => CollectionEvent::Ignored,
        };
        let mut r = self.response(event, before);
        r.capture_pointer = matches!(e, ContentEvent::PointerDown(_)) && r.consumed;
        r
    }
}

use super::collection_transaction::*;
#[derive(Clone, Copy, Debug)]
pub(super) struct ListNavigationReveal {
    owner: ComponentId,
    mount: u64,
    focus_epoch: u64,
    row: ComponentId,
    row_mount: u64,
    require_owner_focus: bool,
}
impl ContentHost {
    pub(super) fn queue_list_navigation_reveal(&mut self, owner: ComponentId) -> bool {
        if self.focused != Some(owner) {
            return false;
        }
        let Some(node) = self.scope().find_active(owner) else {
            return false;
        };
        let row = node
            .component::<KeyedSelectableListContent>()
            .and_then(KeyedSelectableListContent::focused_row_id)
            .or_else(|| {
                node.component::<DataTableContent>()
                    .and_then(DataTableContent::focused_row_id)
            });
        let Some(row) = row else {
            return false;
        };
        let mount = node.mount;
        let Some(row_mount) = self.scope().find_active(row).map(|n| n.mount) else {
            return false;
        };
        let owner_node = self.root.find_mut(owner).unwrap();
        if let Some(list) = owner_node.component_mut::<KeyedSelectableListContent>() {
            list.navigation_reveal = None;
        } else if let Some(table) = owner_node.component_mut::<DataTableContent>() {
            table.set_navigation_reveal(None);
        }
        self.list_navigation_reveal = Some(ListNavigationReveal {
            owner,
            mount,
            focus_epoch: self.focus_epoch,
            row,
            row_mount,
            require_owner_focus: true,
        });
        self.dirty = true;
        true
    }
    pub(super) fn reconcile_list_navigation_reveal(&mut self) {
        if self.list_navigation_reveal.is_some_and(|request| {
            !self.window_active
                || (request.require_owner_focus && self.focused != Some(request.owner))
                || self.focus_epoch != request.focus_epoch
                || self.scope().find_active(request.owner).is_none_or(|node| {
                    node.mount != request.mount || node.component.semantics().disabled
                })
                || self
                    .scope()
                    .find_active(request.row)
                    .is_none_or(|row| row.mount != request.row_mount)
        }) {
            self.list_navigation_reveal = None;
        }
    }
    // Consume only after normal layout has published the latest row frames.
    // Repeated keys coalesce into the latest original row identity. Keep that
    // identity across a layout becoming empty-clipped: ListView/DataTableView may
    // then clear its visual focus, but the planner must report the precise clip refusal.
    pub(super) fn apply_list_navigation_reveal(
        &mut self,
    ) -> Option<Result<HostRevealOutcome, HostRevealError>> {
        self.reconcile_list_navigation_reveal();
        let request = self.list_navigation_reveal.take()?;
        let result = self
            .plan_host_reveal(
                request.row,
                crate::ScrollRevealOptions {
                    animated: false,
                    ..Default::default()
                },
                &[],
                HostRevealBudget::default(),
            )
            .and_then(|plan| self.commit_host_reveal(plan));
        // Planning/commit invokes no callbacks: the authenticated owner is still
        // the same mount. Retain both precise refusals and complete outcomes.
        let owner_node = self.root.find_mut(request.owner).unwrap();
        if let Some(list) = owner_node.component_mut::<KeyedSelectableListContent>() {
            list.navigation_reveal = Some(result);
        } else if let Some(table) = owner_node.component_mut::<DataTableContent>() {
            table.set_navigation_reveal(Some(result));
        }
        Some(result)
    }
}

impl ContentHost {
    /// Move selection in a keyed list (`Up`/`Down`/`Home`/`End`) while keeping keyboard
    /// focus on another control (e.g. a paired search input), and schedule the real-layout
    /// host reveal planner so the selected row scrolls into view without assumed row heights.
    pub fn navigate_keyed_list_preserving_focus(
        &mut self,
        id: ComponentId,
        key: ControlKey,
    ) -> Result<Option<K>, ListContentError> {
        let Some(node) = self.scope().find_active(id) else {
            return Err(ListContentError::InvalidTarget(id));
        };
        let mount = node.mount;
        let Some(list) = node.component::<KeyedSelectableListContent>() else {
            return Err(ListContentError::InvalidTarget(id));
        };
        let display = list.model.snapshot().display_items.clone();
        if display.is_empty() {
            return Ok(None);
        }
        let current = list
            .selected_key()
            .and_then(|k| display.iter().position(|item| *item == k));
        let enabled = vec![true; display.len()];
        let next_idx = match key {
            ControlKey::Down => {
                match SearchNavigationKey::Next.step_index(current, &enabled, false) {
                    Some(i) => i,
                    None => return Ok(None),
                }
            }
            ControlKey::Up => {
                match SearchNavigationKey::Previous.step_index(current, &enabled, false) {
                    Some(i) => i,
                    None => return Ok(None),
                }
            }
            ControlKey::Home => 0,
            ControlKey::End => display.len() - 1,
            _ => return Ok(current.map(|i| display[i])),
        };
        let target_key = display[next_idx];
        let row = list.registered.get(&target_key).map(|(row_id, _)| *row_id);
        let row_mount = row.and_then(|r| self.scope().find_active(r).map(|n| n.mount));

        let list_mut = self
            .root
            .find_mut(id)
            .and_then(|node| node.component_mut::<KeyedSelectableListContent>())
            .ok_or(ListContentError::InvalidTarget(id))?;
        let changed = list_mut.select_key(target_key)?;
        if changed {
            self.reveal_clock.invalidate_input();
        }
        list_mut.navigation_reveal = None;
        if let (Some(row), Some(row_mount)) = (row, row_mount) {
            self.list_navigation_reveal = Some(ListNavigationReveal {
                owner: id,
                mount,
                focus_epoch: self.focus_epoch,
                row,
                row_mount,
                require_owner_focus: false,
            });
            self.dirty = true;
        }
        Ok(Some(target_key))
    }

    /// Publish selection without emitting an action or invalidating unchanged row
    /// geometry. Existing input plans are retired when the selection changes.
    pub fn set_keyed_list_selection(
        &mut self,
        id: ComponentId,
        selected: Option<K>,
    ) -> Result<bool, ListContentError> {
        let list = self
            .root
            .find_mut(id)
            .and_then(|node| node.component_mut::<KeyedSelectableListContent>())
            .ok_or(ListContentError::InvalidTarget(id))?;
        let changed = match selected {
            Some(key) => list.select_key(key)?,
            None => list.clear_selection()?,
        };
        if changed {
            self.reveal_clock.invalidate_input();
            self.dirty = true;
        }
        Ok(changed)
    }
    /// One synchronous typed update: the full target and reader are staged before
    /// borrowing the original disjoint fields, and neither commit can fail.
    /// All inputs are borrowed through staging. Any Err leaves snapshot, displays
    /// and reading unchanged; success alone takes displays. Caller destruction of
    /// a refused Unknown tree is outside this transaction and may run dynamic Drop.
    pub fn replace_keyed_list(
        &mut self,
        id: ComponentId,
        s: &KeyedListSnapshot,
        d: &mut Vec<ListRowDisplay>,
        reading: Option<&ListReadingUpdate>,
    ) -> Result<Option<ReadingDocumentVersion>, ListContentError> {
        if self.reading_transaction {
            return Err(CompositionError::ReadingTransactionInProgress.into());
        }
        let table_node = self
            .root
            .find(id)
            .ok_or(ListContentError::InvalidTarget(id))?;
        let table_mount = table_node.mount;
        let table = table_node
            .component::<KeyedSelectableListContent>()
            .ok_or(ListContentError::InvalidTarget(id))?;

        let outer = transaction_outside_count(&self.root, id)?;
        let mut extra = if let Some(r) = reading {
            let scroll = self
                .root
                .find(r.owner)
                .and_then(|owner| owner.component::<ScrollContent>())
                .ok_or(ListContentError::ReadingOwner)?;
            let state = scroll
                .reading
                .as_ref()
                .ok_or(ReadingUpdateError::WrongDocument)?;
            content_reading::reading_plan_cost(state, &r.expected, r.items.capacity())
                .ok_or(ListContentError::Overflow)?
        } else {
            (0, 0)
        };
        // Two Host ID sets plus two fixed-capacity index paths. The paths are
        // allocated only after prepare admits this conservative simultaneous peak.
        extra.0 = add(extra.0, mul(outer, 4)?)?;
        extra.1 = add(extra.1, mul(outer, std::mem::size_of::<ComponentId>())?)?;
        let p = table.prepare(s, d, extra)?;
        // Plan exact immutable index paths. A mutable DFS would visit unrelated
        // Unknown siblings even though only target ancestors were admitted.

        let mut table_path = Vec::with_capacity(outer);
        if !transaction_access_path(&self.root, id, &mut table_path)? {
            return Err(ListContentError::InvalidTarget(id));
        }
        let mut owner_path = Vec::with_capacity(outer);
        if let Some(r) = reading
            && (!transaction_access_path(&self.root, r.owner, &mut owner_path)?
                || !table_path.starts_with(&owner_path)
                || table_path.len() == owner_path.len())
        {
            return Err(ListContentError::ReadingOwner);
        }

        let mut ids = BTreeSet::new();
        transaction_outside(&self.root, id, &mut ids)?;
        for i in &p.ids {
            if !ids.insert(*i) {
                return Err(CompositionError::DuplicateId(*i).into());
            }
        }
        if let Some(r) = reading {
            let owner = self
                .root
                .find(r.owner)
                .ok_or(ListContentError::ReadingOwner)?;
            let owner_mount = owner.mount;
            let scroll = owner
                .component::<ScrollContent>()
                .ok_or(ListContentError::ReadingOwner)?;
            if !scroll.children.iter().any(|c| c.find(id).is_some()) {
                return Err(ListContentError::ReadingOwner);
            }
            let expected = s
                .display_items
                .iter()
                .filter_map(|key| d.iter().find(|row| row.key == *key).map(|row| row.row_id));
            let is_row = |item: &ComponentId| d.iter().any(|row| row.row_id == *item);
            if expected.ne(r.items.iter().copied().filter(is_row)) {
                return Err(ListContentError::ReadingItems);
            }
            // Other declared items belong to unchanged branches of this same
            // reader. Preserve their order; list decorations cannot masquerade
            // as row items, and removed old subtree IDs cannot enter the plan.
            let outside = |item: &ComponentId| !is_row(item);
            let old_outside = scroll
                .reading_items()
                .iter()
                .copied()
                .filter(|item| table_node.find(*item).is_none());
            if old_outside.ne(r.items.iter().copied().filter(outside))
                || r.items.iter().any(|item| {
                    !is_row(item)
                        && (table_node.find(*item).is_some()
                            || !scroll.children.iter().any(|c| c.find(*item).is_some()))
                })
            {
                return Err(ListContentError::ReadingItems);
            }
            let state = scroll
                .reading
                .as_ref()
                .ok_or(ReadingUpdateError::WrongDocument)?;
            let reader = content_reading::prepare_reading_advance(
                state,
                &scroll.scroll,
                &r.expected,
                r.revision,
                r.items.clone(),
            )?;
            // Obtain BOTH original mutable references and revalidate identities
            // before the first mutation. No lookup/Result after table.commit.
            let owner = transaction_at_path_mut(&mut self.root, &owner_path)
                .ok_or(ListContentError::ReadingOwner)?;
            if owner.mount != owner_mount {
                return Err(ListContentError::ReadingOwner);
            }
            let scroll = owner
                .component_mut::<ScrollContent>()
                .ok_or(ListContentError::ReadingOwner)?;
            let ScrollContent {
                children, reading, ..
            } = scroll;
            let state = reading.as_mut().ok_or(ReadingUpdateError::WrongDocument)?;
            // The owner is a proven strict ancestor. Walk only the selected
            // child and suffix, never a sibling's mutable getter.
            let (index, suffix) = table_path[owner_path.len()..]
                .split_first()
                .ok_or(ListContentError::ReadingOwner)?;
            let node = children
                .get_mut(*index)
                .and_then(|child| transaction_at_path_mut(child, suffix))
                .ok_or(ListContentError::InvalidTarget(id))?;
            if node.mount != table_mount {
                return Err(ListContentError::InvalidTarget(id));
            }
            let table = node
                .component_mut::<KeyedSelectableListContent>()
                .ok_or(ListContentError::InvalidTarget(id))?;
            content_reading::validate_reading_current(state, &r.expected)?;
            let mut range =
                actions::reserve_mounts(p.mounts).ok_or(ListContentError::MountCapacity)?;
            table.commit(p, std::mem::take(d), &mut range);
            let result = reader.commit(state);
            self.reveal_clock.invalidate_input();
            self.reveal_clock.pending = true;
            self.dirty = true;
            Ok(Some(result))
        } else {
            // A list inside a declared reading document cannot silently change
            // ordered row identities without the typed reading update.

            if transaction_declared(&self.root, id) {
                return Err(ListContentError::HostTransactionRequired);
            }
            let node = transaction_at_path_mut(&mut self.root, &table_path)
                .ok_or(ListContentError::InvalidTarget(id))?;
            if node.mount != table_mount {
                return Err(ListContentError::InvalidTarget(id));
            }
            let table = node
                .component_mut::<KeyedSelectableListContent>()
                .ok_or(ListContentError::InvalidTarget(id))?;
            let mut range =
                actions::reserve_mounts(p.mounts).ok_or(ListContentError::MountCapacity)?;
            table.commit(p, std::mem::take(d), &mut range);
            self.reveal_clock.invalidate_input();
            self.reveal_clock.pending = true;
            self.dirty = true;
            Ok(None)
        }
    }
}

impl From<super::collection_transaction::CollectionTransactionError> for ListContentError {
    fn from(e: super::collection_transaction::CollectionTransactionError) -> Self {
        use super::collection_transaction::CollectionTransactionError as E;
        match e {
            E::Composition(e) => Self::Composition(e),
            E::UnknownTransactionHooks { child } => Self::UnknownTransactionHooks { child },
            E::Overflow => Self::Overflow,
        }
    }
}

#[derive(Debug, PartialEq)]
struct PreparedOwnerAction {
    identity: action_preparation::OwnerIdentity,
    revision: u64,
    activity: u64,
    snapshot: crate::collections_view::ListActionSnapshot,
    action: Option<crate::collections_view::CollectionAction>,
    auxiliary_press: Option<usize>,
    auxiliary_blocked: bool,
    auxiliary_trigger: Option<(K, String)>,
    response: ContentResponse,
    before: Option<K>,
}
impl KeyedSelectableListContent {
    fn decide_action(
        &self,
        request: &action_preparation::OwnedActionRequest,
    ) -> Option<PreparedOwnerAction> {
        if !self.available() {
            return None;
        }
        let mut auxiliary_press = None;
        let mut auxiliary_blocked = false;
        let mut auxiliary_trigger = None;
        let action = match request {
            action_preparation::OwnedActionRequest::Pointer(e) => {
                let routed = e.routing_event();
                let ContentEvent::PointerDown(point) = routed.as_ref() else {
                    return None;
                };
                if let Some((idx, _, disabled)) = self.view.auxiliary_action_hit_raw(*point) {
                    if disabled {
                        auxiliary_blocked = true;
                    } else {
                        auxiliary_press = Some(idx);
                    }
                    None
                } else {
                    self.view.prepare_list_down(*point, &self.model)
                }
            }
            action_preparation::OwnedActionRequest::Accessibility(part, action) => {
                if !matches!(
                    action,
                    AccessibilityAction::Focus | AccessibilityAction::Press
                ) {
                    return None;
                }
                if let Some(p) = *part
                    && (p & AUXILIARY_ACTION_PART_BIT) != 0
                    && matches!(action, AccessibilityAction::Press)
                {
                    let base = p & !AUXILIARY_ACTION_PART_BIT;
                    if let Some((&key, _)) = self.exposures.iter().find(|(_, e)| e.token == base)
                        && let Some(aux) = self.row_auxiliary_actions.get(&key)
                        && !aux.disabled
                        && self.model.item_index(key).is_some_and(|idx| {
                            self.view.auxiliary_action_rect_for_id(idx).is_some()
                        })
                    {
                        auxiliary_trigger = Some((key, aux.id.clone()));
                    }
                    None
                } else if self.semantic_parts().iter().any(|p| Some(p.index) == *part) {
                    self.exposures
                        .iter()
                        .find(|(_, e)| Some(e.token) == *part)
                        .and_then(|(k, _)| {
                            self.view.prepare_list_part(
                                *k,
                                matches!(action, AccessibilityAction::Press),
                                &self.model,
                            )
                        })
                } else {
                    None
                }
            }
        };
        let response = if auxiliary_press.is_some() {
            ContentResponse {
                consumed: true,
                changed: true,
                capture_pointer: true,
                ..Default::default()
            }
        } else if auxiliary_blocked {
            ContentResponse::consumed(false)
        } else if auxiliary_trigger.is_some() {
            ContentResponse {
                consumed: true,
                changed: true,
                activated: true,
                ..Default::default()
            }
        } else {
            let event = action
                .as_ref()
                .map_or(CollectionEvent::Ignored, |a| a.event);
            let pointer = matches!(request, action_preparation::OwnedActionRequest::Pointer(_));
            action_preparation::collection_response(
                event,
                pointer && event != CollectionEvent::Ignored,
            )
        };
        Some(PreparedOwnerAction {
            identity: action_preparation::OwnerIdentity(self.model.view_identity()),
            revision: self.model.revision(),
            activity: self.activity_epoch,
            snapshot: self.view.list_action_snapshot(),
            action,
            auxiliary_press,
            auxiliary_blocked,
            auxiliary_trigger,
            response,
            before: self.model.selected_key(),
        })
    }
    fn apply_action(&mut self, d: PreparedOwnerAction) {
        self.last_intent = None;
        self.last_row_action = None;
        if let Some(idx) = d.auxiliary_press {
            self.view.begin_auxiliary_press(idx);
        } else if let Some((key, action_id)) = d.auxiliary_trigger {
            self.last_row_action = self.build_row_action_intent(key, action_id);
        } else if let Some(action) = d.action {
            let event = action.event;
            self.model.apply_prepared_action(&mut self.view, action);
            self.response(event, d.before);
        }
    }
}

impl action_preparation::OriginalActionDecision for PreparedOwnerAction {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extended::KeyedListItem;
    struct Text;
    impl ButtonTextRenderer for Text {
        fn measure(&mut self, s: &str, _: proposal::TextRole, w: f32) -> Size {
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
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            _: Rgba,
        ) {
        }
    }
    fn s() -> KeyedListSnapshot {
        KeyedListSnapshot {
            dataset: D(1),
            items: (1..=3)
                .map(|k| KeyedListItem {
                    key: K(k),
                    name: format!("row{k}"),
                })
                .collect(),
            display_items: (1..=3).map(K).collect(),
        }
    }
    fn b() -> ListBudget {
        ListBudget {
            max_items: 20,
            max_display_items: 20,
            max_utf8_bytes: 100000,
            max_staging_units: 10000,
        }
    }
    fn d(s: &KeyedListSnapshot) -> Vec<ListRowDisplay> {
        s.items
            .iter()
            .map(|r| ListRowDisplay {
                key: r.key,
                row_id: ComponentId(100 + r.key.0),
                display: ListDisplayUpdate::Keep,
            })
            .collect()
    }
    fn list() -> KeyedSelectableListContent {
        KeyedSelectableListContent::new("list", &s(), &mut d(&s()), b()).unwrap()
    }
    fn f() -> Rect {
        Rect::new(0., 0., 200., 300.)
    }
    fn mounted() -> KeyedSelectableListContent {
        let mut c = list();
        c.lifecycle(Lifecycle::Mounted);
        c.arrange(&mut Text, f(), f());
        c
    }
    fn host(reading: bool) -> ContentHost {
        let mut h = ContentHost::new(Content::new(
            ComponentId(1),
            ScrollContent::new(
                crate::ScrollArea::default(),
                Content::new(ComponentId(10), list()),
            ),
        ))
        .unwrap();
        if reading {
            h.set_scroll_reading_document(
                ComponentId(1),
                "rows",
                1,
                vec![ComponentId(101), ComponentId(102), ComponentId(103)],
                |_| (),
            )
            .unwrap();
        }
        paint(&mut h);
        h.set_action_events(true);
        h
    }
    fn paint(h: &mut ContentHost) {
        h.render(
            &mut Scene::new(),
            &mut Text,
            f(),
            f(),
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
    }
    fn list_ref(h: &ContentHost) -> &KeyedSelectableListContent {
        h.get(ComponentId(10))
            .unwrap()
            .component::<KeyedSelectableListContent>()
            .unwrap()
    }
    fn navigation_root(nested: bool) -> Content {
        let snapshot = KeyedListSnapshot {
            dataset: D(274),
            items: (1..=80)
                .map(|n| KeyedListItem {
                    key: K(n),
                    name: if nested && n % 3 == 0 {
                        format!("Document {n}\nsecond line\nthird line")
                    } else {
                        format!("Document {n}")
                    },
                })
                .collect(),
            display_items: (1..=80).map(K).collect(),
        };
        let mut budget = b();
        budget.max_items = 80;
        budget.max_display_items = 80;
        let mut list =
            SelectableListContent::keyed("Documents", &snapshot, &mut d(&snapshot), budget)
                .unwrap();
        list.select_key(K(1)).unwrap();
        let mut scroll = ListContent::scrollable(
            "Documents",
            ComponentId(2),
            vec![Content::new(ComponentId(10), list)],
        );
        if nested {
            scroll.viewport_height = Some(140.);
            Content::new(
                ComponentId(3),
                ScrollContent::new(
                    crate::ScrollArea::default(),
                    Content::new(
                        ComponentId(4),
                        StackContent {
                            model: crate::extended::Stack {
                                axis: crate::extended::Axis::Vertical,
                                gap: 12.,
                            },
                            children: vec![
                                Content::new(
                                    ComponentId(5),
                                    TextContent::new("heading\nline\nline\nline\nline\nline"),
                                ),
                                Content::new(ComponentId(1), scroll),
                            ],
                            flexible_child: None,
                            layout_direction: None,
                        },
                    ),
                ),
            )
        } else {
            Content::new(ComponentId(1), scroll)
        }
    }
    fn navigation_host(nested: bool) -> ContentHost {
        let mut h = ContentHost::new(navigation_root(nested)).unwrap();
        h.set_action_events(true);
        navigation_paint(&mut h);
        assert!(h.focus(Some(ComponentId(10)), true));
        h
    }
    fn navigation_paint(h: &mut ContentHost) {
        let frame = Rect::new(0., 0., 240., 220.);
        h.render(
            &mut Scene::new(),
            &mut Text,
            frame,
            frame,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
    }
    fn navigation_offset(h: &ContentHost) -> f32 {
        h.get(ComponentId(1))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .scroll
            .offset
            .y
    }
    fn navigation_key(h: &mut ContentHost, key: ControlKey) -> ContentResponse {
        h.event(&ContentEvent::Key { key, down: true })
    }
    fn assert_navigation_row_visible(h: &ContentHost, key: u64) {
        let outcome = list_ref(h)
            .navigation_reveal_result()
            .expect("navigation was attempted after layout")
            .expect("original planner accepted the navigation");
        assert!(outcome.revealed && !outcome.animated);
        let row = h.get(ComponentId(100 + key)).unwrap();
        let visible = row
            .visible()
            .expect("focused row enters original clipped viewport");
        assert_eq!(
            visible,
            row.frame(),
            "the complete variable-height row fits the original clip"
        );
        assert_eq!(list_ref(h).focused_key(), Some(K(key)));
        assert_eq!(list_ref(h).selected_key(), Some(K(key)));
    }
    #[test]
    fn keyed_list_navigation_reveals_batched_and_per_frame_keys_and_boundaries() {
        for per_frame in [false, true] {
            let mut h = navigation_host(false);
            for _ in 0..50 {
                let response = navigation_key(&mut h, ControlKey::Down);
                assert!(response.consumed && response.changed);
                if per_frame {
                    navigation_paint(&mut h);
                }
            }
            navigation_paint(&mut h);
            assert!(navigation_offset(&h) > 0.);
            assert_navigation_row_visible(&h, 51);
            assert_eq!(
                h.drain_action_records().len(),
                50,
                "one selection intent per actual navigation"
            );
            for (key, expected) in [
                (ControlKey::Up, 50),
                (ControlKey::Home, 1),
                (ControlKey::End, 80),
            ] {
                assert!(navigation_key(&mut h, key).changed);
                navigation_paint(&mut h);
                assert_navigation_row_visible(&h, expected);
            }
            // Same-direction endpoint navigation must schedule a frame even though
            // selection is unchanged after the wheel moves its row offscreen.
            assert!(
                h.event(&ContentEvent::Scroll {
                    position: Point::new(20., 100.),
                    delta: Point::new(0., -1000.),
                    precise: false,
                    begin: false,
                    end: false,
                    momentum: false,
                    time: 1.,
                })
                .consumed
            );
            navigation_paint(&mut h);
            assert_eq!(navigation_offset(&h), 0.);
            h.drain_action_records();
            let response = navigation_key(&mut h, ControlKey::Down);
            assert!(
                response.consumed && response.changed,
                "request normal consumer rendering at the endpoint"
            );
            assert!(
                h.drain_action_records().is_empty(),
                "endpoint reveal does not duplicate business selection"
            );
            navigation_paint(&mut h);
            assert_navigation_row_visible(&h, 80);
        }
    }
    #[test]
    fn keyed_list_navigation_uses_nested_scroll_and_variable_height_row_geometry() {
        let mut h = navigation_host(true);
        assert!(navigation_key(&mut h, ControlKey::End).changed);
        navigation_paint(&mut h);
        assert_navigation_row_visible(&h, 80);
        assert!(navigation_offset(&h) > 0.);
        assert!(
            h.get(ComponentId(3))
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .scroll
                .offset
                .y
                > 0.
        );
        assert!(navigation_key(&mut h, ControlKey::Up).changed);
        navigation_paint(&mut h);
        assert_navigation_row_visible(&h, 79);
        assert!(navigation_key(&mut h, ControlKey::Up).changed);
        navigation_paint(&mut h);
        assert_navigation_row_visible(&h, 78);
        assert!(navigation_key(&mut h, ControlKey::Home).changed);
        navigation_paint(&mut h);
        assert_navigation_row_visible(&h, 1);
    }
    #[test]
    fn navigate_keyed_list_preserving_focus_keeps_input_focus_and_reveals_row() {
        struct SurfaceText;
        impl crate::TextSurfaceTextRenderer for SurfaceText {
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
        impl crate::TextSurfaceHost for SurfaceText {
            fn shape_surface(
                &mut self,
                text: &str,
                role: proposal::TextRole,
                _: Option<f32>,
            ) -> std::rc::Rc<tekes_ui_text::Paragraph> {
                let len = text.encode_utf16().count();
                let h = f64::from(role.style().line_height);
                std::rc::Rc::new(tekes_ui_text::Paragraph {
                    lines: vec![tekes_ui_text::Line {
                        index: 0,
                        utf16: 0..len,
                        bytes: 0..text.len(),
                        ascent: h * 0.8,
                        descent: h * 0.2,
                        leading: 0.,
                        height: h,
                        top: 0.,
                        baseline_y: h * 0.8,
                        width: len as f64 * 8.,
                        width_trimmed: len as f64 * 8.,
                        runs: vec![],
                        carets: (0..=len).map(|i| (i, i as f64 * 8.)).collect(),
                        graphemes: vec![],
                        has_newline: false,
                    }],
                    height: h,
                    width: len as f64 * 8.,
                    default_line_height: h,
                    fonts: vec![],
                    utf16_len: len,
                })
            }
        }
        impl ButtonTextRenderer for SurfaceText {
            fn measure(&mut self, s: &str, _: proposal::TextRole, w: f32) -> Size {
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
                _: &str,
                _: proposal::TextRole,
                _: Rect,
                _: ButtonTextAlign,
                _: Rgba,
            ) {
            }
            fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
                Some(self)
            }
        }
        let paint = |h: &mut ContentHost| {
            let frame = Rect::new(0., 0., 240., 300.);
            h.render(
                &mut Scene::new(),
                &mut SurfaceText,
                frame,
                frame,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
        };

        let search = Content::new(ComponentId(200), SearchFieldContent::new("Search", ""));
        let root = Content::new(
            ComponentId(201),
            StackContent::vertical(4., vec![search, navigation_root(true)])
                .with_flexible_child(ComponentId(1)),
        );
        let mut h = ContentHost::new(root).unwrap();
        h.set_action_events(true);
        paint(&mut h);
        assert!(h.focus(Some(ComponentId(200)), true));
        assert_eq!(h.focused(), Some(ComponentId(200)));

        let assert_revealed_unfocused = |h: &ContentHost, key: u64| {
            let outcome = list_ref(h)
                .navigation_reveal_result()
                .expect("navigation was attempted after layout")
                .expect("original planner accepted the navigation");
            assert!(outcome.revealed && !outcome.animated);
            let row = h.get(ComponentId(100 + key)).unwrap();
            let visible = row
                .visible()
                .expect("selected row enters original clipped viewport");
            assert_eq!(
                visible,
                row.frame(),
                "the complete variable-height row fits the original clip"
            );
            assert_eq!(list_ref(h).selected_key(), Some(K(key)));
            assert_eq!(list_ref(h).focused_key(), None);
            assert_eq!(h.focused(), Some(ComponentId(200)));
        };

        assert_eq!(
            h.navigate_keyed_list_preserving_focus(ComponentId(10), ControlKey::End)
                .unwrap(),
            Some(K(80))
        );
        assert_eq!(h.focused(), Some(ComponentId(200)));
        paint(&mut h);
        assert_revealed_unfocused(&h, 80);

        assert_eq!(
            h.navigate_keyed_list_preserving_focus(ComponentId(10), ControlKey::Up)
                .unwrap(),
            Some(K(79))
        );
        assert_eq!(h.focused(), Some(ComponentId(200)));
        paint(&mut h);
        assert_revealed_unfocused(&h, 79);

        assert_eq!(
            h.navigate_keyed_list_preserving_focus(ComponentId(10), ControlKey::Home)
                .unwrap(),
            Some(K(1))
        );
        assert_eq!(h.focused(), Some(ComponentId(200)));
        paint(&mut h);
        assert_revealed_unfocused(&h, 1);
    }
    #[test]
    fn budget_for_rows_scales_for_large_utf8_and_high_row_counts() {
        for (n, cjk_len) in [(4usize, 22_000usize), (300usize, 5usize)] {
            let mut items = Vec::with_capacity(n);
            let mut display_items = Vec::with_capacity(n);
            let mut rows = Vec::with_capacity(n);
            for i in 0..n {
                let text = format!("{i}{}", "文".repeat(cjk_len));
                let key = K(i as u64);
                items.push(KeyedListItem {
                    key,
                    name: text.clone(),
                });
                display_items.push(key);
                rows.push(ListRowDisplay {
                    key,
                    row_id: ComponentId(10_000 + i as u64),
                    display: ListDisplayUpdate::Replace(Content::new(
                        ComponentId(20_000 + i as u64),
                        TextContent::new(text),
                    )),
                });
            }
            let snap = KeyedListSnapshot {
                dataset: D(1),
                items,
                display_items,
            };
            let budget = SelectableListContent::budget_for_rows("Scaled", &snap, &rows);
            let list = SelectableListContent::keyed("Scaled", &snap, &mut rows, budget)
                .expect("budget_for_rows must admit large UTF-8 and high row counts");
            assert_eq!(list.model().snapshot().items.len(), n);
        }
    }
    #[test]
    fn keyed_list_navigation_requests_are_not_created_by_other_inputs_and_are_revoked() {
        for revoke in ["pointer", "wheel", "blur", "cancel", "remount"] {
            let mut h = navigation_host(false);
            // Ordinary focus may reveal the padded List before navigation begins.
            let focused_offset = navigation_offset(&h);
            h.set_keyed_list_selection(ComponentId(10), Some(K(80)))
                .unwrap();
            let point = h.get(ComponentId(101)).unwrap().visible().unwrap().center();
            h.event(&ContentEvent::PointerDown(point));
            h.event(&ContentEvent::PointerUp(point));
            assert!(
                h.list_navigation_reveal.is_none(),
                "pointer selection is not keyboard navigation"
            );
            for event in [
                ContentEvent::Key {
                    key: ControlKey::Enter,
                    down: true,
                },
                ContentEvent::Key {
                    key: ControlKey::Space,
                    down: true,
                },
                ContentEvent::Key {
                    key: ControlKey::End,
                    down: false,
                },
            ] {
                h.event(&event);
                assert!(h.list_navigation_reveal.is_none());
            }
            navigation_paint(&mut h);
            assert_eq!(navigation_offset(&h), focused_offset);
            navigation_key(&mut h, ControlKey::End);
            assert!(h.list_navigation_reveal.is_some());
            match revoke {
                "pointer" => {
                    h.event(&ContentEvent::PointerMove(Point::new(20., 20.)));
                }
                "wheel" => {
                    h.event(&ContentEvent::Scroll {
                        position: Point::new(20., 20.),
                        delta: Point::default(),
                        precise: false,
                        begin: false,
                        end: false,
                        momentum: false,
                        time: 1.,
                    });
                }
                "blur" => {
                    h.focus(None, false);
                    h.focus(Some(ComponentId(10)), true);
                }
                "cancel" => h.cancel(),
                "remount" => {
                    h.root.lifecycle(Lifecycle::Unmounted);
                    h.root.lifecycle(Lifecycle::Mounted);
                }
                _ => unreachable!(),
            }
            navigation_paint(&mut h);
            assert!(h.list_navigation_reveal.is_none());
            assert_eq!(
                navigation_offset(&h),
                focused_offset,
                "stale {revoke} navigation must not scroll"
            );
        }
    }
    #[test]
    fn keyed_list_navigation_native_key_span_reveals_once_on_actual_dispatch() {
        let mut h = navigation_host(false);
        let key = ContentKeyEvent {
            key: Some(ControlKey::End),
            down: true,
            repeat: false,
            modifiers: InputModifiers::default(),
            native_code: 119,
            characters: String::new(),
            characters_ignoring_modifiers: String::new(),
        };
        h.event(&ContentEvent::TextKeyStart {
            id: 1,
            key: key.clone(),
            composing: false,
        });
        h.event(&ContentEvent::KeyInput(key.clone()));
        assert!(h.list_navigation_reveal.is_none());
        assert!(h.drain_action_records().is_empty());
        let end = ContentEvent::TextKeyEnd {
            id: 1,
            input_context_consumed: false,
        };
        let response = h.event(&end);
        assert!(response.consumed && response.changed);
        assert!(h.list_navigation_reveal.is_some());
        assert_eq!(h.drain_action_records().len(), 1);
        navigation_paint(&mut h);
        assert_navigation_row_visible(&h, 80);
        h.event(&end);
        assert!(h.list_navigation_reveal.is_none());
        assert!(h.drain_action_records().is_empty());
        h.event(&ContentEvent::TextKeyStart {
            id: 2,
            key: key.clone(),
            composing: false,
        });
        h.event(&ContentEvent::KeyInput(key));
        h.event(&ContentEvent::TextKeyEnd {
            id: 2,
            input_context_consumed: true,
        });
        assert!(h.list_navigation_reveal.is_none());
        assert!(h.drain_action_records().is_empty());
    }

    #[test]
    fn keyed_list_navigation_retains_clipped_refusal_and_retries_only_new_navigation() {
        let mut h = navigation_host(false);
        // Ordinary focus may reveal the padded List before navigation begins.
        let focused_offset = navigation_offset(&h);
        navigation_key(&mut h, ControlKey::End);
        let frame = Rect::new(0., 0., 240., 220.);
        let empty = Rect::new(0., 0., 0., 0.);
        h.render(
            &mut Scene::new(),
            &mut Text,
            frame,
            empty,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        // Empty layout withdraws List's translation capability. The original
        // planner checks that capability before clip feasibility, so retain its
        // precise UnsupportedLayout rejection rather than reclassifying it.
        let refusal = h
            .plan_host_reveal(
                ComponentId(180),
                crate::ScrollRevealOptions {
                    animated: false,
                    ..Default::default()
                },
                &[],
                HostRevealBudget::default(),
            )
            .unwrap_err();
        assert_eq!(refusal, HostRevealError::UnsupportedLayout);
        assert_eq!(list_ref(&h).navigation_reveal_result(), Some(Err(refusal)));
        assert_eq!(navigation_offset(&h), focused_offset);
        assert!(h.list_navigation_reveal.is_none());
        h.render(
            &mut Scene::new(),
            &mut Text,
            frame,
            empty,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(list_ref(&h).navigation_reveal_result(), Some(Err(refusal)));
        assert_eq!(navigation_offset(&h), focused_offset);
        navigation_paint(&mut h);
        assert_eq!(
            navigation_offset(&h),
            focused_offset,
            "restoring space alone does not retry navigation"
        );
        // Empty layout withdrew ListView's local focus. A real focus entry and
        // new navigation, rather than an automatic render retry, resumes it.
        h.focus(Some(ComponentId(10)), true);
        assert!(navigation_key(&mut h, ControlKey::End).changed);
        assert_eq!(list_ref(&h).navigation_reveal_result(), None);
        navigation_paint(&mut h);
        assert_navigation_row_visible(&h, 80);
        assert!(navigation_key(&mut h, ControlKey::Down).changed);
        navigation_paint(&mut h);
        let outcome = list_ref(&h).navigation_reveal_result().unwrap().unwrap();
        assert!(
            outcome.revealed && !outcome.changed,
            "visible endpoint is a successful stationary reveal"
        );
    }
    #[test]
    fn keyed_list_navigation_retains_unsupported_layout_without_legacy_fallback() {
        #[derive(Debug)]
        struct Opaque {
            children: Vec<Content>,
            supports_translation: bool,
        }
        impl Component for Opaque {
            fn host_reveal_passthrough(&self) -> bool {
                self.supports_translation
            }
            fn children(&self) -> &[Content] {
                &self.children
            }
            fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
                Some(&mut self.children)
            }
            fn measure(
                &mut self,
                text: &mut dyn ButtonTextRenderer,
                available: Size,
            ) -> MeasuredChild {
                self.children[0].measure(text, available)
            }
            fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
                self.children[0].arrange(text, frame, clip);
            }
        }
        let mut h = ContentHost::new(Content::new(
            ComponentId(900),
            Opaque {
                children: vec![navigation_root(false)],
                supports_translation: true,
            },
        ))
        .unwrap();
        navigation_paint(&mut h);
        assert!(h.focus(Some(ComponentId(10)), true));
        // Ordinary focus may reveal the padded List before navigation begins.
        let focused_offset = navigation_offset(&h);
        assert!(navigation_key(&mut h, ControlKey::End).changed);
        // Focus is legitimately acquired under a supported layout. A changed
        // ancestor then withdraws translation before the pending reveal layout.
        h.get_mut(ComponentId(900))
            .unwrap()
            .component_mut::<Opaque>()
            .unwrap()
            .supports_translation = false;
        navigation_paint(&mut h);
        assert_eq!(
            list_ref(&h).navigation_reveal_result(),
            Some(Err(HostRevealError::UnsupportedLayout))
        );
        assert_eq!(
            navigation_offset(&h),
            focused_offset,
            "no imperative legacy fallback on planner refusal"
        );
        assert!(h.list_navigation_reveal.is_none());
        navigation_paint(&mut h);
        assert_eq!(
            list_ref(&h).navigation_reveal_result(),
            Some(Err(HostRevealError::UnsupportedLayout))
        );
        assert_eq!(navigation_offset(&h), focused_offset);
    }

    fn read(h: &ContentHost, s: &KeyedListSnapshot) -> ListReadingUpdate {
        let scroll = h
            .get(ComponentId(1))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        let expected = scroll.reading_document_version().unwrap().clone();
        ListReadingUpdate {
            owner: ComponentId(1),
            revision: expected.revision() + 1,
            expected,
            items: s
                .display_items
                .iter()
                .map(|k| ComponentId(100 + k.0))
                .collect(),
        }
    }
    #[test]
    fn wrapper_identity_all_variants_and_hidden_reappearance_are_atomic() {
        for variant in 0..3 {
            for hidden in [false, true] {
                let mut c = list();
                let mut snap = s();
                if hidden {
                    snap.display_items.clear();
                    c.replace_keyed(&snap, &mut d(&snap)).unwrap();
                    snap = s();
                }
                let mut rows = d(&snap);
                rows[0].row_id = ComponentId(900);
                rows[0].display = match variant {
                    0 => ListDisplayUpdate::Keep,
                    1 => ListDisplayUpdate::DefaultLabel,
                    _ => ListDisplayUpdate::Replace(Content::new(
                        ComponentId(200),
                        TextContent::new("text"),
                    )),
                };
                let before = format!("{c:?}");
                let input = format!("{rows:?}");
                assert_eq!(
                    c.replace_keyed(&snap, &mut rows),
                    Err(ListContentError::RowIdentityChanged { key: K(1) })
                );
                assert_eq!(format!("{c:?}"), before);
                assert_eq!(format!("{rows:?}"), input);
            }
        }
    }
    #[test]
    fn all_vec_and_owner_attacks_fail_closed_without_query_mutation() {
        for case in 0..8 {
            let mut c = mounted();
            match case {
                0 => c.children.clear(),
                1 => {
                    c.children.pop();
                }
                2 => c.children.swap(0, 1),
                3 => c
                    .children
                    .push(Content::new(ComponentId(900), TextContent::new("extra"))),
                4 => c.children[0] = Content::new(ComponentId(101), TextContent::new("wrong type")),
                5 => c.children[0] = list().children.remove(0),
                6 => c.children[0]
                    .component_mut::<ListRowSlot>()
                    .unwrap()
                    .children
                    .push(Content::new(
                        ComponentId(200),
                        TextContent::new("extra display"),
                    )),
                _ => {
                    c.children[0]
                        .component_mut::<ListRowSlot>()
                        .unwrap()
                        .display = Some(ComponentId(500))
                }
            }
            let before = format!("{c:?}");
            assert_eq!(c.structure(), Err(ListContentError::InvalidStructure));
            for _ in 0..3 {
                assert!(c.children().is_empty());
                assert!(c.children_mut().is_none());
                assert!(c.semantic_parts().is_empty());
                assert_eq!(c.selected_key(), None);
                assert_eq!(c.focused_key(), None);
                assert!(!c.focusable());
                assert!(c.validate().is_err());
            }
            let mut rows = d(&s());
            assert_eq!(
                c.replace_keyed(&s(), &mut rows),
                Err(ListContentError::InvalidStructure)
            );
            assert_eq!(format!("{c:?}"), before);
            assert!(
                !c.event(&ContentEvent::PointerDown(Point::new(10., 10.)))
                    .consumed
            );
            assert!(
                !c.accessibility_action(Some(1), &AccessibilityAction::Press)
                    .consumed
            );
            assert_eq!(format!("{c:?}"), before);
            c.mounted = false;
            assert_eq!(
                c.replace_keyed(&s(), &mut rows),
                Err(ListContentError::InvalidStructure)
            );
        }
    }
    #[test]
    fn keep_and_replace_preserve_row_marker_mount_and_original_model_arc() {
        let mut h = host(false);
        let id = list_ref(&h).model.view_identity();
        let marker = list_ref(&h).registered[&K(1)].1.clone();
        let mount = h.get(ComponentId(101)).unwrap().mount;
        for variant in 0..3 {
            let mut snap = s();
            snap.items.swap(0, 2);
            snap.display_items.reverse();
            let mut rows = d(&snap);
            let r = rows.iter_mut().find(|r| r.key == K(1)).unwrap();
            r.display = match variant {
                0 => ListDisplayUpdate::Replace(Content::new(
                    ComponentId(200),
                    TextContent::new("decorative"),
                )),
                1 => ListDisplayUpdate::Keep,
                _ => ListDisplayUpdate::DefaultLabel,
            };
            h.replace_keyed_list(ComponentId(10), &snap, &mut rows, None)
                .unwrap();
            assert!(rows.is_empty());
            assert!(Arc::ptr_eq(&id, &list_ref(&h).model.view_identity()));
            assert!(Arc::ptr_eq(&marker, &list_ref(&h).registered[&K(1)].1));
            assert_eq!(h.get(ComponentId(101)).unwrap().mount, mount);
        }
    }
    #[test]
    fn passive_capability_diagnostics_and_unknown_inputs_are_borrowed() {
        #[derive(Debug)]
        struct Unknown;
        impl Component for Unknown {
            fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
                MeasuredChild::new(Size::default())
            }
        }
        #[derive(Debug)]
        struct Capability(usize);
        impl Component for Capability {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
                MeasuredChild::new(Size::default())
            }
            fn overlay_open(&self) -> bool {
                self.0 == 0
            }
            fn overlay_presented(&self) -> bool {
                self.0 == 1
            }
            fn overlay_scope(&self) -> Option<OverlayScope> {
                (self.0 == 2).then_some(OverlayScope::default())
            }
            fn composing(&self) -> bool {
                self.0 == 3
            }
            fn reading_scroll_source(&self) -> bool {
                self.0 == 4
            }
        }
        for child in [
            Content::new(ComponentId(204), Button::new("button")),
            Content::new(ComponentId(205), LinkContent::new("link")),
            Content::new(ComponentId(206), MenuContent::new("menu", vec![])),
            Content::new(ComponentId(207), Capability(0)),
            Content::new(ComponentId(208), Capability(1)),
            Content::new(ComponentId(209), Capability(2)),
            Content::new(ComponentId(210), Capability(3)),
            Content::new(ComponentId(211), Capability(4)),
            Content::new(
                ComponentId(200),
                SelectableListContent::new("empty", vec![]),
            ),
            Content::new(ComponentId(201), TextFieldContent::new("edit", "value")),
            Content::new(
                ComponentId(202),
                ScrollContent::new(
                    crate::ScrollArea::default(),
                    Content::new(ComponentId(203), TextContent::new("read")),
                ),
            ),
        ] {
            let c = list();
            let mut rows = d(&s());
            let id = child.id();
            rows[0].display = ListDisplayUpdate::Replace(Content::new(
                ComponentId(300),
                StackContent {
                    model: Stack {
                        axis: Axis::Vertical,
                        gap: 0.,
                    },
                    flexible_child: None,
                    children: vec![child],
                    layout_direction: None,
                },
            ));
            let input = format!("{rows:?}");
            assert_eq!(
                c.prepare(&s(), &rows, (0, 0)).unwrap_err(),
                ListContentError::InteractiveDisplay {
                    key: K(1),
                    child: id
                }
            );
            assert_eq!(format!("{rows:?}"), input);
        }
        let mut rows = d(&s());
        rows[0].display = ListDisplayUpdate::Replace(Content::new(ComponentId(200), Unknown));
        let input = format!("{rows:?}");
        assert!(matches!(
            list().prepare(&s(), &rows, (0, 0)),
            Err(ListContentError::UnknownTransactionHooks {
                child: ComponentId(200)
            })
        ));
        assert_eq!(format!("{rows:?}"), input);
        assert!(ContentHost::new(Content::new(ComponentId(200), Unknown)).is_ok());
    }
    #[test]
    fn activity_callbacks_never_allocate_tokens_or_change_mount_and_full_v_recovers_once() {
        let mut h = host(false);
        let old = list_ref(&h).semantic_parts();
        let root = h.semantic_mount(ComponentId(10));
        let next = list_ref(&h).next;
        h.set_window_active(false);
        assert_eq!(list_ref(&h).next, next);
        assert!(list_ref(&h).semantic_parts().is_empty());
        h.set_window_active(true);
        assert_eq!(list_ref(&h).next, next);
        paint(&mut h);
        assert_eq!(h.semantic_mount(ComponentId(10)), root);
        assert_eq!(list_ref(&h).next, next + 3);
        for p in old {
            assert!(
                !h.accessibility_action(ComponentId(10), Some(p.index), AccessibilityAction::Press)
                    .consumed
            );
        }
        let now = list_ref(&h).semantic_parts();
        paint(&mut h);
        assert_eq!(list_ref(&h).next, next + 3);
        assert!(
            h.accessibility_action(
                ComponentId(10),
                Some(now[0].index),
                AccessibilityAction::Focus
            )
            .consumed
        );
    }
    #[test]
    fn actual_part_extreme_recovery_is_atomic_and_void_epoch_overflow_is_closed() {
        let mut c = mounted();
        c.next = usize::MAX - 2;
        let old = c.next;
        c.window_active_changed(false);
        c.window_active_changed(true);
        assert_eq!(c.next, old);
        let before = format!("{c:?}");
        assert_eq!(c.prepare_exposure(), Err(ListContentError::TokenCapacity));
        assert_eq!(format!("{c:?}"), before);
        assert!(c.semantic_parts().is_empty());
        c.next = usize::MAX - 3;
        c.prepare_exposure().unwrap();
        assert_eq!(c.next, usize::MAX);
        c.arrange(&mut Text, f(), f());
        assert_eq!(c.semantic_parts().len(), 3);
        c.window_active_changed(false);
        assert_eq!(c.next, usize::MAX);
        c.window_active_changed(true);
        assert!(c.prepare_exposure().is_err());
        c.activity_epoch = u64::MAX;
        c.window_active_changed(false);
        c.window_active_changed(true);
        assert!(c.exhausted);
        assert!(!c.available());
    }
    #[test]
    fn selection_publication_preserves_layout_but_does_not_restore_stale_geometry() {
        let mut h = host(false);
        let part = list_ref(&h).semantic_part_for_key(K(1)).unwrap();
        assert!(
            h.set_keyed_list_selection(ComponentId(10), Some(K(2)))
                .unwrap()
        );
        assert!(h.drain_action_records().is_empty());
        assert!(
            h.accessibility_action(ComponentId(10), Some(part), AccessibilityAction::Press)
                .activated
        );
        assert_eq!(list_ref(&h).selected_key(), Some(K(1)));
        // A separate structural/geometry mutation still needs layout. A later
        // selection-only publication must not renew that withdrawn authority.
        let _ = h.get_mut(ComponentId(10)).unwrap();
        h.set_keyed_list_selection(ComponentId(10), Some(K(2)))
            .unwrap();
        assert!(
            !h.accessibility_action(ComponentId(10), Some(part), AccessibilityAction::Press)
                .consumed
        );
        assert_eq!(list_ref(&h).selected_key(), Some(K(2)));
    }

    #[test]
    fn semantic_keys_follow_exposure_across_reorder_filter_and_remount() {
        let mut h = host(false);
        let token = list_ref(&h).semantic_part_for_key(K(2)).unwrap();
        assert_eq!(list_ref(&h).key_for_semantic_part(token), Some(K(2)));
        let mut snap = s();
        snap.items.reverse();
        snap.display_items.reverse();
        h.replace_keyed_list(ComponentId(10), &snap, &mut d(&snap), None)
            .unwrap();
        paint(&mut h);
        assert_eq!(list_ref(&h).semantic_part_for_key(K(2)), Some(token));
        assert_eq!(list_ref(&h).key_for_semantic_part(token), Some(K(2)));
        snap.display_items.retain(|key| *key != K(2));
        h.replace_keyed_list(ComponentId(10), &snap, &mut d(&snap), None)
            .unwrap();
        paint(&mut h);
        assert_eq!(list_ref(&h).semantic_part_for_key(K(2)), None);
        assert_eq!(list_ref(&h).key_for_semantic_part(token), None);
        snap.display_items.push(K(2));
        h.replace_keyed_list(ComponentId(10), &snap, &mut d(&snap), None)
            .unwrap();
        paint(&mut h);
        let current = list_ref(&h).semantic_part_for_key(K(2)).unwrap();
        assert_ne!(current, token);
        assert_eq!(list_ref(&h).key_for_semantic_part(token), None);
        assert_eq!(list_ref(&h).key_for_semantic_part(current), Some(K(2)));
    }

    #[test]
    fn queued_and_drained_intents_are_once_only_and_follow_identity_not_revision() {
        let mut h = host(false);
        h.event(&ContentEvent::PointerDown(Point::new(10., 10.)));
        h.event(&ContentEvent::PointerUp(Point::new(10., 10.)));
        let mut snap = s();
        snap.display_items.reverse();
        h.replace_keyed_list(ComponentId(10), &snap, &mut d(&snap), None)
            .unwrap();
        let actions = h.drain_action_records();
        assert_eq!(actions.len(), 1);
        assert!(h.drain_action_records().is_empty());
        let ContentActionPayload::ListIntent(i) = actions[0].payload.as_ref().unwrap() else {
            panic!()
        };
        assert_eq!(i.kind, ListIntentKind::SelectionChanged);
        assert!(list_ref(&h).intent_is_current(i));
        paint(&mut h);
        h.event(&ContentEvent::Cancel);
        assert!(list_ref(&h).intent_is_current(i));
        assert!(h.focus(Some(ComponentId(10)), true));
        h.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        });
        let a = h.drain_action_records();
        assert_eq!(a.len(), 1);
        assert!(matches!(
            a[0].payload,
            Some(ContentActionPayload::ListIntent(ListIntent {
                kind: ListIntentKind::Activated,
                ..
            }))
        ));
        h.set_window_active(false);
        h.set_window_active(true);
        paint(&mut h);
        assert!(!list_ref(&h).intent_is_current(i));
        let part = list_ref(&h).semantic_parts()[0].index;
        h.accessibility_action(ComponentId(10), Some(part), AccessibilityAction::Press);
        h.set_window_active(false);
        h.set_window_active(true);
        paint(&mut h);
        assert!(h.drain_action_records().is_empty());
    }
    #[test]
    fn reading_rejection_preserves_model_view_queue_mounts_and_caller_input() {
        let mut h = host(true);
        h.event(&ContentEvent::PointerDown(Point::new(10., 10.)));
        let mut snap = s();
        snap.display_items.reverse();
        let mut rows = d(&snap);
        let mut reading = read(&h, &snap);
        reading.revision = reading.expected.revision();
        let before = format!("{h:?}");
        let input = format!("{rows:?}");
        assert!(
            h.replace_keyed_list(ComponentId(10), &snap, &mut rows, Some(&reading))
                .is_err()
        );
        assert_eq!(format!("{h:?}"), before);
        assert_eq!(format!("{rows:?}"), input);
        let mut reading = read(&h, &snap);
        reading.items.swap(0, 1);
        assert_eq!(
            h.replace_keyed_list(ComponentId(10), &snap, &mut rows, Some(&reading)),
            Err(ListContentError::ReadingItems)
        );
        assert_eq!(format!("{h:?}"), before);
        assert_eq!(
            h.replace_keyed_list(ComponentId(10), &snap, &mut rows, None),
            Err(ListContentError::HostTransactionRequired)
        );
        assert_eq!(format!("{h:?}"), before);
        let reading = read(&h, &snap);
        h.replace_keyed_list(ComponentId(10), &snap, &mut rows, Some(&reading))
            .unwrap();
        assert_eq!(
            h.get(ComponentId(1))
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .reading_items(),
            reading.items
        );
        assert!(rows.is_empty());
        assert!(
            list_ref(&h)
                .view
                .layout_keyed(&list_ref(&h).model)
                .is_none()
        );
    }
    #[test]
    fn full_target_hidden_keep_descendant_and_outside_duplicate_ids_reject_atomically() {
        let mut h = host(false);
        let mut rows = d(&s());
        rows[0].display = ListDisplayUpdate::Replace(Content::new(
            ComponentId(1),
            TextContent::new("collision with reader"),
        ));
        let before = format!("{h:?}");
        assert!(matches!(
            h.replace_keyed_list(ComponentId(10), &s(), &mut rows, None),
            Err(ListContentError::Composition(
                CompositionError::DuplicateId(ComponentId(1))
            ))
        ));
        assert_eq!(format!("{h:?}"), before);
        let mut snap = s();
        snap.display_items = vec![K(2)];
        let mut rows = d(&snap);
        rows[0].display = ListDisplayUpdate::Replace(Content::new(
            ComponentId(200),
            TextContent::new("hidden retained"),
        ));
        h.replace_keyed_list(ComponentId(10), &snap, &mut rows, None)
            .unwrap();
        let mut rows = d(&snap);
        rows[1].display = ListDisplayUpdate::Replace(Content::new(
            ComponentId(200),
            TextContent::new("duplicate"),
        ));
        let before = format!("{h:?}");
        assert!(matches!(
            h.replace_keyed_list(ComponentId(10), &snap, &mut rows, None),
            Err(ListContentError::Composition(
                CompositionError::DuplicateId(ComponentId(200))
            ))
        ));
        assert_eq!(format!("{h:?}"), before);
    }
    #[test]
    fn budget_and_overflow_preflight_are_nonmutating() {
        let mut c = list();
        let mut snap = s();
        snap.items[0].name = "x".repeat(100001);
        let before = format!("{c:?}");
        assert!(matches!(
            c.replace_keyed(&snap, &mut d(&snap)),
            Err(ListContentError::BudgetExceeded { kind: "utf8", .. })
        ));
        assert_eq!(format!("{c:?}"), before);
        assert_eq!(add(usize::MAX, 1), Err(ListContentError::Overflow));
        assert_eq!(mul(usize::MAX, 2), Err(ListContentError::Overflow));
        assert!(matches!(
            c.prepare(&s(), &d(&s()), (10001, 0)),
            Err(ListContentError::BudgetExceeded {
                kind: "staging",
                ..
            })
        ));
    }
    #[test]
    fn positive_visible_parts_share_hit_geometry_clip_does_not_revoke_and_zero_width_is_closed() {
        let mut c = mounted();
        let all = c.semantic_parts();
        let before = c.next;
        c.arrange(&mut Text, f(), Rect::new(0., 10., 200., 15.));
        let parts = c.semantic_parts();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].frame, Rect::new(0., 10., 200., 15.));
        assert_eq!(parts[0].index, all[0].index);
        assert_eq!(c.next, before);
        assert!(
            !c.event(&ContentEvent::PointerDown(Point::new(10., 5.)))
                .consumed
        );
        assert!(
            c.event(&ContentEvent::PointerDown(Point::new(10., 15.)))
                .consumed
        );
        assert_eq!(c.selected_key(), Some(K(1)));
        c.arrange(&mut Text, Rect::new(0., 0., 0., 300.), f());
        assert!(c.semantic_parts().is_empty());
        assert!(
            !c.accessibility_action(Some(all[0].index), &AccessibilityAction::Press)
                .consumed
        );
    }
    #[test]
    fn unmount_same_object_invalidates_already_drained_intents_without_void_token_demand() {
        let mut c = mounted();
        let token = c.semantic_parts()[0].index;
        c.accessibility_action(Some(token), &AccessibilityAction::Press);
        let i = c.last_intent.clone().unwrap();
        let next = c.next;
        c.lifecycle(Lifecycle::Unmounted);
        c.lifecycle(Lifecycle::Mounted);
        assert_eq!(c.next, next);
        assert!(!c.intent_is_current(&i));
        c.arrange(&mut Text, f(), f());
        assert!(c.semantic_parts()[0].index > token);
        assert!(!c.intent_is_current(&i));
    }

    #[test]
    fn typed_list_updates_revoke_host_geometry_only_after_success() {
        use std::sync::atomic::Ordering;
        for reading in [false, true] {
            let mut h = host(reading);
            let snap = s();
            let update = reading.then(|| read(&h, &snap));
            let lease = h.reveal_clock.geometry_lease.clone();
            let old_lease = lease.load(Ordering::Acquire);
            // Same entities and Keep displays still require a fresh Host layout.
            h.replace_keyed_list(ComponentId(10), &snap, &mut d(&snap), update.as_ref())
                .unwrap();
            assert_eq!(lease.load(Ordering::Acquire), old_lease + 1);
            assert!(h.reveal_clock.pending);
            assert!(h.dirty);
            paint(&mut h);
            assert!(!h.reveal_clock.pending);
            if let Some(stale) = update.as_ref() {
                let before = format!("{h:?}");
                let current_lease = lease.load(Ordering::Acquire);
                assert!(
                    h.replace_keyed_list(ComponentId(10), &snap, &mut d(&snap), Some(stale))
                        .is_err()
                );
                assert_eq!(lease.load(Ordering::Acquire), current_lease);
                assert_eq!(format!("{h:?}"), before);
            }
            let before = format!("{h:?}");
            let current_lease = lease.load(Ordering::Acquire);
            let mut bad = snap.clone();
            bad.display_items.push(K(999));
            let refused = reading.then(|| read(&h, &bad));
            let mut displays = d(&bad);
            let before_displays = format!("{displays:?}");
            assert!(
                h.replace_keyed_list(ComponentId(10), &bad, &mut displays, refused.as_ref())
                    .is_err()
            );
            assert_eq!(lease.load(Ordering::Acquire), current_lease);
            assert_eq!(format!("{h:?}"), before);
            assert_eq!(format!("{displays:?}"), before_displays);
        }
    }

    #[test]
    fn opt_in_activate_on_click_emits_activated_on_initial_and_repeat_click() {
        let mut h = host(false);
        h.set_action_events(true);
        paint(&mut h);
        let _ = h.drain_action_records();

        let row_pt = h
            .root
            .find(ComponentId(101))
            .expect("row1 mounted")
            .frame()
            .center();
        let click = |h: &mut ContentHost| {
            let _ = h.event(&ContentEvent::PointerDown(row_pt));
            let _ = h.event(&ContentEvent::PointerUp(row_pt));
            h.drain_action_records()
        };

        // Default: click selects without Activated.
        let recs = click(&mut h);
        assert!(recs.iter().any(|r| matches!(
            &r.payload,
            Some(ContentActionPayload::ListIntent(i)) if i.kind == ListIntentKind::SelectionChanged
        )));
        assert!(!recs.iter().any(|r| matches!(
            &r.payload,
            Some(ContentActionPayload::ListIntent(i)) if i.kind == ListIntentKind::Activated
        )));

        // Enabled: click emits Activated on both first and repeat click!
        h.root
            .find_mut(ComponentId(10))
            .unwrap()
            .component_mut::<KeyedSelectableListContent>()
            .unwrap()
            .set_activate_on_click(true);
        let recs = click(&mut h);
        assert!(recs.iter().any(|r| matches!(
            &r.payload,
            Some(ContentActionPayload::ListIntent(i)) if i.kind == ListIntentKind::Activated
        )));
        let recs_repeat = click(&mut h);
        assert!(recs_repeat.iter().any(|r| matches!(
            &r.payload,
            Some(ContentActionPayload::ListIntent(i)) if i.kind == ListIntentKind::Activated
        )));
    }
}
