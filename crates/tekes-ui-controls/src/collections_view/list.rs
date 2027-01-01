#![allow(clippy::too_many_arguments)]
use super::{
    CollectionAction, CollectionEvent, CollectionInteraction, CollectionItemLayout,
    CollectionLayout, ListActionSnapshot, ListInput, control_state, mounted_bounds, own_clip,
    paint_collection_focus, row_gap, row_height, row_height_for, row_key_target, visible,
};
use crate::{
    ButtonModel, ButtonSize, ButtonTextAlign, ButtonTextRenderer, ControlKey, extended::List,
    paint::ButtonVariant,
};
use tekes_ui_scene::{Point, Rect, Scene};
use tekes_ui_tokens::{Palette, proposal};

/// Runtime for the existing single-selection [`List`] model.
/// Runtime for the existing single-selection [`List`] model.
#[derive(Clone, Debug)]
struct ListViewIdentity {
    instance: std::sync::Arc<()>,
    revision: u64,
    arranged: bool,
    items: Vec<(crate::extended::ListItemKey, u64)>,
}
#[derive(Clone, Copy)]
enum ListLabels<'a> {
    Strings(&'a [String]),
    Keyed(&'a [crate::extended::KeyedListItem]),
}
impl ListLabels<'_> {
    fn get(&self, index: usize) -> &str {
        match self {
            Self::Strings(labels) => labels.get(index).map_or("", String::as_str),
            Self::Keyed(items) => items.get(index).map_or("", |i| i.name.as_str()),
        }
    }
}
#[derive(Clone, Debug)]
struct ListMeasureKey {
    width_bits: u32,
    trailing_reserve_bits: u32,
    font_size_bits: u32,
    backing_scale_bits: u32,
    compact: bool,
    navigation_layout: bool,
    keyed_revision: (std::sync::Arc<()>, u64),
    sizes: Vec<Option<tekes_ui_scene::Size>>,
}
impl ListMeasureKey {
    fn matches(
        &self,
        width: f32,
        trailing_reserve: f32,
        font_size: f32,
        backing_scale: f32,
        compact: bool,
        navigation_layout: bool,
        keyed: (&std::sync::Arc<()>, u64),
        sizes: &[Option<tekes_ui_scene::Size>],
    ) -> bool {
        self.width_bits == width.to_bits()
            && self.trailing_reserve_bits == trailing_reserve.to_bits()
            && self.font_size_bits == font_size.to_bits()
            && self.backing_scale_bits == backing_scale.to_bits()
            && self.compact == compact
            && self.navigation_layout == navigation_layout
            && std::sync::Arc::ptr_eq(&self.keyed_revision.0, keyed.0)
            && self.keyed_revision.1 == keyed.1
            && self.sizes.as_slice() == sizes
    }
}
#[derive(Clone, Debug)]
struct ListMeasureResult {
    key: ListMeasureKey,
    extents: Vec<tekes_ui_scene::Size>,
    heights: Vec<f32>,
    content_height: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ListTrailingAction {
    pub icon: String,
    pub accessible_name: String,
    /// Optional offset from the row's trailing content edge (points).
    /// When `> 0.0`, the trailing trigger sits immediately left of a fixed
    /// status/badge column (e.g. `22.0pt`) and does NOT shrink `content.width`
    /// so row status icons remain locked to the shared trailing axis.
    pub right_offset: f32,
}
impl Eq for ListTrailingAction {}
impl ListTrailingAction {
    pub fn new(icon: impl Into<String>, accessible_name: impl Into<String>) -> Self {
        Self {
            icon: icon.into(),
            accessible_name: accessible_name.into(),
            right_offset: 0.0,
        }
    }
    pub fn with_right_offset(mut self, offset: f32) -> Self {
        self.right_offset = if offset.is_finite() {
            offset.max(0.0)
        } else {
            0.0
        };
        self
    }
    /// Total trailing clearance in points required for full-width row content to
    /// clear this trailing trigger and its leading gap (`right_offset + size + gap`).
    /// Does not change `ListView`'s own layout reservation.
    pub fn content_clearance(&self) -> f32 {
        self.right_offset + TRAILING_ACTION_SIZE + TRAILING_ACTION_GAP
    }
}
/// Generic per-row direct action button placed immediately left of the row's
/// primary trailing context-menu action (aligned on the same
/// `size-icon-button-compact` axis pitch in navigation lists).
/// Carries no product/business semantics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRowAction {
    pub id: String,
    pub icon: String,
    pub accessible_name: String,
    /// When `true`, remains visible even when the row is not hovered/selected/focused.
    pub always_visible: bool,
    /// When `true`, renders muted and ignores pointer/accessibility activation.
    pub disabled: bool,
}
impl ListRowAction {
    pub fn new(
        id: impl Into<String>,
        icon: impl Into<String>,
        accessible_name: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            accessible_name: accessible_name.into(),
            always_visible: false,
            disabled: false,
        }
    }
    pub fn with_always_visible(mut self, always_visible: bool) -> Self {
        self.always_visible = always_visible;
        self
    }
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}
const TRAILING_ACTION_SIZE: f32 = 20.0;
const TRAILING_ACTION_GAP: f32 = 4.0;

#[derive(Clone, Debug)]
pub struct ListView {
    pub(super) layout: CollectionLayout,
    pub(super) state: CollectionInteraction,
    pub(super) disabled: bool,
    pub(super) compact: bool,
    pub(super) navigation_selection_fill_only: bool,
    pub(super) navigation_layout: bool,
    pub(super) activate_on_click: bool,
    pub(super) trailing_action: Option<ListTrailingAction>,
    pub(super) hovered_trailing: Option<usize>,
    pub(super) active_trailing: Option<usize>,
    retained_trailing_icons: Vec<crate::composition::IconImage>,
    pub(super) row_auxiliary_actions: Vec<Option<ListRowAction>>,
    progress_rows: std::collections::BTreeSet<usize>,
    pub(super) hovered_auxiliary: Option<usize>,
    pub(super) pressed_auxiliary: Option<usize>,
    retained_auxiliary_icons: Vec<crate::composition::IconImage>,
    pub(super) buttons: Vec<ButtonModel>,
    keyed: Option<ListViewIdentity>,
    pub(super) row_placements: Vec<crate::ButtonLayout>,
    pub(super) row_custom: Vec<bool>,
    pub(super) list_ancestor_clip: Option<Rect>,
    pub(super) unavailable_layout: CollectionLayout,
    pending_measure: Option<ListMeasureResult>,
    pub(crate) legacy_focused_row: Option<usize>,
    pub(crate) legacy_focus_requested: bool,
}
impl Default for ListView {
    fn default() -> Self {
        Self {
            layout: CollectionLayout::default(),
            state: CollectionInteraction {
                window_active: true,
                ..Default::default()
            },
            disabled: false,
            compact: false,
            navigation_selection_fill_only: false,
            navigation_layout: false,
            activate_on_click: false,
            trailing_action: None,
            hovered_trailing: None,
            active_trailing: None,
            retained_trailing_icons: Vec::new(),
            row_auxiliary_actions: Vec::new(),
            progress_rows: Default::default(),
            hovered_auxiliary: None,
            pressed_auxiliary: None,
            retained_auxiliary_icons: Vec::new(),
            buttons: Vec::new(),
            keyed: None,
            row_placements: Vec::new(),
            row_custom: Vec::new(),
            list_ancestor_clip: None,
            unavailable_layout: CollectionLayout::default(),
            pending_measure: None,
            legacy_focused_row: None,
            legacy_focus_requested: false,
        }
    }
}
impl ListView {
    pub fn new() -> Self {
        Self {
            state: CollectionInteraction {
                window_active: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    /// Opt a navigation list into a filled selection without an enclosing
    /// row stroke. The default List appearance and independent keyboard focus
    /// remain unchanged; this does not change row state, layout or hit targets.
    pub fn set_navigation_selection_fill_only(&mut self, fill_only: bool) {
        self.navigation_selection_fill_only = fill_only;
    }
    /// Opt list rows into emitting `CollectionEvent::Activated` on mouse pointer-up.
    pub fn set_activate_on_click(&mut self, activate: bool) {
        self.activate_on_click = activate;
    }
    /// Opt list rows into reserving a fixed trailing action slot (e.g. `…` menu trigger).
    /// Ordinary lists leave this `None` and keep exact existing geometry and chrome.
    pub fn set_trailing_action(&mut self, action: Option<ListTrailingAction>) {
        if self.trailing_action != action {
            self.trailing_action = action;
            self.hovered_trailing = None;
            self.active_trailing = None;
            self.pending_measure = None;
        }
    }
    pub fn trailing_action(&self) -> Option<&ListTrailingAction> {
        self.trailing_action.as_ref()
    }
    pub(crate) fn set_active_trailing_id(&mut self, id: Option<usize>) {
        self.active_trailing = id;
    }
    pub fn set_row_auxiliary_actions(&mut self, actions: Vec<Option<ListRowAction>>) {
        let had_any = self.has_auxiliary_actions();
        self.row_auxiliary_actions = actions;
        let has_any = self.has_auxiliary_actions();
        if had_any != has_any {
            self.pending_measure = None;
        }
        if let Some(pressed) = self.pressed_auxiliary
            && self
                .row_auxiliary_actions
                .get(pressed)
                .and_then(Option::as_ref)
                .is_none_or(|a| a.disabled)
        {
            self.pressed_auxiliary = None;
        }
        if let Some(hovered) = self.hovered_auxiliary
            && self
                .row_auxiliary_actions
                .get(hovered)
                .and_then(Option::as_ref)
                .is_none()
        {
            self.hovered_auxiliary = None;
        }
    }
    pub(crate) fn set_progress_rows(&mut self, rows: std::collections::BTreeSet<usize>) {
        if self.progress_rows.is_empty() != rows.is_empty() {
            self.pending_measure = None;
        }
        for target in [
            &mut self.pressed_auxiliary,
            &mut self.hovered_auxiliary,
            &mut self.hovered_trailing,
            &mut self.active_trailing,
        ] {
            if target.is_some_and(|id| rows.contains(&id)) {
                *target = None;
            }
        }
        self.progress_rows = rows;
    }
    pub fn row_auxiliary_action(&self, id: usize) -> Option<&ListRowAction> {
        if self.progress_rows.contains(&id) {
            return None;
        }
        self.row_auxiliary_actions.get(id).and_then(Option::as_ref)
    }
    pub fn has_auxiliary_actions(&self) -> bool {
        self.row_auxiliary_actions.iter().any(Option::is_some)
    }
    pub(crate) fn begin_auxiliary_press(&mut self, id: usize) -> bool {
        if self.disabled
            || !self.state.window_active
            || self
                .row_auxiliary_action(id)
                .is_none_or(|action| action.disabled)
        {
            return false;
        }
        self.pressed_auxiliary = Some(id);
        true
    }
    pub(crate) fn clear_auxiliary_press(&mut self) {
        self.pressed_auxiliary = None;
    }
    pub(crate) fn has_auxiliary_press(&self) -> bool {
        self.pressed_auxiliary.is_some()
    }
    pub(crate) fn finish_auxiliary_press(&mut self, point: Point) -> Option<(usize, String)> {
        let id = self.pressed_auxiliary.take()?;
        if self.disabled || !self.state.window_active {
            return None;
        }
        let (hit_id, _) = self.auxiliary_action_hit_id(point)?;
        if hit_id != id {
            return None;
        }
        let action = self.row_auxiliary_action(id)?;
        if action.disabled {
            return None;
        }
        Some((id, action.id.clone()))
    }
    fn nav_trailing_slot_width() -> f32 {
        proposal::metric("size", "size-icon-button-compact").unwrap_or(28.0)
    }
    fn trailing_reserved_width(&self) -> f32 {
        if self.navigation_layout {
            let slot_w = Self::nav_trailing_slot_width();
            let (_, nav_right) = self.nav_horizontal_insets().unwrap_or((8.0, 6.0));
            if self.has_auxiliary_actions() {
                let leftmost_from_max_x = if self.trailing_action.is_some() {
                    slot_w * 1.5 + TRAILING_ACTION_SIZE * 0.5
                } else {
                    slot_w * 0.5 + TRAILING_ACTION_SIZE * 0.5
                };
                (leftmost_from_max_x + TRAILING_ACTION_GAP - nav_right).max(0.0)
            } else if !self.progress_rows.is_empty()
                || matches!(&self.trailing_action, Some(spec) if spec.right_offset <= 0.0)
            {
                (slot_w * 0.5 + TRAILING_ACTION_SIZE * 0.5 + TRAILING_ACTION_GAP - nav_right)
                    .max(0.0)
            } else {
                0.0
            }
        } else {
            let primary = match &self.trailing_action {
                _ if !self.progress_rows.is_empty() => TRAILING_ACTION_SIZE + TRAILING_ACTION_GAP,
                Some(spec) if spec.right_offset <= 0.0 => {
                    TRAILING_ACTION_SIZE + TRAILING_ACTION_GAP
                }
                _ => 0.0,
            };
            let aux = if self.has_auxiliary_actions() {
                TRAILING_ACTION_SIZE + TRAILING_ACTION_GAP
            } else {
                0.0
            };
            primary + aux
        }
    }
    pub(crate) fn trailing_action_rect_for_row(&self, row: &CollectionItemLayout) -> Option<Rect> {
        if self.progress_rows.contains(&row.id) {
            return None;
        }
        let spec = self.trailing_action.as_ref()?;
        Some(self.trailing_slot_rect(row, spec.right_offset))
    }
    fn trailing_slot_rect(&self, row: &CollectionItemLayout, offset: f32) -> Rect {
        let side = TRAILING_ACTION_SIZE.min(row.frame.size.height);
        let offset = if offset.is_finite() {
            offset.max(0.0)
        } else {
            0.0
        };
        let right_inset = if self.navigation_layout {
            let slot_w = Self::nav_trailing_slot_width();
            (slot_w - side) * 0.5
        } else {
            8.0
        };
        let x = (row.frame.max_x() - right_inset - offset - side).max(row.frame.min_x());
        let y = row.frame.min_y() + (row.frame.size.height - side) * 0.5;
        Rect::new(x, y, side, side)
    }
    pub(crate) fn auxiliary_action_rect_for_row(&self, row: &CollectionItemLayout) -> Option<Rect> {
        self.row_auxiliary_action(row.id)?;
        let side = TRAILING_ACTION_SIZE.min(row.frame.size.height);
        let x = if self.navigation_layout {
            let slot_w = Self::nav_trailing_slot_width();
            let center_x = if self.trailing_action.is_some() {
                row.frame.max_x() - slot_w * 1.5
            } else {
                row.frame.max_x() - slot_w * 0.5
            };
            (center_x - side * 0.5).max(row.frame.min_x())
        } else if let Some(primary) = self.trailing_action_rect_for_row(row) {
            (primary.min_x() - TRAILING_ACTION_GAP - side).max(row.frame.min_x())
        } else {
            (row.frame.max_x() - 8.0 - side).max(row.frame.min_x())
        };
        let y = row.frame.min_y() + (row.frame.size.height - side) * 0.5;
        Some(Rect::new(x, y, side, side))
    }
    pub(crate) fn auxiliary_action_rect_for_id(&self, id: usize) -> Option<Rect> {
        let row = self.layout.items.iter().find(|item| item.id == id)?;
        let visible_frame = row.visible?;
        let rect = self.auxiliary_action_rect_for_row(row)?;
        rect.intersection(&visible_frame)
            .filter(|clipped| !clipped.is_empty())
            .map(|_| rect)
    }
    pub(crate) fn auxiliary_action_hit_raw(&self, point: Point) -> Option<(usize, Rect, bool)> {
        if self.disabled || !self.state.window_active {
            return None;
        }
        for row in &self.layout.items {
            let Some(visible_frame) = row.visible else {
                continue;
            };
            if !visible_frame.contains(point) {
                continue;
            }
            let Some(action) = self.row_auxiliary_action(row.id) else {
                continue;
            };
            if let Some(rect) = self.auxiliary_action_rect_for_row(row)
                && rect.contains(point)
            {
                return Some((row.id, rect, action.disabled));
            }
        }
        None
    }
    pub(crate) fn auxiliary_action_hit_id(&self, point: Point) -> Option<(usize, Rect)> {
        let (id, rect, disabled) = self.auxiliary_action_hit_raw(point)?;
        (!disabled).then_some((id, rect))
    }
    pub(crate) fn trailing_action_rect_for_id(&self, id: usize) -> Option<Rect> {
        let row = self.layout.items.iter().find(|item| item.id == id)?;
        let visible_frame = row.visible?;
        let rect = self.trailing_action_rect_for_row(row)?;
        rect.intersection(&visible_frame)
            .filter(|clipped| !clipped.is_empty())
            .map(|_| rect)
    }
    pub(crate) fn trailing_action_hit_id(&self, point: Point) -> Option<(usize, Rect)> {
        if self.disabled || !self.state.window_active || self.trailing_action.is_none() {
            return None;
        }
        for row in &self.layout.items {
            let Some(visible_frame) = row.visible else {
                continue;
            };
            if !visible_frame.contains(point) {
                continue;
            }
            if let Some(rect) = self.trailing_action_rect_for_row(row)
                && rect.contains(point)
            {
                return Some((row.id, rect));
            }
        }
        None
    }
    /// Use the existing Gallery sidebar row-height and gap tokens explicitly.
    /// Ordinary List metrics remain unchanged until this navigation opt-in.
    pub fn set_navigation_layout(&mut self, navigation: bool) {
        if self.navigation_layout != navigation {
            self.cancel();
            self.navigation_layout = navigation;
            self.pending_measure = None;
        }
    }
    pub fn with_compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
    pub fn set_compact(&mut self, compact: bool) {
        if self.compact != compact {
            self.cancel();
            self.compact = compact;
            self.pending_measure = None;
        }
    }
    pub fn compact(&self) -> bool {
        self.compact
    }
    pub(crate) fn navigation_layout(&self) -> bool {
        self.navigation_layout
    }
    fn metrics(&self) -> (f32, f32) {
        if self.navigation_layout {
            (
                proposal::metric("size", "size-nav-row-height").unwrap_or(28.0),
                proposal::metric("spacing", "space-nav-row-gap").unwrap_or(2.0),
            )
        } else {
            (row_height_for(self.compact), row_gap())
        }
    }
    fn nav_horizontal_insets(&self) -> Option<(f32, f32)> {
        self.navigation_layout.then(|| {
            let leading = proposal::metric("spacing", "space-nav-row-inset").unwrap_or(8.0);
            let slot_w = proposal::metric("size", "size-icon-button-compact").unwrap_or(28.0);
            let icon_w = proposal::metric("size", "size-icon-standard").unwrap_or(16.0);
            // Trailing inset aligns a 16pt trailing icon center to W - 22pt (slot center).
            let trailing = (slot_w - icon_w) * 0.5;
            (leading, trailing)
        })
    }
    fn content_horizontal_insets(&self) -> Option<(f32, f32)> {
        self.nav_horizontal_insets()
            .map(|(left, right)| (left, right + self.trailing_reserved_width()))
    }
    pub(crate) fn effective_content_width(
        &self,
        text: &mut impl ButtonTextRenderer,
        width: f32,
    ) -> f32 {
        if let Some((left, right)) = self.content_horizontal_insets() {
            (width - left - right).max(0.0)
        } else {
            (Self::content_width(text, width) - self.trailing_reserved_width()).max(0.0)
        }
    }
    fn measure_row_height(
        &self,
        text: &mut impl ButtonTextRenderer,
        extent: tekes_ui_scene::Size,
        width: f32,
        minimum: f32,
    ) -> f32 {
        if self.navigation_layout {
            let v_pad = tekes_ui_tokens::Spacing::Tight.value() * 2.0;
            (extent.height + v_pad).max(minimum)
        } else {
            ButtonModel::measure_content(
                text,
                extent,
                width,
                ButtonSize::Body,
                proposal::TextRole::UiBody,
            )
            .height
            .max(minimum)
        }
    }
    pub fn measure_rows(
        &self,
        text: &mut impl ButtonTextRenderer,
        labels: &[String],
        width: f32,
    ) -> tekes_ui_scene::Size {
        let (height, gap) = self.metrics();
        Self::measure_content_rows_with_metrics(
            text,
            labels,
            &(0..labels.len()).collect::<Vec<_>>(),
            width,
            &[],
            height,
            gap,
        )
    }
    /// Intrinsic height using the same default row metrics as painting.
    pub fn measure(
        text: &mut impl ButtonTextRenderer,
        labels: &[String],
        width: f32,
    ) -> tekes_ui_scene::Size {
        Self::measure_content_rows(
            text,
            labels,
            &(0..labels.len()).collect::<Vec<_>>(),
            width,
            &[],
        )
    }
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        if disabled {
            self.state.blur();
        }
    }
    pub fn focus(&mut self, index: usize, keyboard: bool) {
        if self.keyed.is_some() || self.disabled || !self.state.window_active {
            return;
        }
        self.state.focus(index, keyboard);
    }
    pub fn blur(&mut self) {
        self.state.blur();
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.state.set_window_active(active);
    }
    pub fn layout(&self) -> &CollectionLayout {
        if self.keyed.is_some() {
            &self.unavailable_layout
        } else {
            &self.layout
        }
    }
    pub fn render(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &List,
        labels: &[String],
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
    ) -> CollectionLayout {
        self.leave_keyed();
        let ids = (0..model.count.min(labels.len())).collect::<Vec<_>>();
        self.render_rows(
            scene,
            text,
            model,
            ListLabels::Strings(labels),
            &ids,
            frame,
            clip,
            palette,
            1.0,
        )
    }
    pub fn render_scaled(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &List,
        labels: &[String],
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        scale: f32,
    ) -> CollectionLayout {
        self.leave_keyed();
        let ids = (0..model.count.min(labels.len())).collect::<Vec<_>>();
        self.render_rows(
            scene,
            text,
            model,
            ListLabels::Strings(labels),
            &ids,
            frame,
            clip,
            palette,
            scale,
        )
    }
    fn render_rows(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &List,
        labels: ListLabels<'_>,
        ids: &[usize],
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        scale: f32,
    ) -> CollectionLayout {
        self.arrange_rows(text, labels, ids, frame, clip, scale, &[], None);
        self.paint_rows(scene, text, model, labels, palette, None, frame, clip);
        self.layout.clone()
    }
    fn row_size(
        text: &mut impl ButtonTextRenderer,
        label: &str,
        custom: Option<tekes_ui_scene::Size>,
        width: f32,
    ) -> tekes_ui_scene::Size {
        match custom {
            Some(size) => ButtonModel::measure_content(
                text,
                size,
                width,
                ButtonSize::Body,
                proposal::TextRole::UiBody,
            ),
            None => ButtonModel::measure(
                text,
                label,
                width,
                ButtonSize::Body,
                proposal::TextRole::UiBody,
            ),
        }
    }
    pub(crate) fn content_width(text: &mut impl ButtonTextRenderer, width: f32) -> f32 {
        crate::ButtonLayout::resolve_with_text(
            text,
            Rect::new(0., 0., width, 0.),
            None,
            tekes_ui_scene::Size::default(),
            ButtonSize::Body,
            proposal::TextRole::UiBody,
            ButtonTextAlign::Leading,
            crate::ButtonFramePolicy::Minimum,
        )
        .content
        .size
        .width
    }
    pub(crate) fn measure_content_rows(
        text: &mut impl ButtonTextRenderer,
        labels: &[String],
        ids: &[usize],
        width: f32,
        sizes: &[Option<tekes_ui_scene::Size>],
    ) -> tekes_ui_scene::Size {
        Self::measure_content_rows_with_metrics(
            text,
            labels,
            ids,
            width,
            sizes,
            row_height(),
            row_gap(),
        )
    }
    fn measure_content_rows_with_metrics(
        text: &mut impl ButtonTextRenderer,
        labels: &[String],
        ids: &[usize],
        width: f32,
        sizes: &[Option<tekes_ui_scene::Size>],
        minimum: f32,
        gap: f32,
    ) -> tekes_ui_scene::Size {
        let h = ids
            .iter()
            .map(|i| {
                Self::row_size(text, &labels[*i], sizes.get(*i).copied().flatten(), width)
                    .height
                    .max(minimum)
            })
            .sum::<f32>()
            + gap * ids.len().saturating_sub(1) as f32;
        tekes_ui_scene::Size::new(width, h)
    }
    pub(crate) fn measure_content_keyed(
        &mut self,
        text: &mut impl ButtonTextRenderer,
        model: &crate::extended::KeyedList,
        width: f32,
        sizes: &[Option<tekes_ui_scene::Size>],
    ) -> tekes_ui_scene::Size {
        let (minimum, gap) = self.metrics();
        let labels = ListLabels::Keyed(&model.snapshot().items);
        let ids = model.display_indices();
        let width = width.max(0.);
        let content_width = self.effective_content_width(text, width);
        let mut extents = Vec::with_capacity(ids.len());
        let mut heights = Vec::with_capacity(ids.len());
        for &id in ids {
            let custom = sizes.get(id).copied().flatten();
            let extent = custom.unwrap_or_else(|| {
                let label = labels.get(id);
                if label.is_empty() {
                    tekes_ui_scene::Size::default()
                } else {
                    text.measure(label, proposal::TextRole::UiBody, content_width)
                }
            });
            let h = self.measure_row_height(text, extent, width, minimum);
            extents.push(extent);
            heights.push(h);
        }
        let content_height = heights.iter().sum::<f32>() + gap * ids.len().saturating_sub(1) as f32;
        self.pending_measure = Some(ListMeasureResult {
            key: ListMeasureKey {
                width_bits: width.to_bits(),
                trailing_reserve_bits: self.trailing_reserved_width().to_bits(),
                font_size_bits: text
                    .resolved_font_size(proposal::TextRole::UiBody)
                    .to_bits(),
                backing_scale_bits: text.backing_scale().to_bits(),
                compact: self.compact,
                navigation_layout: self.navigation_layout,
                keyed_revision: (model.view_identity(), model.revision()),
                sizes: sizes.to_vec(),
            },
            extents,
            heights,
            content_height,
        });
        tekes_ui_scene::Size::new(width, content_height)
    }
    fn arrange_rows(
        &mut self,
        text: &mut impl ButtonTextRenderer,
        labels: ListLabels<'_>,
        ids: &[usize],
        frame: Rect,
        clip: Option<Rect>,
        scale: f32,
        sizes: &[Option<tekes_ui_scene::Size>],
        keyed: Option<(&std::sync::Arc<()>, u64)>,
    ) {
        self.list_ancestor_clip = clip;
        self.state.retain_ids(ids);
        self.row_placements.clear();
        self.row_custom.clear();
        let (minimum, gap) = self.metrics();
        let rh = minimum
            * if scale.is_finite() && scale > 0. {
                scale
            } else {
                1.
            };
        let frame_width = frame.size.width.max(0.);
        let pending = self.pending_measure.take();
        let cached = if let Some((id, rev)) = keyed
            && let Some(cache) = pending
            && (scale - 1.0).abs() <= f32::EPSILON
            && cache.key.matches(
                frame_width,
                self.trailing_reserved_width(),
                text.resolved_font_size(proposal::TextRole::UiBody),
                text.backing_scale(),
                self.compact,
                self.navigation_layout,
                (id, rev),
                sizes,
            ) {
            Some(cache)
        } else {
            None
        };
        let (extents, heights, content_height) = if let Some(cache) = cached {
            (cache.extents, cache.heights, cache.content_height)
        } else {
            let content_width = self.effective_content_width(text, frame_width);
            let mut extents = Vec::with_capacity(ids.len());
            let mut heights = Vec::with_capacity(ids.len());
            for &id in ids {
                let custom = sizes.get(id).copied().flatten();
                let extent = custom.unwrap_or_else(|| {
                    let label = labels.get(id);
                    if label.is_empty() {
                        tekes_ui_scene::Size::default()
                    } else {
                        text.measure(label, proposal::TextRole::UiBody, content_width)
                    }
                });
                let h = self.measure_row_height(text, extent, frame_width, rh);
                extents.push(extent);
                heights.push(h);
            }
            let content_height =
                heights.iter().sum::<f32>() + gap * ids.len().saturating_sub(1) as f32;
            (extents, heights, content_height)
        };
        self.layout = CollectionLayout {
            frame,
            visible: own_clip(frame, clip),
            content_height,
            items: Vec::with_capacity(ids.len()),
        };
        if !mounted_bounds(frame, clip) {
            self.state.blur();
            return;
        }
        if self.layout.visible.is_none() {
            self.state.captured = None;
            self.state.hovered = None;
        }
        self.buttons.resize_with(ids.len(), ButtonModel::default);
        self.buttons.truncate(ids.len());
        let mut y = frame.min_y();
        let nav_insets = self.nav_horizontal_insets();
        let content_insets = self.content_horizontal_insets();
        let trailing_reserve = self.trailing_reserved_width();
        for (ordinal, &id) in ids.iter().enumerate() {
            let custom = sizes.get(id).copied().flatten();
            let extent = extents[ordinal];
            let r = Rect::new(frame.min_x(), y, frame.size.width, heights[ordinal]);
            let mut layout = crate::ButtonLayout::resolve_with_text_and_insets(
                text,
                r,
                self.layout.visible,
                extent,
                ButtonSize::Body,
                proposal::TextRole::UiBody,
                ButtonTextAlign::Leading,
                crate::ButtonFramePolicy::Minimum,
                content_insets.or(nav_insets),
            );
            if content_insets.is_none() && trailing_reserve > 0.0 {
                layout.content.size.width = (layout.content.size.width - trailing_reserve).max(0.0);
            }
            // None is absence of viewport authority, not an unbounded clip.
            layout.visible = visible(layout.frame, self.layout.visible);
            self.layout.items.push(CollectionItemLayout {
                id,
                frame: r,
                visible: layout.visible,
                depth: 0,
            });
            self.row_placements.push(layout);
            self.row_custom.push(custom.is_some());
            y += heights[ordinal] + gap;
        }
    }
    fn paint_rows(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &List,
        labels: ListLabels<'_>,
        palette: Palette,
        surface: Option<&'static str>,
        frame: Rect,
        clip: Option<Rect>,
    ) {
        let Some(own) = self.layout.visible else {
            return;
        };
        let start = self
            .layout
            .items
            .partition_point(|item| item.frame.max_y() <= own.min_y());
        let end = start
            + self.layout.items[start..].partition_point(|item| item.frame.min_y() < own.max_y());
        let row_radius = tekes_ui_scene::CornerRadii::uniform(
            proposal::metric("radius", "radius-row").expect("List row radius token"),
        );
        let nav_insets = self.nav_horizontal_insets();
        self.retained_trailing_icons.clear();
        self.retained_auxiliary_icons.clear();
        scene.push_clip(own);
        for (offset, row) in self.layout.items[start..end].iter().enumerate() {
            let ordinal = start + offset;
            let button = &mut self.buttons[ordinal];
            button.set_selection_fill_only(self.navigation_selection_fill_only);
            button.set_corner_radii(Some(row_radius));
            button.set_horizontal_inset_override(nav_insets);
            button.state = control_state(
                model.selected == Some(row.id),
                self.state.hovered == Some(row.id),
                self.state.focused == Some(row.id) && self.state.window_active,
                self.disabled,
                self.state.captured == Some(row.id),
            );
            // A List row is content on its parent, not a separate Quiet-button
            // card. Use the same Surface states for default and declared hosts.
            button.set_surface(surface.unwrap_or("canvas"));
            button.paint_prepared_segment(
                scene,
                text,
                if self.row_custom[ordinal] {
                    ""
                } else {
                    labels.get(row.id)
                },
                self.row_placements[ordinal],
                Some(own),
                palette,
                ButtonSize::Body,
                proposal::TextRole::UiBody,
                // List backgrounds belong only to selection and current hover.
                // Exit motion may continue for ink, but must not paint old rows.
                !button.state.selected && !button.state.hovered,
            );
            let row_revealed = !self.disabled
                && (button.state.hovered
                    || button.state.selected
                    || (button.state.focused && self.state.window_active)
                    || self.active_trailing == Some(row.id)
                    || self.hovered_auxiliary == Some(row.id)
                    || self.pressed_auxiliary == Some(row.id));
            let row_colors =
                button.surface_colors(palette, ButtonVariant::Quiet, surface.unwrap_or("canvas"));
            let row_icon_color = row_colors.icon;
            let paint_action =
                |scene: &mut Scene,
                 text: &mut dyn ButtonTextRenderer,
                 icon_name: &str,
                 trigger_rect: Rect,
                 icon_color: tekes_ui_tokens::Rgba,
                 hovered_trigger: bool,
                 progress: bool,
                 opacity: f32,
                 retained: &mut Vec<crate::composition::IconImage>| {
                    if hovered_trigger {
                        // A nested quiet action sits on an already hovered or selected
                        // row. Apply the button's state change over that row, otherwise
                        // the two identical hover fills can hide the button.
                        let background = |hovered| {
                            crate::paint::button_surface_colors(
                                palette,
                                surface.unwrap_or("canvas"),
                                control_state(false, hovered, false, false, false),
                                ButtonVariant::Quiet,
                                if hovered { 1.0 } else { 0.0 },
                                0.0,
                            )
                            .background
                        };
                        let rest = background(false);
                        let hover = background(true);
                        let base = row_colors.background;
                        let fill = tekes_ui_tokens::Rgba::new(
                            (base.r + hover.r - rest.r).clamp(0.0, 1.0),
                            (base.g + hover.g - rest.g).clamp(0.0, 1.0),
                            (base.b + hover.b - rest.b).clamp(0.0, 1.0),
                            hover.a,
                        );
                        let radius = proposal::metric("radius", "radius-compact").unwrap_or(5.0);
                        scene.push_quad(
                            tekes_ui_scene::Quad::new(trigger_rect, fill)
                                .with_corner_radius(radius),
                        );
                    }
                    let icon_side = proposal::metric("size", "size-icon-small")
                        .unwrap_or(14.0)
                        .min(trigger_rect.size.width)
                        .min(trigger_rect.size.height);
                    let backing = text.backing_scale();
                    if let Some(service) = text.icon_renderer()
                        && let Ok(image) =
                            service.prepare_icon(icon_name, icon_side, backing, icon_color)
                    {
                        let icon_rect = Rect::new(
                            trigger_rect.min_x() + (trigger_rect.size.width - icon_side) * 0.5,
                            trigger_rect.min_y() + (trigger_rect.size.height - icon_side) * 0.5,
                            icon_side,
                            icon_side,
                        );
                        let quad = tekes_ui_scene::ImageQuad {
                            rect: icon_rect,
                            image: image.id(),
                            opacity,
                        };
                        if progress
                            && text.animation_frames_allowed()
                            && let Some(motion) = text.motion_context()
                        {
                            // Use the host clock, not a per-row timer. A recycled row or
                            // streaming update never restarts the turn.
                            let period = if motion.reduced_motion { 2.0 } else { 1.0 };
                            let phase = (motion.now.as_secs_f64() / period).fract() as f32;
                            scene.push_transformed_image(
                                tekes_ui_scene::TransformedImageQuad::new(
                                    quad,
                                    phase * std::f32::consts::TAU,
                                ),
                            );
                            text.request_animation_frame();
                        } else {
                            scene.push_image(quad);
                        }
                        retained.push(image);
                    }
                };
            if self.progress_rows.contains(&row.id) {
                let slot = self.trailing_slot_rect(row, 0.0);
                if slot.intersection(&own).is_some_and(|r| !r.is_empty()) {
                    paint_action(
                        scene,
                        text,
                        "tekes-progress",
                        slot,
                        row_icon_color,
                        false,
                        true,
                        1.0,
                        &mut self.retained_trailing_icons,
                    );
                }
                continue;
            }
            if let Some(aux) = self.row_auxiliary_action(row.id).cloned()
                && !self.disabled
                && (aux.always_visible || row_revealed)
                && let Some(aux_rect) = self.auxiliary_action_rect_for_row(row)
            {
                let hovered_aux = !aux.disabled
                    && (self.hovered_auxiliary == Some(row.id)
                        || self.pressed_auxiliary == Some(row.id));
                let opacity = if aux.disabled { 0.4 } else { 1.0 };
                paint_action(
                    scene,
                    text,
                    &aux.icon,
                    aux_rect,
                    row_icon_color,
                    hovered_aux,
                    false,
                    opacity,
                    &mut self.retained_auxiliary_icons,
                );
            }
            if row_revealed
                && let Some(trailing) = &self.trailing_action
                && let Some(trigger_rect) = self.trailing_action_rect_for_row(row)
            {
                let hovered_trigger =
                    self.hovered_trailing == Some(row.id) || self.active_trailing == Some(row.id);
                paint_action(
                    scene,
                    text,
                    &trailing.icon,
                    trigger_rect,
                    row_icon_color,
                    hovered_trigger,
                    false,
                    1.0,
                    &mut self.retained_trailing_icons,
                );
            }
        }
        scene.pop_clip();
        if !self.disabled
            && self.state.window_active
            && self.state.focus_visible
            && let Some(row) = self.layout.items[start..end]
                .iter()
                .find(|i| Some(i.id) == self.state.focused)
        {
            paint_collection_focus(scene, row, frame, clip, palette);
        }
    }
    pub(crate) fn invalidate_list_layout(&mut self, model: &crate::extended::KeyedList) {
        self.guard_list(model);
        self.cancel();
        self.layout = CollectionLayout::default();
        self.row_placements.clear();
        self.pending_measure = None;
        if let Some(k) = &mut self.keyed {
            k.arranged = false;
        }
    }
    pub(crate) fn arrange_content_keyed(
        &mut self,
        text: &mut impl ButtonTextRenderer,
        model: &crate::extended::KeyedList,
        frame: Rect,
        clip: Option<Rect>,
        sizes: &[Option<tekes_ui_scene::Size>],
    ) {
        self.guard_list(model);
        let keyed_id = model.view_identity();
        self.arrange_rows(
            text,
            ListLabels::Keyed(&model.snapshot().items),
            model.display_indices(),
            frame,
            clip,
            1.,
            sizes,
            Some((&keyed_id, model.revision())),
        );
        self.keyed.as_mut().expect("guarded list").arranged = true;
    }
    pub(crate) fn paint_content_keyed(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &crate::extended::KeyedList,
        palette: Palette,
        surface: Option<&'static str>,
    ) {
        if !self.list_current(model) {
            return;
        }
        self.paint_rows(
            scene,
            text,
            model.original(),
            ListLabels::Keyed(&model.snapshot().items),
            palette,
            surface,
            self.layout.frame,
            self.list_ancestor_clip,
        );
    }
    pub(crate) fn list_content_frame_at(&self, ordinal: usize) -> Option<Rect> {
        self.row_placements.get(ordinal).map(|p| p.content)
    }
    pub(crate) fn visible_row_range(&self) -> std::ops::Range<usize> {
        let Some(own) = self.layout.visible else {
            return 0..0;
        };
        let start = self
            .layout
            .items
            .partition_point(|item| item.frame.max_y() <= own.min_y());
        let end = start
            + self.layout.items[start..].partition_point(|item| item.frame.min_y() < own.max_y());
        start..end
    }
    pub(crate) fn list_row_ink_at(
        &self,
        ordinal: usize,
        palette: Palette,
        surface: Option<&str>,
    ) -> Option<(tekes_ui_tokens::Rgba, tekes_ui_tokens::Rgba)> {
        let b = self.buttons.get(ordinal)?;
        let c = b.surface_colors(palette, ButtonVariant::Quiet, surface.unwrap_or("canvas"));
        Some((c.text, c.icon))
    }
    pub fn pointer_move(&mut self, point: Point) -> bool {
        if self.keyed.is_some() {
            return false;
        }
        self.pointer_move_impl(point)
    }
    fn pointer_move_impl(&mut self, point: Point) -> bool {
        if self.disabled || !self.state.window_active {
            let changed = self.state.hovered.take().is_some()
                | self.hovered_trailing.take().is_some()
                | self.hovered_auxiliary.take().is_some();
            return changed;
        }
        let next = self
            .layout
            .items
            .iter()
            .find(|i| i.visible.is_some_and(|r| r.contains(point)))
            .map(|i| i.id);
        let next_trailing = self.trailing_action_hit_id(point).map(|(id, _)| id);
        let next_auxiliary = self.auxiliary_action_hit_id(point).map(|(id, _)| id);
        let changed = self.state.hovered != next
            || self.hovered_trailing != next_trailing
            || self.hovered_auxiliary != next_auxiliary;
        self.state.hovered = next;
        self.hovered_trailing = next_trailing;
        self.hovered_auxiliary = next_auxiliary;
        changed
    }
    pub fn pointer_down(&mut self, point: Point, model: &mut List) -> CollectionEvent {
        if self.keyed.is_some() {
            return CollectionEvent::Ignored;
        }
        self.pointer_down_impl(point, model)
    }
    fn decide_list_down(&self, point: Point, model: &List) -> Option<CollectionAction> {
        if self.disabled || !self.state.window_active {
            return None;
        }
        let id = self
            .layout
            .items
            .iter()
            .find(|r| r.visible.is_some_and(|r| r.contains(point)))?
            .id;
        if id >= model.count {
            return None;
        }
        Some(CollectionAction {
            id,
            header: false,
            keyboard: false,
            capture: true,
            select: true,
            sort: false,
            next_sort: None,
            event: if model.selected != Some(id) {
                CollectionEvent::Changed
            } else {
                CollectionEvent::Handled
            },
        })
    }
    fn pointer_down_impl(&mut self, point: Point, model: &mut List) -> CollectionEvent {
        let Some(p) = self.decide_list_down(point, model) else {
            return CollectionEvent::Ignored;
        };
        let event = p.event;
        self.apply_list_action(p, model);
        event
    }
    pub(crate) fn list_action_snapshot(&self) -> ListActionSnapshot {
        ListActionSnapshot {
            layout: self.layout.clone(),
            state: self.state.clone(),
            disabled: self.disabled,
        }
    }
    pub(crate) fn prepare_list_down(
        &self,
        point: Point,
        model: &crate::extended::KeyedList,
    ) -> Option<CollectionAction> {
        if !self.list_current(model) {
            return None;
        }
        self.decide_list_down(point, model.original())
    }
    pub(crate) fn prepare_list_part(
        &self,
        key: crate::extended::ListItemKey,
        press: bool,
        model: &crate::extended::KeyedList,
    ) -> Option<CollectionAction> {
        if !self.list_current(model) || self.disabled || !self.state.window_active {
            return None;
        }
        let id = model
            .item_index(key)
            .filter(|id| self.layout.items.iter().any(|r| r.id == *id))?;
        Some(CollectionAction {
            id,
            header: false,
            keyboard: true,
            capture: false,
            select: press,
            sort: false,
            next_sort: None,
            event: if press {
                CollectionEvent::Activated(id)
            } else {
                CollectionEvent::Changed
            },
        })
    }
    pub(crate) fn apply_list_action(&mut self, p: CollectionAction, model: &mut List) {
        self.state.focus(p.id, p.keyboard);
        if p.capture {
            self.state.captured = Some(p.id);
        }
        if p.select {
            model.selected = Some(p.id);
        }
    }
    pub fn pointer_up(&mut self, point: Point, model: &mut List) -> CollectionEvent {
        if self.keyed.is_some() {
            return CollectionEvent::Ignored;
        }
        self.pointer_up_impl(point, model)
    }
    fn pointer_up_impl(&mut self, point: Point, model: &mut List) -> CollectionEvent {
        let Some(id) = self.state.captured.take() else {
            return CollectionEvent::Ignored;
        };
        if !self.state.window_active || self.disabled || id >= model.count {
            return CollectionEvent::Ignored;
        }
        if self
            .layout
            .items
            .iter()
            .any(|i| i.id == id && i.visible.is_some_and(|r| r.contains(point)))
        {
            let changed = model.select(id);
            if self.activate_on_click {
                CollectionEvent::Activated(id)
            } else if changed {
                CollectionEvent::Changed
            } else {
                CollectionEvent::Handled
            }
        } else {
            CollectionEvent::Handled
        }
    }
    pub fn key(&mut self, key: ControlKey, down: bool, model: &mut List) -> CollectionEvent {
        if self.keyed.is_some() {
            return CollectionEvent::Ignored;
        }
        self.key_impl(key, down, model)
    }
    fn key_impl(&mut self, key: ControlKey, down: bool, model: &mut List) -> CollectionEvent {
        if !down || self.disabled || !self.state.window_active {
            return CollectionEvent::Ignored;
        }
        // Cancellation belongs to the held input, even if its source became
        // unavailable. An unowned Escape remains available to the parent.
        if key == ControlKey::Escape {
            return if self.state.cancel_capture() {
                CollectionEvent::Handled
            } else {
                CollectionEvent::Ignored
            };
        }
        let Some(id) = self.state.focused else {
            return CollectionEvent::Ignored;
        };
        if !self.layout.items.iter().any(|item| item.id == id) || id >= model.count {
            return CollectionEvent::Ignored;
        }
        if key == ControlKey::Enter {
            self.state.focus_visible = true;
            model.select(id);
            return CollectionEvent::Activated(id);
        }
        if !matches!(
            key,
            ControlKey::Up | ControlKey::Down | ControlKey::Home | ControlKey::End
        ) {
            return CollectionEvent::Ignored;
        }
        self.state.focus_visible = true;
        // Ancestor clipping limits pointer hits, not logical keyboard targets.
        // Hosts use the focused row frame to reveal content after navigation.
        let ids = self
            .layout
            .items
            .iter()
            .filter(|item| item.id < model.count)
            .map(|item| item.id)
            .collect::<Vec<_>>();
        let target = row_key_target(key, id, &ids).unwrap_or(id);
        self.state.focus(target, true);
        if model.select(target) {
            CollectionEvent::Changed
        } else {
            CollectionEvent::Handled
        }
    }
    pub(crate) fn hovered_content_row_id(&self) -> Option<usize> {
        if self.disabled || !self.state.window_active {
            return None;
        }
        let id = self.state.hovered?;
        if self.hovered_trailing == Some(id)
            || self.hovered_auxiliary == Some(id)
            || self.active_trailing == Some(id)
        {
            return None;
        }
        Some(id)
    }
    pub fn cancel(&mut self) {
        self.state.cancel_capture();
        self.hovered_trailing = None;
        self.hovered_auxiliary = None;
        self.pressed_auxiliary = None;
    }
    fn list_current(&self, model: &crate::extended::KeyedList) -> bool {
        self.keyed.as_ref().is_some_and(|k| {
            k.arranged
                && std::sync::Arc::ptr_eq(&k.instance, &model.view_identity())
                && k.revision == model.revision()
        })
    }
    fn leave_keyed(&mut self) {
        if self.keyed.take().is_some() {
            self.state.blur();
            self.layout = CollectionLayout::default();
            self.buttons.clear();
            self.pending_measure = None;
        }
    }
    fn guard_list(&mut self, model: &crate::extended::KeyedList) {
        let instance = model.view_identity();
        if self.keyed.as_ref().is_some_and(|k| {
            std::sync::Arc::ptr_eq(&k.instance, &instance) && k.revision == model.revision()
        }) {
            return;
        }
        let items = model
            .snapshot()
            .items
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    r.key,
                    model.item_incarnation(i).expect("validated list item"),
                )
            })
            .collect();
        self.accept_list_identity(instance, model.revision(), items, model.display_indices());
    }
    fn accept_list_identity(
        &mut self,
        instance: std::sync::Arc<()>,
        revision: u64,
        items: Vec<(crate::extended::ListItemKey, u64)>,
        displayed: &[usize],
    ) {
        let focused = self
            .keyed
            .as_ref()
            .filter(|k| std::sync::Arc::ptr_eq(&k.instance, &instance))
            .and_then(|k| self.state.focused.and_then(|i| k.items.get(i)))
            .and_then(|old| items.iter().position(|new| new == old))
            .filter(|i| displayed.contains(i));
        self.state.focused = focused;
        if focused.is_none() {
            self.state.focus_visible = false;
        }
        self.state.captured = None;
        self.state.hovered = None;
        self.hovered_trailing = None;
        self.active_trailing = None;
        self.hovered_auxiliary = None;
        self.pressed_auxiliary = None;
        self.layout = CollectionLayout::default();
        self.row_placements.clear();
        self.pending_measure = None;
        for b in &mut self.buttons {
            b.clear_layout();
        }
        self.keyed = Some(ListViewIdentity {
            instance,
            revision,
            arranged: false,
            items,
        });
    }
    /// Prepare focus mapping/capture cancellation and all identity storage before
    /// the original model commits. No second model or selection authority.
    pub(crate) fn prepare_list_update(
        &self,
        model: &crate::extended::KeyedList,
        stage: &crate::extended::ListStage,
    ) -> Self {
        let mut view = self.clone();
        let items = stage
            .snapshot
            .items
            .iter()
            .zip(&stage.incarnations)
            .map(|(r, n)| (r.key, *n))
            .collect();
        view.accept_list_identity(
            model.view_identity(),
            stage.reconcile.revision,
            items,
            &stage.display_indices,
        );
        view
    }
    /// Pure query: no reconciliation or geometry publication on stale input.
    pub fn layout_keyed(&self, model: &crate::extended::KeyedList) -> Option<&CollectionLayout> {
        self.list_current(model).then_some(&self.layout)
    }
    pub fn focused_index_keyed(&self, model: &crate::extended::KeyedList) -> Option<usize> {
        self.list_current(model)
            .then_some(self.state.focused)
            .flatten()
    }
    pub fn focused_keyed(
        &self,
        model: &crate::extended::KeyedList,
    ) -> Option<crate::extended::ListItemKey> {
        self.focused_index_keyed(model)
            .and_then(|i| model.item_key(i))
    }
    /// The same original metrics/chrome, arranged in logical display order.
    pub fn render_keyed(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &crate::extended::KeyedList,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
    ) -> CollectionLayout {
        self.render_keyed_scaled(scene, text, model, frame, clip, palette, 1.0)
    }
    pub fn render_keyed_scaled(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &crate::extended::KeyedList,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        scale: f32,
    ) -> CollectionLayout {
        self.guard_list(model);
        let layout = self.render_rows(
            scene,
            text,
            model.original(),
            ListLabels::Keyed(&model.snapshot().items),
            model.display_indices(),
            frame,
            clip,
            palette,
            scale,
        );
        self.keyed.as_mut().expect("guarded list").arranged = true;
        layout
    }
    pub fn focus_keyed(&mut self, keyboard: bool, model: &crate::extended::KeyedList) -> bool {
        self.guard_list(model);
        let Some(key) = model
            .original()
            .selected
            .or_else(|| model.display_indices().first().copied())
            .and_then(|i| model.item_key(i))
        else {
            return false;
        };
        self.focus_item_keyed(key, keyboard, model)
    }
    pub fn focus_item_keyed(
        &mut self,
        key: crate::extended::ListItemKey,
        keyboard: bool,
        model: &crate::extended::KeyedList,
    ) -> bool {
        self.guard_list(model);
        if !self.list_current(model) || self.disabled || !self.state.window_active {
            return false;
        }
        let Some(i) = model
            .item_index(key)
            .filter(|i| self.layout.items.iter().any(|r| r.id == *i))
        else {
            return false;
        };
        self.state.focus(i, keyboard);
        true
    }
    pub fn pointer_move_keyed(&mut self, point: Point, model: &crate::extended::KeyedList) -> bool {
        self.guard_list(model);
        self.list_current(model) && self.pointer_move_impl(point)
    }
    fn input_keyed(
        &mut self,
        input: ListInput,
        model: &mut crate::extended::KeyedList,
    ) -> CollectionEvent {
        self.guard_list(model);
        if !self.list_current(model) {
            return CollectionEvent::Ignored;
        }
        model.view_input(self, input)
    }
    pub fn pointer_down_keyed(
        &mut self,
        point: Point,
        model: &mut crate::extended::KeyedList,
    ) -> CollectionEvent {
        self.input_keyed(ListInput::Down(point), model)
    }
    pub fn pointer_up_keyed(
        &mut self,
        point: Point,
        model: &mut crate::extended::KeyedList,
    ) -> CollectionEvent {
        self.input_keyed(ListInput::Up(point), model)
    }
    pub fn key_keyed(
        &mut self,
        key: ControlKey,
        down: bool,
        model: &mut crate::extended::KeyedList,
    ) -> CollectionEvent {
        self.input_keyed(ListInput::Key(key, down), model)
    }
    pub(crate) fn reduce_list(&mut self, input: ListInput, model: &mut List) -> CollectionEvent {
        match input {
            ListInput::Down(point) => self.pointer_down_impl(point, model),
            ListInput::Up(point) => self.pointer_up_impl(point, model),
            ListInput::Key(key, down) => self.key_impl(key, down, model),
        }
    }
}
