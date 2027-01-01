//! Original Menu composition; input and painting stay in MenuRuntime.
use super::*;
use crate::feedback_view::{MenuEvent, MenuView, MenuWheelInput};

/// Controlled declarations for the original Menu runtime. Values identify an
/// entry among its siblings; the delivered path includes all submenu values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item {
        value: String,
        label: String,
        checked: Option<bool>,
        disabled: bool,
    },
    Submenu {
        value: String,
        label: String,
        disabled: bool,
        entries: Vec<MenuEntry>,
    },
    Separator,
}
impl MenuEntry {
    pub fn item(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self::Item {
            value: value.into(),
            label: label.into(),
            checked: None,
            disabled: false,
        }
    }
    pub fn submenu(value: impl Into<String>, label: impl Into<String>, entries: Vec<Self>) -> Self {
        Self::Submenu {
            value: value.into(),
            label: label.into(),
            disabled: false,
            entries,
        }
    }
    fn label(&self) -> &str {
        match self {
            Self::Item { label, .. } | Self::Submenu { label, .. } => label,
            Self::Separator => "",
        }
    }
    fn value(&self) -> Option<&str> {
        match self {
            Self::Item { value, .. } | Self::Submenu { value, .. } => Some(value),
            Self::Separator => None,
        }
    }
    fn style(&self) -> crate::composite::MenuRowStyle {
        match self {
            Self::Item {
                checked, disabled, ..
            } => crate::composite::MenuRowStyle {
                checked: *checked,
                disabled: *disabled,
                ..Default::default()
            },
            Self::Submenu { disabled, .. } => crate::composite::MenuRowStyle {
                submenu: true,
                disabled: *disabled,
                ..Default::default()
            },
            Self::Separator => crate::composite::MenuRowStyle {
                separator: true,
                ..Default::default()
            },
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEntriesError {
    EmptyValue,
    DuplicateValue,
    EmptyLabel,
}
fn validate_entries(entries: &[MenuEntry]) -> Result<(), MenuEntriesError> {
    let mut values = BTreeSet::new();
    for entry in entries {
        if let Some(value) = entry.value() {
            if value.trim().is_empty() {
                return Err(MenuEntriesError::EmptyValue);
            }
            if !values.insert(value) {
                return Err(MenuEntriesError::DuplicateValue);
            }
            if entry.label().trim().is_empty() {
                return Err(MenuEntriesError::EmptyLabel);
            }
        }
        if let MenuEntry::Submenu { entries, .. } = entry {
            validate_entries(entries)?;
        }
    }
    Ok(())
}
fn part_identity() -> usize {
    // Vec-backed legacy item positions cannot occupy the high-bit namespace.
    // A delayed declared token must never alias a positional item after a
    // consumer switches back to the retained flat API. IDs remain opaque usize.
    usize::try_from(actions::next_mount())
        .ok()
        .and_then(|identity| identity.checked_add(1usize << (usize::BITS - 1)))
        .expect("menu semantic identity exhausted")
}
#[derive(Debug)]
struct MenuPanel {
    path: Vec<usize>,
    view: MenuView,
    layout: Option<crate::feedback_view::MenuLayout>,
    parts: Vec<usize>,
    group: usize,
    parent: usize,
}
/// One semantic menu owner with its existing MenuView item contracts and an
/// optional decorative trigger slot, sharing the original CompoundButton rules.
/// Its popup is painted/routed in the host overlay pass, above later siblings.
#[derive(Debug)]
pub struct MenuContent {
    pub(crate) trigger: Button,
    pub(crate) menu: MenuView,
    pub(crate) labels: Vec<String>,
    pub(crate) selected: Option<usize>,
    pub(crate) popup: Option<crate::feedback_view::MenuLayout>,
}
const SUBMENU_HOVER_DWELL: std::time::Duration = std::time::Duration::from_millis(150);

#[derive(Clone, Copy, Debug)]
struct PendingSubmenuHover {
    level: usize,
    point: Point,
    hovered: Option<usize>,
    deadline: std::time::Duration,
}

fn point_in_safe_triangle(point: Point, origin: Point, popup: Rect, parent_row: Rect) -> bool {
    if popup.is_empty() || parent_row.is_empty() {
        return false;
    }
    let edge_x = if popup.center().x >= parent_row.center().x {
        popup.min_x()
    } else {
        popup.max_x()
    };
    let a = origin;
    let b = Point::new(edge_x, popup.min_y());
    let c = Point::new(edge_x, popup.max_y());
    let cross = |p1: Point, p2: Point, p3: Point| -> f64 {
        (f64::from(p1.x) - f64::from(p3.x)) * (f64::from(p2.y) - f64::from(p3.y))
            - (f64::from(p2.x) - f64::from(p3.x)) * (f64::from(p1.y) - f64::from(p3.y))
    };
    let d1 = cross(point, a, b);
    let d2 = cross(point, b, c);
    let d3 = cross(point, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

#[derive(Debug)]
pub(crate) struct MenuContentState {
    model_labels: Vec<String>,
    model_revision: u64,
    values: Option<Vec<String>>,
    selection_event: Option<MenuSelection>,
    entries: Option<Vec<MenuEntry>>,
    shortcuts: std::collections::BTreeMap<Vec<String>, String>,
    icons: std::collections::BTreeMap<Vec<String>, String>,
    read_only_submenus: BTreeSet<Vec<String>>,
    panels: Vec<MenuPanel>,
    retiring: Vec<MenuPanel>,
    root_parts: Vec<usize>,
    root_group: Option<usize>,
    root_generation: u64,
    trigger_content: Vec<Content>,
    trigger_measured: Size,
    last_frame: Option<std::time::Duration>,
    corridor_origin: Option<Point>,
    pending_hover: Option<PendingSubmenuHover>,
    context: Option<ContextMenuState>,
    popup_viewport: Option<Rect>,
    compact: bool,
}
impl MenuContentState {
    fn new(labels: &[String]) -> Self {
        Self {
            model_labels: labels.to_vec(),
            model_revision: actions::next_mount(),
            values: None,
            selection_event: None,
            entries: None,
            shortcuts: std::collections::BTreeMap::new(),
            icons: std::collections::BTreeMap::new(),
            read_only_submenus: BTreeSet::new(),
            panels: Vec::new(),
            retiring: Vec::new(),
            root_parts: Vec::new(),
            root_group: None,
            root_generation: 0,
            trigger_content: Vec::new(),
            trigger_measured: Size::default(),
            last_frame: None,
            corridor_origin: None,
            pending_hover: None,
            context: None,
            popup_viewport: None,
            compact: false,
        }
    }
    fn reset(&mut self, labels: &[String]) {
        let mut context = self.context.take();
        if let Some(context) = &mut context {
            context.request = None;
        }
        let content = std::mem::take(&mut self.trigger_content);
        let shortcuts = std::mem::take(&mut self.shortcuts);
        let icons = std::mem::take(&mut self.icons);
        let read_only_submenus = std::mem::take(&mut self.read_only_submenus);
        let measured = self.trigger_measured;
        let popup_viewport = self.popup_viewport;
        let compact = self.compact;
        *self = Self::new(labels);
        self.popup_viewport = popup_viewport;
        self.compact = compact;
        self.shortcuts = shortcuts;
        self.icons = icons;
        self.read_only_submenus = read_only_submenus;
        self.context = context;
        self.trigger_content = content;
        self.trigger_measured = measured;
    }
    fn panel_metadata(
        &self,
        map: &std::collections::BTreeMap<Vec<String>, String>,
        path: &[usize],
        labels: &[String],
    ) -> Vec<Option<String>> {
        if map.is_empty() {
            return Vec::new();
        }
        if let Some(entries) = self.entries_at(path) {
            let mut prefix = Vec::with_capacity(path.len());
            let mut current = self.entries.as_deref().unwrap_or(&[]);
            for &index in path {
                if let Some(entry) = current.get(index)
                    && let Some(value) = entry.value()
                {
                    prefix.push(value.to_owned());
                }
                if let Some(MenuEntry::Submenu {
                    entries: children, ..
                }) = current.get(index)
                {
                    current = children;
                } else {
                    break;
                }
            }
            return entries
                .iter()
                .map(|entry| {
                    let value = entry.value()?;
                    let mut full = prefix.clone();
                    full.push(value.to_owned());
                    map.get(&full)
                        .or_else(|| map.get(&[value.to_owned()][..]))
                        .cloned()
                })
                .collect();
        }
        if !path.is_empty() {
            return Vec::new();
        }
        (0..labels.len())
            .map(|index| {
                self.values
                    .as_ref()
                    .and_then(|values| values.get(index))
                    .and_then(|value| map.get(&[value.clone()][..]))
                    .or_else(|| map.get(&[labels[index].clone()][..]))
                    .cloned()
            })
            .collect()
    }
    fn panel_shortcuts(&self, path: &[usize], labels: &[String]) -> Vec<Option<String>> {
        self.panel_metadata(&self.shortcuts, path, labels)
    }
    fn panel_icons(&self, path: &[usize], labels: &[String]) -> Vec<Option<String>> {
        self.panel_metadata(&self.icons, path, labels)
    }
    fn entries_at(&self, path: &[usize]) -> Option<&[MenuEntry]> {
        let mut entries = self.entries.as_deref()?;
        for &index in path {
            let MenuEntry::Submenu {
                entries: children, ..
            } = entries.get(index)?
            else {
                return None;
            };
            entries = children;
        }
        Some(entries)
    }
    fn value_path_for(&self, path: &[usize]) -> Option<Vec<String>> {
        let mut values = Vec::with_capacity(path.len());
        let mut current = self.entries.as_deref()?;
        for &index in path {
            let entry = current.get(index)?;
            values.push(entry.value()?.to_owned());
            if let MenuEntry::Submenu { entries, .. } = entry {
                current = entries;
            } else {
                break;
            }
        }
        (values.len() == path.len()).then_some(values)
    }
    fn submenu_is_read_only(&self, root_read_only: bool, path: &[usize]) -> bool {
        if root_read_only {
            return true;
        }
        if self.read_only_submenus.is_empty() || path.is_empty() {
            return false;
        }
        let Some(values) = self.value_path_for(path) else {
            return false;
        };
        (1..=values.len()).any(|len| self.read_only_submenus.contains(&values[..len]))
    }
    fn sync_panel_read_only(&mut self, root_read_only: bool) {
        let flags = self
            .panels
            .iter()
            .map(|panel| self.submenu_is_read_only(root_read_only, &panel.path))
            .collect::<Vec<_>>();
        for (panel, read_only) in self.panels.iter_mut().zip(flags) {
            panel.view.set_read_only(read_only);
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
struct PreparedMenuTriggerAction {
    point: Point,
    activate_on_press: bool,
    button: crate::widgets::ButtonActionDecision,
    activations: usize,
    menu_open: bool,
    response: ContentResponse,
    focus: PreparedActionFocus,
}
impl action_preparation::OriginalActionDecision for PreparedMenuTriggerAction {}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuValuesError {
    Count,
    Empty,
    Duplicate,
}
impl MenuContent {
    /// A menu in the original ContentHost overlay pass, with no trigger control,
    /// layout allocation or primary-selection action. Bind its original owner
    /// with ContentHost::bind_context_menu after mounting both Content nodes.
    pub fn context_menu(
        name: impl Into<String>,
        entries: Vec<MenuEntry>,
    ) -> Result<Self, MenuEntriesError> {
        let mut menu = Self::new(name, Vec::new());
        menu.set_entries(entries)?;
        menu.menu.content_state.as_mut().unwrap().context = Some(ContextMenuState::default());
        Ok(menu)
    }
    fn context(&self) -> Option<&ContextMenuState> {
        self.menu.content_state.as_ref()?.context.as_ref()
    }
    fn context_contains_popup(&self, point: Point) -> bool {
        self.popup
            .as_ref()
            .is_some_and(|layout| layout.popup.contains(point))
            || self.menu.content_state.as_ref().is_some_and(|state| {
                state.panels.iter().any(|panel| {
                    panel
                        .layout
                        .as_ref()
                        .is_some_and(|layout| layout.popup.contains(point))
                })
            })
    }
    fn context_mut(&mut self) -> Option<&mut ContextMenuState> {
        self.menu.content_state.as_mut()?.context.as_mut()
    }
    fn retire_context(&mut self) {
        self.menu.deactivate();
        self.menu.clear_presentation();
        self.close_panels();
        self.popup = None;
        if let Some(state) = &mut self.menu.content_state {
            state.selection_event = None;
            state.panels.clear();
            state.retiring.clear();
            state.corridor_origin = None;
            state.pending_hover = None;
            if let Some(context) = &mut state.context {
                context.request = None;
            }
        }
    }
    pub fn new(label: impl Into<String>, labels: Vec<String>) -> Self {
        let mut menu = MenuView::new(labels.len());
        menu.content_state = Some(MenuContentState::new(&labels));
        Self {
            trigger: Button::new(label.into()),
            menu,
            labels,
            selected: None,
            popup: None,
        }
    }
    pub fn trigger(&self) -> &Button {
        &self.trigger
    }
    pub(super) fn trigger_mut(&mut self) -> &mut Button {
        &mut self.trigger
    }
    pub fn with_trigger_tone(mut self, tone: crate::paint::ButtonTone) -> Self {
        self.set_trigger_tone(tone);
        self
    }
    pub fn set_trigger_tone(&mut self, tone: crate::paint::ButtonTone) {
        self.trigger.set_tone(tone);
    }
    pub fn trigger_tone(&self) -> crate::paint::ButtonTone {
        self.trigger.tone()
    }
    pub fn with_compact(mut self, compact: bool) -> Self {
        self.set_compact(compact);
        self
    }
    pub fn set_compact(&mut self, compact: bool) {
        self.trigger.set_compact(compact);
        if let Some(state) = &mut self.menu.content_state {
            state.compact = compact;
        }
    }
    pub fn compact(&self) -> bool {
        self.menu
            .content_state
            .as_ref()
            .is_some_and(|state| state.compact)
    }
    /// Attach a right-aligned shortcut hint (e.g. `"⌘K"`) to the menu item
    /// identified by `value` (or by label for legacy flat menus).
    pub fn with_shortcut(mut self, value: impl Into<String>, shortcut: impl Into<String>) -> Self {
        self.set_shortcut(value, Some(shortcut.into()));
        self
    }
    pub fn set_shortcut(&mut self, value: impl Into<String>, shortcut: Option<String>) {
        self.set_shortcut_path([value.into()], shortcut);
    }
    pub fn with_shortcuts<I, K, V>(mut self, shortcuts: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        for (value, shortcut) in shortcuts {
            self.set_shortcut(value, Some(shortcut.into()));
        }
        self
    }
    pub fn with_shortcut_path<I, S>(mut self, path: I, shortcut: impl Into<String>) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.set_shortcut_path(path, Some(shortcut.into()));
        self
    }
    pub fn set_shortcut_path<I, S>(&mut self, path: I, shortcut: Option<String>)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.reconcile_model();
        let path = path.into_iter().map(Into::into).collect::<Vec<_>>();
        let state = self
            .menu
            .content_state
            .as_mut()
            .expect("reconciled declaration");
        match shortcut.filter(|s| !s.trim().is_empty()) {
            Some(s) => {
                state.shortcuts.insert(path, s);
            }
            None => {
                state.shortcuts.remove(&path);
            }
        }
    }
    /// Attach a leading SVG icon glyph name (e.g. `"tekes-pin"`) to the menu item
    /// identified by `value` (or by label for legacy flat menus).
    /// Checked items (`checked == Some(true)`) continue to render their checkmark.
    pub fn with_icon(mut self, value: impl Into<String>, icon: impl Into<String>) -> Self {
        self.set_icon(value, Some(icon.into()));
        self
    }
    pub fn set_icon(&mut self, value: impl Into<String>, icon: Option<String>) {
        self.set_icon_path([value.into()], icon);
    }
    pub fn with_icons<I, K, V>(mut self, icons: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        for (value, icon) in icons {
            self.set_icon(value, Some(icon.into()));
        }
        self
    }
    pub fn clear_icons(&mut self) {
        self.reconcile_model();
        if let Some(state) = &mut self.menu.content_state {
            state.icons.clear();
        }
    }
    pub fn with_icon_path<I, S>(mut self, path: I, icon: impl Into<String>) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.set_icon_path(path, Some(icon.into()));
        self
    }
    pub fn set_icon_path<I, S>(&mut self, path: I, icon: Option<String>)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.reconcile_model();
        let path = path.into_iter().map(Into::into).collect::<Vec<_>>();
        let state = self
            .menu
            .content_state
            .as_mut()
            .expect("reconciled declaration");
        match icon.filter(|s| !s.trim().is_empty()) {
            Some(s) => {
                state.icons.insert(path, s);
            }
            None => {
                state.icons.remove(&path);
            }
        }
    }
    pub fn set_trigger_label(&mut self, label: impl Into<String>) {
        self.trigger.set_label(label);
    }
    pub fn with_trigger_variant(mut self, variant: ButtonVariant) -> Self {
        self.trigger.set_variant(variant);
        self
    }
    pub fn set_trigger_variant(&mut self, variant: ButtonVariant) {
        self.trigger.set_variant(variant);
    }
    pub fn set_trigger_selection_fill_only(&mut self, fill_only: bool) {
        self.trigger.set_selection_fill_only(fill_only);
    }
    pub fn set_trigger_toolbar_icon_slot(&mut self, icon_slot: bool) {
        self.trigger.set_toolbar_icon_slot(icon_slot);
    }
    pub fn set_trigger_navigation_trailing_slot(&mut self, height: Option<f32>) {
        self.trigger.set_navigation_trailing_slot(height);
    }
    pub fn set_trigger_accessible_name(&mut self, name: Option<String>) {
        self.trigger.set_accessible_name(name);
    }
    pub fn set_trigger_help(&mut self, help: Option<String>) {
        self.trigger.set_help(help);
    }
    pub fn set_trigger_selected(&mut self, selected: bool) {
        self.trigger.set_selected(selected);
    }
    /// Reserve a trailing disclosure glyph independently of the trigger's leading icon.
    pub fn set_trigger_dropdown_indicator(&mut self, show: bool) {
        self.trigger.set_disclosure(show);
    }
    pub fn set_trigger_image_position(&mut self, position: ButtonImagePosition) {
        self.trigger.set_image_position(position);
    }
    pub fn set_trigger_icon_label(
        &mut self,
        icon: &str,
        label: impl Into<String>,
    ) -> Result<(), IconRenderError> {
        self.set_trigger_icon_label_with_extensions(icon, label, &[])
    }
    /// Configure the menu trigger using a core icon or caller-supplied extension glyph.
    pub fn set_trigger_icon_label_with_extensions(
        &mut self,
        icon: &str,
        label: impl Into<String>,
        extensions: &[tekes_ui_icons::Glyph],
    ) -> Result<(), IconRenderError> {
        self.trigger
            .set_icon_label_with_extensions(icon, label, extensions)
    }
    pub fn set_trigger_contents(&mut self, contents: impl Into<ButtonContents>) {
        self.trigger.set_contents(contents);
    }
    pub fn set_trigger_pointer_activation_phase(&mut self, phase: ButtonActivationPhase) {
        self.trigger.set_pointer_activation_phase(phase);
    }
    pub fn set_trigger_transparent_chrome(&mut self, transparent: bool) {
        self.trigger.set_transparent_chrome(transparent);
    }
    pub fn set_trigger_content_alignment(
        &mut self,
        alignment: proposal::layout::MainAxisDistribution,
    ) {
        self.trigger.set_content_alignment(alignment);
    }
    pub fn set_trigger_leading_content_inset(&mut self, inset: Option<f32>) {
        self.trigger.set_leading_content_inset(inset);
    }
    pub fn with_trigger_frame_policy(mut self, policy: crate::ButtonFramePolicy) -> Self {
        self.trigger.set_frame_policy(policy);
        self
    }
    pub fn set_trigger_frame_policy(&mut self, policy: crate::ButtonFramePolicy) {
        self.trigger.set_frame_policy(policy);
    }
    pub fn set_disabled(&mut self, disabled: bool) {
        self.trigger.set_disabled(disabled);
        self.menu.set_disabled(disabled);
        if disabled {
            self.reconcile_trigger();
        }
    }
    pub fn is_disabled(&self) -> bool {
        self.trigger.is_disabled()
    }
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.set_read_only(read_only);
        self
    }
    /// Builder alias for [`Self::with_read_only`], matching `LocalToolbarMenu::read_only`.
    pub fn read_only(self, read_only: bool) -> Self {
        self.with_read_only(read_only)
    }
    /// Toggle read-only inspection for popup entries while keeping the trigger expandable.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.reconcile_model();
        self.menu.set_read_only(read_only);
        if let Some(state) = &mut self.menu.content_state {
            state.sync_panel_read_only(read_only);
        }
    }
    pub fn is_read_only(&self) -> bool {
        self.menu.is_read_only()
    }
    /// Mark a declared submenu (by `MenuEntry` value path) as read-only while keeping
    /// the parent menu and submenu trigger expandable.
    pub fn set_submenu_read_only<I, S>(&mut self, path: I, read_only: bool)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.reconcile_model();
        let path = path.into_iter().map(Into::into).collect::<Vec<_>>();
        if path.is_empty() {
            self.set_read_only(read_only);
            return;
        }
        let root_read_only = self.menu.is_read_only();
        if let Some(state) = &mut self.menu.content_state {
            if read_only {
                state.read_only_submenus.insert(path);
            } else {
                state.read_only_submenus.remove(&path);
            }
            state.sync_panel_read_only(root_read_only);
        }
    }
    pub fn clear_read_only_submenus(&mut self) {
        self.reconcile_model();
        let root_read_only = self.menu.is_read_only();
        if let Some(state) = &mut self.menu.content_state {
            state.read_only_submenus.clear();
            state.sync_panel_read_only(root_read_only);
        }
    }
    pub fn set_loading(&mut self, loading: bool) {
        self.trigger.set_loading(loading);
        if loading {
            self.reconcile_trigger();
        }
    }
    pub fn is_loading(&self) -> bool {
        self.trigger.is_loading()
    }
    pub fn is_open(&self) -> bool {
        self.menu.is_open()
    }
    pub fn open(&mut self) {
        if self.reconcile_trigger() {
            self.show_menu();
        }
    }
    pub fn close(&mut self) {
        self.menu.deactivate();
        self.close_panels();
        self.popup = None;
    }
    pub fn active_item_index(&self) -> usize {
        self.menu.menu().items.selected
    }
    pub fn labels(&self) -> &[String] {
        &self.labels
    }
    pub fn set_labels(&mut self, labels: Vec<String>) {
        if self.labels == labels {
            return;
        }
        self.labels = labels;
        self.reconcile_model();
        if let Some(selected) = self.selected
            && selected >= self.labels.len()
        {
            self.selected = None;
        }
    }
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    pub fn set_selected(&mut self, selected: Option<usize>) {
        self.selected = selected.filter(|i| *i < self.labels.len());
    }
    pub fn popup_layout(&self) -> Option<&crate::feedback_view::MenuLayout> {
        self.popup.as_ref()
    }
    pub fn menu_view(&self) -> &MenuView {
        &self.menu
    }
    /// Override only the popup allocation in this host's overlay pass.
    /// The trigger retains its original ancestor clip and hit geometry.
    pub fn set_popup_viewport(&mut self, viewport: Option<Rect>) {
        self.reconcile_trigger();
        self.menu.content_state.as_mut().unwrap().popup_viewport = viewport;
    }
    /// One original trigger action with arbitrary decorative Content, using
    /// CompoundButton's same slot geometry/chrome. Call before mounting; host
    /// validation rejects interactive descendants and duplicate identities.
    pub fn with_trigger_content(
        mut self,
        accessible_name: impl Into<String>,
        content: Content,
    ) -> Result<Self, CompositionError> {
        let name = accessible_name.into();
        if name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        self.reconcile_model();
        self.trigger.label = name;
        self.menu.content_state.as_mut().unwrap().trigger_content = vec![content];
        Ok(self)
    }
    /// Atomically replace a controlled tree. Equal declarations are a no-op;
    /// changed declarations revoke old popup generations and held input.
    pub fn set_entries(&mut self, entries: Vec<MenuEntry>) -> Result<(), MenuEntriesError> {
        validate_entries(&entries)?;
        self.reconcile_model();
        if self
            .menu
            .content_state
            .as_ref()
            .and_then(|state| state.entries.as_ref())
            == Some(&entries)
        {
            return Ok(());
        }
        let labels = entries
            .iter()
            .map(|entry| entry.label().to_owned())
            .collect::<Vec<_>>();
        self.menu.replace_items(labels.len());
        self.menu
            .set_row_styles(entries.iter().map(MenuEntry::style).collect());
        self.labels = labels;
        let state = self
            .menu
            .content_state
            .as_mut()
            .expect("reconciled declaration");
        state.reset(&self.labels);
        state.entries = Some(entries);
        self.selected = None;
        self.popup = None;
        Ok(())
    }
    fn declared(&self) -> bool {
        self.menu
            .content_state
            .as_ref()
            .is_some_and(|state| state.entries.is_some())
    }
    fn retire_after(&mut self, level: usize) {
        let state = self.menu.content_state.as_mut().expect("declaration");
        state.pending_hover = None;
        state.corridor_origin = None;
        for mut panel in state.panels.split_off(level.min(state.panels.len())) {
            panel.view.deactivate();
            state.retiring.push(panel);
        }
    }
    fn close_panels(&mut self) {
        if let Some(state) = &mut self.menu.content_state {
            state.pending_hover = None;
            state.corridor_origin = None;
            for panel in &mut state.panels {
                panel.view.deactivate();
            }
        }
    }
    fn reconcile_popup_generation(&mut self) {
        if !self.declared() {
            return;
        }
        let generation = self.menu.open_generation();
        if self.menu.content_state.as_ref().unwrap().root_generation != generation {
            self.retire_after(0);
            let state = self.menu.content_state.as_mut().unwrap();
            state.root_generation = generation;
            state.root_parts = (0..self.labels.len()).map(|_| part_identity()).collect();
            state.root_group = Some(part_identity());
            self.popup = None;
        }
    }
    fn close_menu(&mut self) -> bool {
        if !self.menu.is_open() {
            return false;
        }
        self.menu.deactivate();
        self.close_panels();
        true
    }
    fn trigger_accessibility_action(&mut self, action: &AccessibilityAction) -> ContentResponse {
        match action {
            AccessibilityAction::Press => {
                if self.close_menu() {
                    return ContentResponse::consumed(true);
                }
                self.show_menu();
                if self.menu.is_open() {
                    ContentResponse::consumed(true)
                } else {
                    ContentResponse::default()
                }
            }
            AccessibilityAction::SetExpanded(true) => {
                if self.menu.is_open() {
                    return ContentResponse::consumed(false);
                }
                self.show_menu();
                if self.menu.is_open() {
                    ContentResponse::consumed(true)
                } else {
                    ContentResponse::default()
                }
            }
            AccessibilityAction::SetExpanded(false) => ContentResponse::consumed(self.close_menu()),
            _ => ContentResponse::default(),
        }
    }
    fn show_menu(&mut self) {
        if self.declared() && self.labels.is_empty() {
            return;
        }
        self.menu.show(0);
        self.reconcile_popup_generation();
    }
    /// Bind stable flat values to current labels. Validation is atomic. Model
    /// changes cancel the old popup; unchanged bindings are an idempotent no-op.
    pub fn set_values(&mut self, values: Vec<String>) -> Result<(), MenuValuesError> {
        if values.len() != self.labels.len() {
            return Err(MenuValuesError::Count);
        }
        if values.iter().any(|v| v.trim().is_empty()) {
            return Err(MenuValuesError::Empty);
        }
        if values.iter().collect::<BTreeSet<_>>().len() != values.len() {
            return Err(MenuValuesError::Duplicate);
        }
        self.reconcile_model();
        if self
            .menu
            .content_state
            .as_ref()
            .and_then(|state| state.values.as_ref())
            != Some(&values)
        {
            self.menu.replace_items(self.labels.len());
            self.popup = None;
            let state = self
                .menu
                .content_state
                .as_mut()
                .expect("reconciled declaration");
            state.model_revision = actions::next_mount();
            state.values = Some(values);
            state.selection_event = None;
            state.entries = None;
            state.panels.clear();
            state.retiring.clear();
            state.root_parts.clear();
            state.root_group = None;
        }
        Ok(())
    }
    /// Controlled check state is independent of the active keyboard item.
    /// A changed declaration revokes old popup/held input; equal is a no-op.
    pub fn set_item_checked(&mut self, index: usize, checked: bool) -> bool {
        self.update_item_style(index, |style| style.checked = Some(checked))
    }
    /// Disabled items remain readable but cannot receive item focus or activate.
    pub fn set_item_disabled(&mut self, index: usize, disabled: bool) -> bool {
        self.update_item_style(index, |style| style.disabled = disabled)
    }
    /// Reuse the existing decorative separator painter; the model index stays
    /// stable, but this row is omitted from actionable semantic descendants.
    pub fn set_item_separator(&mut self, index: usize, separator: bool) -> bool {
        self.update_item_style(index, |style| style.separator = separator)
    }
    fn update_item_style(
        &mut self,
        index: usize,
        update: impl FnOnce(&mut crate::composite::MenuRowStyle),
    ) -> bool {
        self.reconcile_model();
        // Legacy flat setters do not create a second source for a controlled
        // tree. Its owner updates the original declaration with set_entries.
        if self.declared() {
            return false;
        }
        if index >= self.labels.len() {
            return false;
        }
        let mut styles = (0..self.labels.len())
            .map(|n| self.menu.item_style(n).unwrap_or_default())
            .collect::<Vec<_>>();
        let before = styles[index];
        update(&mut styles[index]);
        if before == styles[index] {
            return false;
        }
        self.menu.deactivate();
        self.menu.clear_presentation();
        self.menu.set_row_styles(styles);
        self.popup = None;
        let state = self
            .menu
            .content_state
            .as_mut()
            .expect("reconciled declaration");
        state.model_revision = actions::next_mount();
        state.selection_event = None;
        true
    }
    /// None until direct legacy label mutation is reconciled. A positional caller
    /// captures this revision with its value map, or explicitly binds values.
    pub fn model_revision(&self) -> Option<u64> {
        let state = self.menu.content_state.as_ref()?;
        (self.labels == state.model_labels && self.menu.menu().items.count == self.labels.len())
            .then_some(state.model_revision)
    }
    fn reconcile_model(&mut self) {
        if self.menu.content_state.is_none() {
            self.menu.content_state = Some(MenuContentState::new(&self.labels));
        }
        if self.model_revision().is_none() {
            self.menu.replace_items(self.labels.len());
            self.menu
                .content_state
                .as_mut()
                .expect("declaration")
                .reset(&self.labels);
            self.selected = None;
            self.popup = None;
        }
    }
    fn select(&mut self, index: usize) {
        if self.menu.is_read_only() {
            return;
        }
        self.selected = Some(index);
        let state = self
            .menu
            .content_state
            .as_mut()
            .expect("reconciled declaration");
        state.selection_event = self.labels.get(index).map(|label| MenuSelection {
            index,
            context_request: state.context.as_ref().and_then(|context| context.request),
            label: label.clone(),
            model_revision: state.model_revision,
            value_path: state
                .values
                .as_ref()
                .and_then(|values| values.get(index))
                .map(|value| vec![value.clone()]),
        });
    }
    // The public trigger model remains authoritative between paints. Closing
    // through MenuView also cancels held rows and keeps ordinary exit paint.
    fn reconcile_trigger(&mut self) -> bool {
        self.reconcile_model();
        self.reconcile_popup_generation();
        let available = self.trigger.focusable();
        if !available {
            self.menu.deactivate();
            self.close_panels();
            self.trigger.button.cancel();
        }
        available
    }
    fn handle_menu(&mut self, e: &ContentEvent) -> ContentResponse {
        let was_open = self.menu.is_open();
        if !self.reconcile_trigger() {
            return ContentResponse {
                changed: was_open,
                ..Default::default()
            };
        }
        if self.declared() {
            return self.handle_declared(e);
        }
        let (result, wheel) = deliver_menu_input(&mut self.menu, e);
        if let MenuEvent::Activated { index, .. } = result {
            self.select(index);
        }
        ContentResponse {
            text_key: None,
            consumed: if matches!(e, ContentEvent::Scroll { .. }) {
                was_open || wheel
            } else {
                !matches!(
                    e,
                    ContentEvent::Key {
                        key: ControlKey::Tab { .. },
                        ..
                    }
                )
            },
            changed: if matches!(e, ContentEvent::Scroll { .. }) {
                wheel
            } else {
                true
            },
            activated: matches!(result, MenuEvent::Activated { .. }),
            capture_pointer: false,
        }
    }
    fn decide_trigger_pointer(
        &self,
        request: &action_preparation::OwnedActionRequest,
    ) -> Option<PreparedMenuTriggerAction> {
        let action_preparation::OwnedActionRequest::Pointer(event) = request else {
            return None;
        };
        if matches!(event, ContentEvent::Pointer(pointer) if !pointer.is_primary()) {
            return None;
        }
        let routed = event.routing_event();
        let ContentEvent::PointerDown(point) = routed.as_ref() else {
            return None;
        };
        if self.context().is_some() || !self.trigger.focusable() {
            return None;
        }
        let activate_on_press =
            self.trigger.pointer_activation_phase == crate::ButtonActivationPhase::Press;
        let button = self
            .trigger
            .button
            .prepare_content_down(*point, activate_on_press);
        if button.activated && self.trigger.activations == usize::MAX {
            return None;
        }
        let response = ContentResponse {
            consumed: button.consumed,
            changed: button.consumed,
            capture_pointer: button.consumed,
            // Opening the menu consumes Button activation; it is not a menu action.
            activated: false,
            text_key: None,
        };
        Some(PreparedMenuTriggerAction {
            point: *point,
            activate_on_press,
            button,
            activations: self.trigger.activations,
            menu_open: self.menu.is_open(),
            response,
            focus: if response.consumed {
                PreparedActionFocus::Owner
            } else {
                PreparedActionFocus::None
            },
        })
    }
    pub(super) fn prepare_trigger_pointer(
        &self,
        request: ComponentActionRequest<'_>,
    ) -> ActionPreparation {
        let owned = action_preparation::OwnedActionRequest::read(request);
        let known_pointer_down = matches!(
            &owned,
            action_preparation::OwnedActionRequest::Pointer(event)
                if event.is_primary_pointer()
                    && matches!(event.routing_event().as_ref(), ContentEvent::PointerDown(_))
        );
        if !known_pointer_down {
            return ActionPreparation::Unsupported;
        }
        if self.decide_trigger_pointer(&owned).is_none() {
            return action_preparation::rejected();
        }
        action_preparation::prepare_original(
            self,
            request,
            Self::decide_trigger_pointer,
            Self::apply_trigger_pointer,
            |decision| (decision.response, decision.focus),
        )
    }
    fn apply_trigger_pointer(&mut self, decision: PreparedMenuTriggerAction) {
        let activated = decision.button.activated;
        self.trigger.button.apply_content_action(decision.button);
        if activated {
            self.trigger.activations = self
                .trigger
                .activations
                .checked_add(1)
                .expect("prepared Menu activation counter");
            self.show_menu();
        }
    }
}
impl MenuContent {
    fn panel_mut(&mut self, level: usize) -> Option<&mut MenuView> {
        if level == 0 {
            Some(&mut self.menu)
        } else {
            self.menu
                .content_state
                .as_mut()?
                .panels
                .get_mut(level - 1)
                .map(|panel| &mut panel.view)
        }
    }
    fn panel_path(&self, level: usize) -> Vec<usize> {
        if level == 0 {
            Vec::new()
        } else {
            self.menu.content_state.as_ref().unwrap().panels[level - 1]
                .path
                .clone()
        }
    }
    fn active_level(&self) -> usize {
        self.menu
            .content_state
            .as_ref()
            .unwrap()
            .panels
            .iter()
            .take_while(|panel| panel.view.is_open())
            .count()
    }
    fn open_submenu(&mut self, level: usize, index: usize, keyboard: bool) -> bool {
        let mut path = self.panel_path(level);
        path.push(index);
        let state = self.menu.content_state.as_ref().unwrap();
        let parent_read_only = if level == 0 {
            self.menu.is_read_only()
        } else {
            state.panels[level - 1].view.is_read_only()
        };
        if parent_read_only {
            return false;
        }
        if state
            .panels
            .get(level)
            .is_some_and(|panel| panel.path == path && panel.view.is_open())
        {
            return false;
        }
        let Some(MenuEntry::Submenu {
            entries,
            disabled: false,
            ..
        }) = state
            .entries_at(&path[..path.len() - 1])
            .and_then(|entries| entries.get(index))
        else {
            return false;
        };
        let styles = entries.iter().map(MenuEntry::style).collect::<Vec<_>>();
        let count = entries.len();
        let child_read_only = state.submenu_is_read_only(self.menu.is_read_only(), &path);
        let parent = if level == 0 {
            state.root_parts[index]
        } else {
            state.panels[level - 1].parts[index]
        };
        self.retire_after(level);
        let mut view = MenuView::new(count);
        view.set_read_only(child_read_only);
        view.set_row_styles(styles);
        view.set_submenu_placement();
        view.show(0);
        view.set_keyboard_focus(keyboard && !child_read_only);
        self.menu
            .content_state
            .as_mut()
            .unwrap()
            .panels
            .push(MenuPanel {
                path,
                view,
                layout: None,
                parts: (0..count).map(|_| part_identity()).collect(),
                group: part_identity(),
                parent,
            });
        true
    }
    fn select_declared(&mut self, level: usize, index: usize) {
        let panel_path = self.panel_path(level);
        if self
            .menu
            .content_state
            .as_ref()
            .is_some_and(|state| state.submenu_is_read_only(self.menu.is_read_only(), &panel_path))
        {
            return;
        }
        let mut indices = panel_path;
        indices.push(index);
        let state = self.menu.content_state.as_ref().unwrap();
        let mut values = Vec::new();
        let mut entries = state.entries.as_deref().unwrap();
        let mut label = String::new();
        for (depth, &i) in indices.iter().enumerate() {
            let entry = &entries[i];
            values.push(entry.value().expect("actionable entry").to_owned());
            match entry {
                MenuEntry::Submenu {
                    entries: children, ..
                } => entries = children,
                MenuEntry::Item { label: name, .. } if depth == indices.len() - 1 => {
                    label = name.clone()
                }
                _ => return,
            }
        }
        let revision = state.model_revision;
        let context_request = state.context.as_ref().and_then(|context| context.request);
        self.selected = indices.first().copied();
        self.menu.content_state.as_mut().unwrap().selection_event = Some(MenuSelection {
            index,
            label,
            model_revision: revision,
            context_request,
            value_path: Some(values),
        });
        self.menu.deactivate();
        self.close_panels();
    }
    fn declared_location(&self, part: usize) -> Option<(usize, usize)> {
        if !self.menu.is_open() || self.model_revision().is_none() {
            return None;
        }
        let state = self.menu.content_state.as_ref()?;
        if state.root_generation != self.menu.open_generation() {
            return None;
        }
        if self.popup.is_some()
            && let Some(index) = state.root_parts.iter().position(|&id| id == part)
        {
            return Some((0, index));
        }
        state.panels.iter().enumerate().find_map(|(n, panel)| {
            (panel.view.is_open() && panel.layout.is_some())
                .then(|| {
                    panel
                        .parts
                        .iter()
                        .position(|&id| id == part)
                        .map(|index| (n + 1, index))
                })
                .flatten()
        })
    }
    fn finish_declared_event(
        &mut self,
        level: usize,
        result: MenuEvent,
        keyboard: bool,
    ) -> ContentResponse {
        let request = self
            .panel_mut(level)
            .and_then(MenuView::take_submenu_request);
        if let Some(index) = request {
            self.open_submenu(level, index, keyboard);
            return ContentResponse::consumed(true);
        }
        match result {
            MenuEvent::Activated { index, .. } => {
                self.select_declared(level, index);
                ContentResponse {
                    consumed: true,
                    changed: true,
                    activated: true,
                    ..Default::default()
                }
            }
            MenuEvent::Dismissed { .. } => {
                self.menu.deactivate();
                self.close_panels();
                ContentResponse::consumed(true)
            }
            MenuEvent::None => ContentResponse::consumed(true),
        }
    }
    fn declared_ax(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        let Some(part) = part else {
            return self.trigger_accessibility_action(action);
        };
        let Some((level, index)) = self.declared_location(part) else {
            return ContentResponse::default();
        };
        if matches!(action, AccessibilityAction::Focus) {
            let changed = self.panel_mut(level).unwrap().focus_item(index);
            if changed {
                self.retire_after(level);
            }
            return if changed {
                ContentResponse::consumed(true)
            } else {
                ContentResponse::default()
            };
        }
        if !matches!(action, AccessibilityAction::Press) {
            return ContentResponse::default();
        }
        let view = self.panel_mut(level).unwrap();
        let result = view.activate_item(index);
        if result == MenuEvent::None && view.take_submenu_request().is_none() {
            return ContentResponse::default();
        }
        // Activation was already guarded by the original runtime. A submenu
        // request is navigation only, never a selected business command.
        if matches!(result, MenuEvent::None) {
            self.open_submenu(level, index, true);
            ContentResponse::consumed(true)
        } else {
            self.finish_declared_event(level, result, true)
        }
    }
    fn level_at(&self, point: Point) -> Option<usize> {
        let state = self.menu.content_state.as_ref().unwrap();
        state
            .panels
            .iter()
            .enumerate()
            .rev()
            .find_map(|(n, p)| {
                p.layout
                    .as_ref()
                    .filter(|layout| {
                        p.view.is_open()
                            && layout.visible.is_some_and(|clip| clip.contains(point))
                            && layout.popup.contains(point)
                    })
                    .map(|_| n + 1)
            })
            .or_else(|| {
                self.popup
                    .as_ref()
                    .filter(|layout| {
                        layout.visible.is_some_and(|clip| clip.contains(point))
                            && layout.popup.contains(point)
                    })
                    .map(|_| 0)
            })
    }
    fn apply_declared_pointer_move(&mut self, level: usize, point: Point) -> ContentResponse {
        let move_event = ContentEvent::PointerMove(point);
        let (result, _) = deliver_menu_input(self.panel_mut(level).unwrap(), &move_event);
        let response = self.finish_declared_event(level, result, false);
        let index = self.panel_mut(level).unwrap().menu().items.selected;
        let path = self.panel_path(level);
        let submenu = self
            .menu
            .content_state
            .as_ref()
            .unwrap()
            .entries_at(&path)
            .and_then(|entries| entries.get(index))
            .is_some_and(|entry| {
                matches!(
                    entry,
                    MenuEntry::Submenu {
                        disabled: false,
                        ..
                    }
                )
            });
        if !submenu {
            self.retire_after(level);
        }
        response
    }
    fn handle_declared(&mut self, event: &ContentEvent) -> ContentResponse {
        if matches!(event, ContentEvent::Cancel) {
            self.menu.deactivate();
            self.close_panels();
            return ContentResponse::consumed(true);
        }
        if !self.menu.is_open() {
            return ContentResponse::default();
        }
        let point = match event {
            ContentEvent::PointerDown(p)
            | ContentEvent::PointerUp(p)
            | ContentEvent::PointerMove(p) => Some(*p),
            ContentEvent::Scroll { position, .. } => Some(*position),
            _ => None,
        };
        let hit = point.and_then(|p| self.level_at(p));
        let captured = if matches!(event, ContentEvent::Scroll { begin: false, .. }) {
            let state = self.menu.content_state.as_ref().unwrap();
            state
                .panels
                .iter()
                .enumerate()
                .rev()
                .find_map(|(n, panel)| panel.view.scroll_gesture_captured().then_some(n + 1))
                .or_else(|| self.menu.scroll_gesture_captured().then_some(0))
        } else {
            None
        };
        let level = captured.unwrap_or_else(|| {
            if point.is_some() {
                hit.unwrap_or(0)
            } else {
                self.active_level()
            }
        });
        if matches!(event, ContentEvent::Scroll { begin: true, .. }) {
            // A new gesture transfers ownership through the original runtimes;
            // continuation packets stay with the runtime which captured them.
            if level != 0 {
                self.menu.cancel_scroll_gesture();
            }
            for (n, panel) in self
                .menu
                .content_state
                .as_mut()
                .unwrap()
                .panels
                .iter_mut()
                .enumerate()
            {
                if n + 1 != level {
                    panel.view.cancel_scroll_gesture();
                }
            }
        }
        if let ContentEvent::PointerMove(p) = event {
            if let Some(hit_level) = hit {
                let open_child = self
                    .menu
                    .content_state
                    .as_ref()
                    .and_then(|state| state.panels.get(hit_level))
                    .filter(|panel| panel.view.is_open())
                    .and_then(|panel| {
                        Some((
                            *panel.path.last()?,
                            panel.layout.as_ref().map(|layout| layout.popup),
                        ))
                    });
                if let Some((open_parent_idx, child_popup)) = open_child {
                    let hovered = self
                        .panel_mut(hit_level)
                        .and_then(|view| view.hovered_enabled_row(*p));
                    if hovered == Some(open_parent_idx) {
                        let state = self.menu.content_state.as_mut().unwrap();
                        state.corridor_origin = Some(*p);
                        state.pending_hover = None;
                        return self.apply_declared_pointer_move(hit_level, *p);
                    }
                    let state = self.menu.content_state.as_ref().unwrap();
                    if let Some(now) = state.last_frame {
                        let parent_row = if hit_level == 0 {
                            self.popup
                                .as_ref()
                                .and_then(|layout| layout.items.get(open_parent_idx))
                                .map(|row| row.frame)
                        } else {
                            state.panels[hit_level - 1]
                                .layout
                                .as_ref()
                                .and_then(|layout| layout.items.get(open_parent_idx))
                                .map(|row| row.frame)
                        };
                        let in_triangle =
                            parent_row.zip(child_popup).is_some_and(|(row, popup)| {
                                let origin = state.corridor_origin.unwrap_or_else(|| row.center());
                                point_in_safe_triangle(*p, origin, popup, row)
                            });
                        let pending = state.pending_hover;
                        let same_target = pending.is_some_and(|pending| {
                            pending.level == hit_level && pending.hovered == hovered
                        });
                        if !in_triangle
                            && same_target
                            && pending.is_some_and(|pending| now >= pending.deadline)
                        {
                            let state = self.menu.content_state.as_mut().unwrap();
                            state.pending_hover = None;
                            state.corridor_origin = None;
                            return self.apply_declared_pointer_move(hit_level, *p);
                        }
                        let deadline = if in_triangle {
                            now + SUBMENU_HOVER_DWELL
                        } else if same_target {
                            pending.unwrap().deadline
                        } else {
                            now + SUBMENU_HOVER_DWELL
                        };
                        self.menu.content_state.as_mut().unwrap().pending_hover =
                            Some(PendingSubmenuHover {
                                level: hit_level,
                                point: *p,
                                hovered,
                                deadline,
                            });
                        return ContentResponse::consumed(true);
                    }
                } else if let Some(state) = self.menu.content_state.as_mut() {
                    state.pending_hover = None;
                    state.corridor_origin = None;
                }
                let response = self.apply_declared_pointer_move(hit_level, *p);
                let state = self.menu.content_state.as_mut().unwrap();
                if state
                    .panels
                    .get(hit_level)
                    .is_some_and(|panel| panel.view.is_open())
                {
                    state.corridor_origin = Some(*p);
                }
                return response;
            } else if let Some(state) = self.menu.content_state.as_mut() {
                state.pending_hover = None;
            }
        }
        if matches!(
            event,
            ContentEvent::PointerDown(_) | ContentEvent::Key { .. } | ContentEvent::Scroll { .. }
        ) && let Some(state) = self.menu.content_state.as_mut()
        {
            state.pending_hover = None;
        }
        if matches!(
            event,
            ContentEvent::Key {
                key: ControlKey::Left,
                down: true
            }
        ) && level > 0
        {
            self.retire_after(level - 1);
            self.panel_mut(level - 1).unwrap().set_keyboard_focus(true);
            return ContentResponse::consumed(true);
        }
        let (result, wheel) = deliver_menu_input(self.panel_mut(level).unwrap(), event);
        let keyboard = matches!(event, ContentEvent::Key { .. });
        let mut response = self.finish_declared_event(level, result, keyboard);
        if matches!(event, ContentEvent::Scroll { .. }) {
            if wheel {
                self.retire_after(level);
            }
            response.consumed = true;
            response.changed = wheel;
        }
        if hit.is_some()
            && matches!(
                event,
                ContentEvent::PointerMove(_) | ContentEvent::PointerDown(_)
            )
        {
            let index = self.panel_mut(level).unwrap().menu().items.selected;
            let path = self.panel_path(level);
            let submenu = self
                .menu
                .content_state
                .as_ref()
                .unwrap()
                .entries_at(&path)
                .and_then(|entries| entries.get(index))
                .is_some_and(|entry| {
                    matches!(
                        entry,
                        MenuEntry::Submenu {
                            disabled: false,
                            ..
                        }
                    )
                });
            if !submenu {
                self.retire_after(level);
            }
        }
        if matches!(
            event,
            ContentEvent::Key {
                key: ControlKey::Tab { .. },
                ..
            }
        ) {
            response.consumed = false;
        }
        response
    }
    fn paint_declared_panels(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        clip: Rect,
        theme: ContentTheme,
    ) {
        let root_open = self.menu.is_open();
        let state = self.menu.content_state.as_mut().unwrap();
        let compact = state.compact;
        for index in 0..state.retiring.len() {
            let panel = &state.retiring[index];
            let labels = state
                .entries_at(&panel.path)
                .unwrap_or_default()
                .iter()
                .map(|entry| entry.label().to_owned())
                .collect::<Vec<_>>();
            let shortcuts = state.panel_shortcuts(&panel.path, &labels);
            let icons = state.panel_icons(&panel.path, &labels);
            let anchor = panel
                .layout
                .as_ref()
                .map(|layout| layout.anchor)
                .unwrap_or_default();
            render_menu_panel(
                &mut state.retiring[index],
                &labels,
                &shortcuts,
                &icons,
                anchor,
                scene,
                text,
                clip,
                theme,
                compact,
            );
        }
        for level in 0..state.panels.len() {
            let parent_layout = if level == 0 {
                self.popup.clone()
            } else {
                state.panels[level - 1].layout.clone()
            };
            let parent_open = if level == 0 {
                root_open
            } else {
                state.panels[level - 1].view.is_open()
            };
            let parent_index = *state.panels[level].path.last().unwrap();
            let current = parent_layout.as_ref().and_then(|p| {
                let row = p.items.get(parent_index)?;
                row.visible?;
                Some(Rect::new(
                    p.popup.min_x(),
                    row.frame.min_y(),
                    p.popup.size.width,
                    row.frame.size.height,
                ))
            });
            if (!parent_open || current.is_none()) && state.panels[level].view.is_open() {
                state.panels[level].view.deactivate();
            }
            let preferred_dir = if level == 0 {
                if text.layout_direction().is_rtl() {
                    crate::composite::SubmenuDirection::Left
                } else {
                    crate::composite::SubmenuDirection::Right
                }
            } else {
                state.panels[level - 1].view.actual_submenu_direction()
            };
            state.panels[level]
                .view
                .set_submenu_direction(preferred_dir);
            let anchor = current
                .or_else(|| {
                    state.panels[level]
                        .layout
                        .as_ref()
                        .map(|layout| layout.anchor)
                })
                .unwrap_or_default();
            let labels = state
                .entries_at(&state.panels[level].path)
                .unwrap_or_default()
                .iter()
                .map(|entry| entry.label().to_owned())
                .collect::<Vec<_>>();
            let shortcuts = state.panel_shortcuts(&state.panels[level].path, &labels);
            let icons = state.panel_icons(&state.panels[level].path, &labels);
            render_menu_panel(
                &mut state.panels[level],
                &labels,
                &shortcuts,
                &icons,
                anchor,
                scene,
                text,
                clip,
                theme,
                compact,
            );
        }
        state.retiring.retain(|panel| panel.view.is_presented());
    }
    fn declared_parts(&self) -> Vec<SemanticPart> {
        let Some(state) = self.menu.content_state.as_ref() else {
            return Vec::new();
        };
        if !self.overlay_open()
            || state.root_generation != self.menu.open_generation()
            || self.model_revision().is_none()
        {
            return Vec::new();
        }
        let level = self.active_level();
        let mut parts = Vec::new();
        let mut append = |entries: &[MenuEntry],
                          layout: &crate::feedback_view::MenuLayout,
                          ids: &[usize],
                          group: usize,
                          active: bool,
                          read_only: bool,
                          expanded: Option<usize>| {
            parts.push(SemanticPart {
                index: group,
                frame: layout.popup,
                focused: false,
                semantics: ContentSemantics::new(ContentRole::Menu, ""),
            });
            for (index, (entry, row)) in entries.iter().zip(&layout.items).enumerate() {
                if matches!(entry, MenuEntry::Separator) {
                    continue;
                }
                let style = entry.style();
                let mut semantics = ContentSemantics::new(ContentRole::MenuItem, entry.label());
                semantics.disabled = style.disabled;
                semantics.selected = style.checked.unwrap_or(false);
                semantics.value = style
                    .checked
                    .map(|checked| if checked { "on" } else { "off" }.into());
                semantics.expanded =
                    (!read_only && style.submenu).then_some(expanded == Some(index));
                parts.push(SemanticPart {
                    index: ids[index],
                    frame: row.frame,
                    focused: !read_only && active && layout.active_item == index && !style.disabled,
                    semantics,
                });
            }
        };
        if let (Some(layout), Some(group)) = (&self.popup, state.root_group) {
            append(
                state.entries.as_deref().unwrap(),
                layout,
                &state.root_parts,
                group,
                level == 0,
                self.menu.is_read_only(),
                state
                    .panels
                    .first()
                    .filter(|p| p.view.is_open())
                    .map(|p| p.path[0]),
            );
        }
        for (index, panel) in state
            .panels
            .iter()
            .enumerate()
            .filter(|(_, p)| p.view.is_open())
        {
            if let Some(layout) = &panel.layout {
                append(
                    state.entries_at(&panel.path).unwrap(),
                    layout,
                    &panel.parts,
                    panel.group,
                    level == index + 1,
                    panel.view.is_read_only(),
                    state
                        .panels
                        .get(index + 1)
                        .filter(|p| p.view.is_open())
                        .map(|p| *p.path.last().unwrap()),
                );
            }
        }
        parts
    }
    fn declared_parent(&self, part: usize) -> Option<usize> {
        let state = self.menu.content_state.as_ref()?;
        if !self.menu.is_open() || state.root_generation != self.menu.open_generation() {
            return None;
        }
        if state.root_parts.contains(&part) {
            return state.root_group;
        }
        for panel in state.panels.iter().filter(|p| p.view.is_open()) {
            if panel.group == part {
                return Some(panel.parent);
            }
            if panel.parts.contains(&part) {
                return Some(panel.group);
            }
        }
        None
    }
}
#[allow(clippy::too_many_arguments)]
fn render_menu_panel(
    panel: &mut MenuPanel,
    labels: &[String],
    shortcuts: &[Option<String>],
    icons: &[Option<String>],
    anchor: Rect,
    scene: &mut Scene,
    text: &mut dyn ButtonTextRenderer,
    clip: Rect,
    theme: ContentTheme,
    compact: bool,
) {
    if let Some(context) = text.motion_context() {
        panel.view.set_reduced_motion(context.reduced_motion);
    }
    let labels = labels.iter().map(String::as_str).collect::<Vec<_>>();
    let shortcut_refs = shortcuts.iter().map(|s| s.as_deref()).collect::<Vec<_>>();
    let icon_refs = icons.iter().map(|s| s.as_deref()).collect::<Vec<_>>();
    let layout = panel.view.render_with_shortcuts_and_icons(
        scene,
        &mut TextAdapter(text),
        &labels,
        &shortcut_refs,
        &icon_refs,
        anchor,
        clip,
        Some(clip),
        theme.palette,
        proposal::TextRole::UiBody,
        compact,
    );
    if layout.is_some() {
        panel.layout = layout;
    } else if !panel.view.is_presented() {
        panel.layout = None;
    }
    if panel.view.needs_animation() {
        text.request_animation_frame();
    }
}

#[cfg(test)]
mod trigger_focus_admission_tests {
    use super::*;
    use crate::extended::{Axis, Stack};
    use crate::layout::MeasuredChild;
    use std::time::Duration;
    use tekes_ui_scene::{Scene, Size};
    use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

    const ROOT: ComponentId = ComponentId(7420);
    const BODY: ComponentId = ComponentId(7421);
    const EDITOR: ComponentId = ComponentId(7422);
    const MENU: ComponentId = ComponentId(7423);

    #[derive(Debug)]
    struct ComposingDelegate {
        composing: bool,
    }
    impl Component for ComposingDelegate {
        fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
            CurveSubtreeCapability::Recursive
        }
        fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
            MeasuredChild::new(Size::new(180., 32.))
        }
        fn focusable(&self) -> bool {
            true
        }
        fn composing(&self) -> bool {
            self.composing
        }
        fn delegates_text_keys(&self) -> bool {
            true
        }
    }

    struct Text;
    impl ButtonTextRenderer for Text {
        fn motion_context(&self) -> Option<crate::ControlMotionContext> {
            Some(crate::ControlMotionContext {
                now: Duration::ZERO,
                reduced_motion: true,
            })
        }
        fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
            Size::new(
                (value.chars().count() as f32 * 8.).min(width),
                role.style().line_height,
            )
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: crate::ButtonTextAlign,
            _: Rgba,
        ) {
        }
    }

    #[test]
    fn composing_delegated_owner_refuses_menu_pointer_before_trigger_mutation() {
        let body = Content::new(
            BODY,
            StackContent {
                model: Stack {
                    axis: Axis::Vertical,
                    gap: 8.,
                },
                children: vec![
                    Content::new(EDITOR, ComposingDelegate { composing: false }),
                    Content::new(MENU, MenuContent::new("Theme", vec!["System".into()])),
                ],
                flexible_child: None,
                layout_direction: None,
            },
        );
        let mut panel = PanelContent::new(body).unwrap();
        panel.set_padding(Some(crate::Insets::default())).unwrap();
        let mut host = ContentHost::new(Content::new(ROOT, panel)).unwrap();
        let frame = Rect::new(0., 0., 280., 120.);
        let mut text = Text;
        host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        )
        .unwrap();
        // Match the existing delegated-composition admission fixture: establish
        // the mounted owner first, then model its active composition. A direct
        // focus transfer here would additionally demand this synthetic
        // component's curved reveal geometry, which is outside this test.
        host.focused = Some(EDITOR);
        host.get_mut(EDITOR)
            .unwrap()
            .component_mut::<ComposingDelegate>()
            .unwrap()
            .set_focus(true, false);
        host.get_mut(EDITOR)
            .unwrap()
            .component_mut::<ComposingDelegate>()
            .unwrap()
            .composing = true;
        host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        )
        .unwrap();
        assert!(host.is_composing());
        assert!(
            !host.focus(Some(MENU), false),
            "the existing delegated-composition focus admission must refuse this transfer"
        );
        let point = host.get(MENU).unwrap().frame().center();

        let down = host.event(&ContentEvent::PointerDown(point));
        assert!(!down.consumed && !down.capture_pointer);
        assert_eq!(host.focused(), Some(EDITOR));
        assert!(host.pointer_capture().is_none());
        let menu = host.get(MENU).unwrap().component::<MenuContent>().unwrap();
        assert!(!menu.trigger.button.state.pressed);
        assert!(!menu.menu.is_open());

        host.event(&ContentEvent::PointerUp(point));
        let menu = host.get(MENU).unwrap().component::<MenuContent>().unwrap();
        assert!(!menu.menu.is_open());
        assert_eq!(host.focused(), Some(EDITOR));
    }
}
fn deliver_menu_input(view: &mut MenuView, event: &ContentEvent) -> (MenuEvent, bool) {
    let mut wheel = false;
    let result = match event {
        ContentEvent::PointerMove(p) => {
            view.pointer_move_at(*p);
            MenuEvent::None
        }
        ContentEvent::PointerDown(p) => view.pointer_down_at(*p),
        ContentEvent::PointerUp(p) => view.pointer_up_at(*p),
        ContentEvent::Key { key, down } => view.key(*key, *down),
        ContentEvent::Scroll {
            position,
            delta,
            precise,
            begin,
            end,
            momentum,
            time,
        } => {
            wheel = matches!(
                view.wheel_event(MenuWheelInput {
                    point: *position,
                    delta: *delta,
                    precise: *precise,
                    begin: *begin,
                    end: *end,
                    momentum: *momentum,
                    time: *time
                }),
                crate::feedback_view::MenuWheelEvent::Consumed { .. }
            );
            MenuEvent::None
        }
        ContentEvent::Cancel => view.deactivate(),
        _ => MenuEvent::None,
    };
    (result, wheel)
}

impl Component for MenuContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }
    fn fixed_slots(&self) -> bool {
        true
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if self.children().len() > 1 {
            return Err(CompositionError::InvalidSlotCount);
        }
        if !self.children().is_empty() && self.trigger.label.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        Ok(())
    }
    fn children(&self) -> &[Content] {
        self.menu
            .content_state
            .as_ref()
            .map_or(&[], |state| state.trigger_content.as_slice())
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        self.menu
            .content_state
            .as_mut()
            .map(|state| &mut state.trigger_content)
    }
    fn child_theme(&self, theme: ContentTheme) -> ContentTheme {
        action_child_theme(&self.trigger, theme)
    }
    fn focus_decoration_above_siblings(&self) -> bool {
        self.trigger.focus_decoration_above_siblings()
    }
    fn help(&self) -> Option<(&str, u64)> {
        if let Some(help) = self.trigger.help() {
            return Some(help);
        }
        let has_trigger_content = self
            .menu
            .content_state
            .as_ref()
            .is_some_and(|s| !s.trigger_content.is_empty());
        if (self.trigger.is_toolbar_icon_slot()
            || self.trigger.is_navigation_trailing_slot()
            || has_trigger_content)
            && !self.trigger.label.trim().is_empty()
        {
            Some((self.trigger.label.as_str(), 0))
        } else {
            None
        }
    }
    fn requires_icon_services(&self) -> bool {
        self.trigger.requires_icon_services()
    }
    fn icon_error(&self) -> Option<IconRenderError> {
        self.trigger.icon_error()
    }
    fn action_payload(&self, kind: ContentActionKind) -> Option<ContentActionPayload> {
        (kind == ContentActionKind::Activate)
            .then(|| {
                self.menu
                    .content_state
                    .as_ref()
                    .and_then(|state| state.selection_event.clone())
                    .map(ContentActionPayload::MenuSelection)
            })
            .flatten()
    }
    fn action_payload_current(&self, payload: &ContentActionPayload) -> bool {
        let ContentActionPayload::MenuSelection(selection) = payload else {
            return true;
        };
        selection.context_request.is_none()
            || self.model_revision() == Some(selection.model_revision)
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.trigger.lifecycle(event);
            self.menu.deactivate();
            self.menu.clear_presentation();
            self.popup = None;
            if let Some(state) = &mut self.menu.content_state {
                state.selection_event = None;
                if let Some(context) = &mut state.context {
                    *context = ContextMenuState::default();
                }
                state.last_frame = None;
                state.corridor_origin = None;
                state.pending_hover = None;
                for panel in state.panels.iter_mut().chain(&mut state.retiring) {
                    panel.view.deactivate();
                    panel.view.clear_presentation();
                }
                state.panels.clear();
                state.retiring.clear();
                state.root_parts.clear();
                state.root_group = None;
            }
        }
    }
    fn semantic_part_parent(&self, part: usize) -> Option<usize> {
        self.declared_parent(part)
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        if self.declared() {
            return self.declared_parts();
        }
        if !self.overlay_open() || self.model_revision().is_none() {
            return Vec::new();
        }
        let read_only = self.menu.is_read_only();
        self.popup.as_ref().map_or_else(Vec::new, |p| {
            p.items
                .iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    let label = self.labels.get(index)?;
                    let style = self.menu.item_style(index);
                    if style.is_some_and(|style| style.separator) {
                        return None;
                    }
                    Some({
                        let frame = item.frame;
                        let mut semantics = ContentSemantics::new(ContentRole::MenuItem, label);
                        semantics.disabled = style.is_some_and(|style| style.disabled);
                        semantics.selected = style.map_or(self.selected == Some(index), |style| {
                            style.checked.unwrap_or(false)
                        });
                        semantics.value = style
                            .and_then(|style| style.checked)
                            .map(|checked| if checked { "on" } else { "off" }.into());
                        SemanticPart {
                            index,
                            frame,
                            focused: !read_only && p.active_item == index && !semantics.disabled,
                            semantics,
                        }
                    })
                })
                .collect()
        })
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        if !self.reconcile_trigger() || self.context().is_some() && part.is_none() {
            return ContentResponse::default();
        }
        if self.declared() {
            return self.declared_ax(part, action);
        }
        if let Some(index) = part {
            if matches!(action, AccessibilityAction::Focus) {
                return if self.menu.focus_item(index) {
                    ContentResponse::consumed(true)
                } else {
                    ContentResponse::default()
                };
            }
            if !matches!(action, AccessibilityAction::Press) {
                return ContentResponse::default();
            }
            if let MenuEvent::Activated { index, .. } = self.menu.activate_item(index) {
                self.select(index);
                return ContentResponse {
                    consumed: true,
                    changed: true,
                    activated: true,
                    ..Default::default()
                };
            }
            return ContentResponse::default();
        }
        self.trigger_accessibility_action(action)
    }

    fn measure(&mut self, t: &mut dyn ButtonTextRenderer, a: Size) -> MeasuredChild {
        if self.context().is_some() {
            return MeasuredChild::new(Size::default());
        }
        if let Some(state) = &mut self.menu.content_state
            && let Some(content) = state.trigger_content.first_mut()
        {
            return measure_action_slot(&self.trigger, content, &mut state.trigger_measured, t, a);
        }
        self.trigger.measure(t, a)
    }
    fn min_inline_width(&mut self, t: &mut dyn ButtonTextRenderer) -> f32 {
        if self.context().is_some() {
            return 0.0;
        }
        self.measure(t, Size::new(1e6, 1e6)).size.width
    }
    fn arrange(&mut self, t: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.measure(t, frame.size);
        if let Some(state) = &mut self.menu.content_state
            && let Some(content) = state.trigger_content.first_mut()
        {
            let layout = resolve_action_slot(&self.trigger, state.trigger_measured, frame, clip, t);
            let body = if self.trigger.uses_toolbar_icon_slot()
                || self.trigger.is_navigation_trailing_slot()
            {
                super::button::action_content_frame(&self.trigger, layout, state.trigger_measured)
            } else {
                layout.content
            };
            content.arrange(t, body, body.intersection(&clip).unwrap_or_default());
        } else {
            self.trigger.arrange(t, frame, clip);
        }
    }
    fn paint(
        &mut self,
        s: &mut Scene,
        t: &mut dyn ButtonTextRenderer,
        f: Rect,
        c: Rect,
        theme: ContentTheme,
    ) {
        self.reconcile_trigger();
        if self.context().is_some() {
            return;
        }
        if let Some(state) = &self.menu.content_state
            && !state.trigger_content.is_empty()
        {
            let prev_insets = self.trigger.button.horizontal_inset_override;
            if prev_insets.is_none() && !self.trigger.is_toolbar_icon_slot() {
                let insets = self.trigger.resolved_horizontal_insets(t);
                self.trigger
                    .button
                    .set_horizontal_inset_override(Some(insets));
            }
            let prev_radii = self.trigger.button.corner_radii;
            if self.trigger.is_navigation_trailing_slot() {
                let r = proposal::metric("radius", "radius-row").unwrap_or(6.0);
                self.trigger
                    .button
                    .set_corner_radii(Some(tekes_ui_scene::CornerRadii::uniform(r)));
            }
            self.trigger.render_toolbar_icon_frame(
                s,
                t,
                state.trigger_measured,
                f,
                Some(c),
                theme.palette,
                self.trigger.variant,
            );
            self.trigger.button.set_corner_radii(prev_radii);
            self.trigger
                .button
                .set_horizontal_inset_override(prev_insets);
        } else {
            self.trigger.paint(s, t, f, c, theme);
        }
    }
    fn paint_overlay(
        &mut self,
        s: &mut Scene,
        t: &mut dyn ButtonTextRenderer,
        f: Rect,
        c: Rect,
        theme: ContentTheme,
    ) {
        self.reconcile_trigger();
        if let Some(context) = t.motion_context() {
            // Same host-clock bridge as ScrollContent. The nested MenuViews
            // retain their own ScrollArea; no second scroll state is introduced.
            let state = self
                .menu
                .content_state
                .as_mut()
                .expect("reconciled declaration");
            let dt = state
                .last_frame
                .replace(context.now)
                .map(|previous| context.now.saturating_sub(previous).as_secs_f32());
            self.menu.set_reduced_motion(context.reduced_motion);
            if let Some(dt) = dt {
                self.menu.tick(dt);
            }
            let state = self.menu.content_state.as_mut().unwrap();
            for panel in state.panels.iter_mut().chain(&mut state.retiring) {
                panel.view.set_reduced_motion(context.reduced_motion);
                if let Some(dt) = dt {
                    panel.view.tick(dt);
                }
            }
            let due = if state.entries.is_some()
                && let Some(pending) = state.pending_hover
                && context.now >= pending.deadline
            {
                state.pending_hover = None;
                state.corridor_origin = None;
                Some((pending.level, pending.point))
            } else {
                None
            };
            if let Some((level, point)) = due {
                self.apply_declared_pointer_move(level, point);
            }
        }
        let popup_viewport = self
            .menu
            .content_state
            .as_ref()
            .and_then(|state| state.popup_viewport)
            .unwrap_or(c);
        let (f, c) = self.context().map_or((f, popup_viewport), |context| {
            (context.anchor, context.viewport)
        });
        let compact = self.compact();
        let labels = self.labels.iter().map(String::as_str).collect::<Vec<_>>();
        let shortcuts = self
            .menu
            .content_state
            .as_ref()
            .map(|state| state.panel_shortcuts(&[], &self.labels))
            .unwrap_or_default();
        let shortcut_refs = shortcuts.iter().map(|s| s.as_deref()).collect::<Vec<_>>();
        let icons = self
            .menu
            .content_state
            .as_ref()
            .map(|state| state.panel_icons(&[], &self.labels))
            .unwrap_or_default();
        let icon_refs = icons.iter().map(|s| s.as_deref()).collect::<Vec<_>>();
        self.popup = self.menu.render_with_shortcuts_and_icons(
            s,
            &mut TextAdapter(t),
            &labels,
            &shortcut_refs,
            &icon_refs,
            f,
            c,
            Some(c),
            theme.palette,
            proposal::TextRole::UiBody,
            compact,
        );
        if self.declared() {
            self.paint_declared_panels(s, t, c, theme);
        }
        let pending_hover = self
            .menu
            .content_state
            .as_ref()
            .is_some_and(|state| state.pending_hover.is_some());
        if self.menu.needs_animation() || pending_hover {
            t.request_animation_frame();
        }
    }
    fn overlay_open(&self) -> bool {
        self.trigger.focusable() && self.menu.is_open()
    }
    fn overlay_presented(&self) -> bool {
        self.menu.is_open()
            || self.menu.is_presented()
            || self.menu.content_state.as_ref().is_some_and(|state| {
                state
                    .panels
                    .iter()
                    .chain(&state.retiring)
                    .any(|panel| panel.view.is_open() || panel.view.is_presented())
            })
    }
    fn overlay_event(&mut self, e: &ContentEvent) -> ContentResponse {
        self.handle_menu(e)
    }
    fn focusable(&self) -> bool {
        self.context().is_none() && self.trigger.focusable()
    }
    fn set_focus(&mut self, f: bool, v: bool) {
        self.trigger.set_focus(f, v);
        if !f {
            self.menu.deactivate();
            self.close_panels();
        }
    }
    fn event(&mut self, e: &ContentEvent) -> ContentResponse {
        if self.context().is_some() {
            if matches!(e, ContentEvent::Cancel) {
                self.retire_context();
            }
            return ContentResponse::default();
        }
        let was_open = self.menu.is_open();
        if !self.reconcile_trigger() {
            return ContentResponse {
                changed: was_open,
                ..Default::default()
            };
        }
        if matches!(e, ContentEvent::Cancel) {
            self.menu.deactivate();
            self.close_panels();
        }
        let mut r = self.trigger.event(e);
        if r.activated {
            self.show_menu();
            // Opening the original trigger is not selecting a menu command.
            r.activated = false;
        }
        r
    }
    fn semantic_hidden(&self) -> bool {
        self.context().is_some() && !self.menu.is_open()
    }
    fn semantic_frame(&self, frame: Rect) -> Rect {
        if self.context().is_some() {
            self.popup.as_ref().map_or(frame, |layout| layout.popup)
        } else {
            frame
        }
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = self.trigger.semantics();
        s.role = if self.context().is_some() {
            ContentRole::Menu
        } else {
            ContentRole::MenuButton
        };
        s.expanded = Some(self.overlay_open());
        s.value = if self.declared() {
            self.menu
                .content_state
                .as_ref()
                .and_then(|state| state.selection_event.as_ref())
                .map(|selection| selection.label().to_owned())
        } else {
            self.selected.and_then(|i| self.labels.get(i).cloned())
        };
        s
    }
}

impl std::fmt::Display for MenuEntriesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::EmptyValue => "menu entry value must not be empty",
            Self::DuplicateValue => "menu sibling values must be unique",
            Self::EmptyLabel => "menu entry label must not be empty",
        })
    }
}
impl std::error::Error for MenuEntriesError {}
impl std::fmt::Display for MenuValuesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Count => "menu values must match label count",
            Self::Empty => "menu value must not be empty",
            Self::Duplicate => "menu values must be unique",
        })
    }
}
impl std::error::Error for MenuValuesError {}

/// Mount-bound attachment between an original row/content and its menu node.
/// Neither identifier is a business destination; capture business data by owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextMenuBinding {
    owner: ComponentId,
    owner_mount: u64,
    menu: ComponentId,
    menu_mount: u64,
}
impl ContextMenuBinding {
    pub fn owner(self) -> ComponentId {
        self.owner
    }
}
/// Immutable provenance of one accepted context request. The SDK retains the
/// corresponding anchor geometry; clients do not pass popup coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextMenuRequest {
    binding: ContextMenuBinding,
    source: ContentActionSource,
    anchor_identity: u64,
}
impl ContextMenuRequest {
    pub fn owner(self) -> ComponentId {
        self.binding.owner
    }
    pub fn owner_mount(self) -> u64 {
        self.binding.owner_mount
    }
    pub fn source(self) -> ContentActionSource {
        self.source
    }
    pub fn anchor_identity(self) -> u64 {
        self.anchor_identity
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextMenuError {
    NotContextMenu,
    OwnerUnavailable,
    MenuUnavailable,
    StaleBinding,
    MissingLayout,
    Composing,
    InputCaptured,
    OverlayActive,
}
#[derive(Debug, Default)]
struct ContextMenuState {
    binding: Option<ContextMenuBinding>,
    request: Option<ContextMenuRequest>,
    owner_frame: Rect,
    anchor: Rect,
    viewport: Rect,
}
impl Content {
    fn context_menu_ids(&self, ids: &mut Vec<ComponentId>) {
        if self
            .component::<MenuContent>()
            .is_some_and(|menu| menu.context().is_some())
        {
            ids.push(self.id);
        }
        for child in self.component.children() {
            child.context_menu_ids(ids);
        }
    }
}
impl ContentHost {
    /// Attach to current mounts. A removed/reinserted owner must explicitly bind
    /// again; an old attachment can never open a replacement with the same ID.
    pub fn bind_context_menu(
        &mut self,
        owner: ComponentId,
        menu: ComponentId,
    ) -> Result<ContextMenuBinding, ContextMenuError> {
        let source = self
            .scope()
            .find_active(owner)
            .filter(|node| !node.component.semantics().disabled)
            .ok_or(ContextMenuError::OwnerUnavailable)?;
        let owner_mount = source.mount;
        let node = self
            .scope()
            .find_active(menu)
            .ok_or(ContextMenuError::MenuUnavailable)?;
        if owner == menu
            || node
                .component::<MenuContent>()
                .and_then(MenuContent::context)
                .is_none()
        {
            return Err(ContextMenuError::NotContextMenu);
        }
        let binding = ContextMenuBinding {
            owner,
            owner_mount,
            menu,
            menu_mount: node.mount,
        };
        let popup = self
            .root
            .find_mut(menu)
            .unwrap()
            .component_mut::<MenuContent>()
            .unwrap();
        popup.retire_context();
        popup.context_mut().unwrap().binding = Some(binding);
        self.dirty = true;
        Ok(binding)
    }
    /// Native auxiliary action discovery for this original, currently laid-out
    /// owner. It never turns an ordinary Press into a menu request.
    pub fn can_show_context_menu(&self, owner: ComponentId) -> bool {
        self.last_layout.is_some()
            && self.context_input_barrier().is_ok()
            && self.context_binding_for(owner).is_some()
    }
    pub(super) fn context_menu_owners_in_scope(
        &self,
        by_id: &std::collections::HashMap<ComponentId, &Content>,
    ) -> std::collections::HashSet<ComponentId> {
        let mut owners = std::collections::HashSet::new();
        if self.last_layout.is_none() || self.context_input_barrier().is_err() {
            return owners;
        }
        for node in by_id.values() {
            let Some(menu) = node.component::<MenuContent>() else {
                continue;
            };
            let Some(binding) = menu.context().and_then(|context| context.binding) else {
                continue;
            };
            if binding.menu != node.id
                || node.mount != binding.menu_mount
                || !menu.trigger.focusable()
                || menu.labels.is_empty()
            {
                continue;
            }
            let Some(owner) = by_id.get(&binding.owner) else {
                continue;
            };
            if owner.mount != binding.owner_mount || owner.component.semantics().disabled {
                continue;
            }
            if owner
                .component
                .semantic_frame(owner.frame)
                .intersection(&owner.clip)
                .is_some_and(|frame| !frame.is_empty())
            {
                owners.insert(binding.owner);
            }
        }
        owners
    }
    fn context_binding_for(&self, owner: ComponentId) -> Option<ContextMenuBinding> {
        self.context_bindings().into_iter().find(|binding| {
            binding.owner == owner
                && self.context_owner_frame(*binding).is_ok()
                && self
                    .root
                    .find(binding.menu)
                    .and_then(|node| node.component::<MenuContent>())
                    .is_some_and(|menu| {
                        menu.trigger.focusable()
                            && !menu.labels.is_empty()
                            && menu.context().and_then(|context| context.binding) == Some(*binding)
                    })
        })
    }
    pub(super) fn context_menu_accessibility_action(
        &mut self,
        owner: ComponentId,
        part: Option<usize>,
    ) -> ContentResponse {
        if part.is_some() {
            return ContentResponse::default();
        }
        let Some(binding) = self.context_binding_for(owner) else {
            return ContentResponse::default();
        };
        if self
            .open_context_menu(binding, ContentActionSource::Accessibility, None)
            .is_ok()
        {
            ContentResponse::consumed(true)
        } else {
            ContentResponse::default()
        }
    }
    fn context_bindings(&self) -> Vec<ContextMenuBinding> {
        let mut ids = Vec::new();
        self.scope().context_menu_ids(&mut ids);
        ids.into_iter()
            .filter_map(|id| {
                self.scope()
                    .find_active(id)?
                    .component::<MenuContent>()?
                    .context()?
                    .binding
            })
            .collect()
    }
    fn context_owner_frame(&self, binding: ContextMenuBinding) -> Result<Rect, ContextMenuError> {
        let owner = self
            .scope()
            .find_active(binding.owner)
            .ok_or(ContextMenuError::OwnerUnavailable)?;
        let menu = self
            .scope()
            .find_active(binding.menu)
            .ok_or(ContextMenuError::MenuUnavailable)?;
        if owner.mount != binding.owner_mount || menu.mount != binding.menu_mount {
            return Err(ContextMenuError::StaleBinding);
        }
        if owner.component.semantics().disabled {
            return Err(ContextMenuError::OwnerUnavailable);
        }
        owner
            .component
            .semantic_frame(owner.frame)
            .intersection(&owner.clip)
            .filter(|frame| !frame.is_empty())
            .ok_or(ContextMenuError::OwnerUnavailable)
    }
    fn context_input_barrier(&self) -> Result<(), ContextMenuError> {
        if !self.window_active || self.reading_transaction {
            return Err(ContextMenuError::OwnerUnavailable);
        }
        if self.captured.is_some() || !self.text_keys.is_empty() {
            return Err(ContextMenuError::InputCaptured);
        }
        if self
            .focused_text()
            .is_some_and(|surface| surface.input.marked.is_some())
            || self
                .focused
                .and_then(|id| self.root.find(id))
                .is_some_and(|node| node.component.composing())
        {
            return Err(ContextMenuError::Composing);
        }
        if self.scope().overlay_id().is_some_and(|id| {
            self.root
                .find(id)
                .and_then(|node| node.component::<MenuContent>())
                .and_then(MenuContent::context)
                .is_none()
        }) {
            return Err(ContextMenuError::OverlayActive);
        }
        Ok(())
    }
    /// Keyboard/assistive intent for the original owner. This uses its SDK rect,
    /// keeps the editor focus and never commits or cancels marked text. Physical
    /// Shift+F10/Menu input reaches the same path through ContentEvent::KeyInput.
    pub fn request_context_menu(
        &mut self,
        binding: ContextMenuBinding,
        source: ContentActionSource,
    ) -> Result<ContextMenuRequest, ContextMenuError> {
        self.open_context_menu(binding, source, None)
    }
    /// Open a bound context menu anchored to an explicit button/trigger rect
    /// (e.g. a trailing `…` button on a row or header) without mutating selection.
    pub fn request_context_menu_anchored(
        &mut self,
        binding: ContextMenuBinding,
        anchor: Rect,
        source: ContentActionSource,
    ) -> Result<ContextMenuRequest, ContextMenuError> {
        self.open_context_menu_with_anchor(binding, source, Some(anchor))
    }
    /// Return the current `ContextMenuBinding` attached to `owner`, if valid.
    pub fn context_menu_binding(&self, owner: ComponentId) -> Option<ContextMenuBinding> {
        self.context_binding_for(owner)
    }
    fn open_context_menu(
        &mut self,
        binding: ContextMenuBinding,
        source: ContentActionSource,
        pointer: Option<Point>,
    ) -> Result<ContextMenuRequest, ContextMenuError> {
        let anchor = pointer.map(|point| Rect::new(point.x, point.y, 0., 0.));
        self.open_context_menu_with_anchor(binding, source, anchor)
    }
    fn open_context_menu_with_anchor(
        &mut self,
        binding: ContextMenuBinding,
        source: ContentActionSource,
        anchor: Option<Rect>,
    ) -> Result<ContextMenuRequest, ContextMenuError> {
        self.reconcile_context_menus();
        self.context_input_barrier()?;
        if self.last_layout.is_none() {
            return Err(ContextMenuError::MissingLayout);
        }
        let frame = self.context_owner_frame(binding)?;
        let node = self
            .root
            .find(binding.menu)
            .ok_or(ContextMenuError::MenuUnavailable)?;
        let popup = node
            .component::<MenuContent>()
            .ok_or(ContextMenuError::NotContextMenu)?;
        if popup.context().and_then(|context| context.binding) != Some(binding) {
            return Err(ContextMenuError::StaleBinding);
        }
        if !popup.trigger.focusable() || popup.labels.is_empty() {
            return Err(ContextMenuError::MenuUnavailable);
        }
        for previous in self.context_bindings() {
            self.root
                .find_mut(previous.menu)
                .unwrap()
                .component_mut::<MenuContent>()
                .unwrap()
                .retire_context();
        }
        let request = ContextMenuRequest {
            binding,
            source,
            anchor_identity: actions::next_mount(),
        };
        let (_, viewport) = self.last_layout.unwrap();
        let popup = self
            .root
            .find_mut(binding.menu)
            .unwrap()
            .component_mut::<MenuContent>()
            .unwrap();
        let context = popup.context_mut().unwrap();
        context.request = Some(request);
        context.owner_frame = frame;
        context.anchor = anchor.unwrap_or(frame);
        context.viewport = viewport;
        popup.show_menu();
        self.sync_list_trailing_menu_open();
        self.suppress_help();
        self.dirty = true;
        Ok(request)
    }
    fn sync_list_trailing_menu_open(&mut self) {
        let open_owner = self.context_bindings().into_iter().find_map(|binding| {
            self.root
                .find(binding.menu)
                .and_then(|node| node.component::<MenuContent>())
                .is_some_and(|menu| menu.menu.is_open())
                .then_some(binding.owner)
        });
        let mut list_ids = Vec::new();
        self.collect_keyed_list_ids(&mut list_ids);
        for list_id in list_ids {
            let matched = open_owner.filter(|owner| {
                self.root
                    .find(list_id)
                    .and_then(|n| n.component::<KeyedSelectableListContent>())
                    .is_some_and(|list| list.trailing_action_rect_for_row(*owner).is_some())
            });
            if let Some(list) = self
                .root
                .find_mut(list_id)
                .and_then(|n| n.component_mut::<KeyedSelectableListContent>())
            {
                list.set_active_trailing_row_id(matched);
            }
        }
    }
    fn collect_keyed_list_ids(&self, out: &mut Vec<ComponentId>) {
        fn walk(node: &Content, out: &mut Vec<ComponentId>) {
            if node.component::<KeyedSelectableListContent>().is_some() {
                out.push(node.id());
            }
            for child in node.component.children() {
                walk(child, out);
            }
        }
        walk(&self.root, out);
    }
    pub(super) fn list_trailing_accessibility_action(
        &mut self,
        list_id: ComponentId,
        part: usize,
    ) -> Option<ContentResponse> {
        let trailing_target = self
            .scope()
            .find_active(list_id)?
            .component::<KeyedSelectableListContent>()?
            .trailing_action_target_for_part(part);
        if let Some((row_id, rect)) = trailing_target {
            let binding = self.context_binding_for(row_id)?;
            let changed = self
                .open_context_menu_with_anchor(
                    binding,
                    ContentActionSource::Accessibility,
                    Some(rect),
                )
                .is_ok();
            return Some(ContentResponse::consumed(changed));
        }
        let is_row_aux = self
            .scope()
            .find_active(list_id)?
            .component::<KeyedSelectableListContent>()?
            .is_row_auxiliary_part(part);
        if is_row_aux {
            let owner = self.root.find_mut(list_id)?;
            let result = owner
                .component
                .accessibility_action(Some(part), &AccessibilityAction::Press);
            owner.record_actions(
                &result,
                ContentActionSource::Accessibility,
                true,
                &mut self.actions,
            );
            return Some(result);
        }
        None
    }
    fn find_list_trailing_hit(&self, point: Point) -> Option<(ComponentId, Rect)> {
        let mut list_ids = Vec::new();
        self.collect_keyed_list_ids(&mut list_ids);
        for list_id in list_ids {
            let Some(node) = self.scope().find_active(list_id) else {
                continue;
            };
            if node.visible().is_none_or(|clip| !clip.contains(point)) {
                continue;
            }
            if let Some(list) = node.component::<KeyedSelectableListContent>()
                && let Some(hit) = list.trailing_action_hit(point)
            {
                return Some(hit);
            }
        }
        None
    }
    pub(super) fn reconcile_context_menus(&mut self) {
        let mut ids = Vec::new();
        self.root.context_menu_ids(&mut ids);
        for id in ids {
            let popup = self
                .root
                .find(id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap();
            let context = popup.context().unwrap();
            let invalid = context.request.is_some()
                && (!self.window_active
                    || context
                        .binding
                        .and_then(|binding| self.context_owner_frame(binding).ok())
                        != Some(context.owner_frame));
            if invalid {
                self.root
                    .find_mut(id)
                    .unwrap()
                    .component_mut::<MenuContent>()
                    .unwrap()
                    .retire_context();
            }
        }
        self.sync_list_trailing_menu_open();
    }
    pub(super) fn arrange_context_menus(&mut self, viewport: Rect, clip: Rect) {
        self.reconcile_context_menus();
        for binding in self.context_bindings() {
            if let Some(context) = self
                .root
                .find_mut(binding.menu)
                .unwrap()
                .component_mut::<MenuContent>()
                .unwrap()
                .context_mut()
            {
                context.viewport = viewport.intersection(&clip).unwrap_or_default();
            }
        }
    }
    pub(super) fn context_menu_event(&mut self, event: &ContentEvent) -> Option<ContentResponse> {
        let bindings = self.context_bindings();
        let outside_down = match event {
            ContentEvent::PointerDown(point) => Some(*point),
            ContentEvent::Pointer(pointer)
                if pointer.phase == PointerPhase::Down
                    && pointer.is_primary()
                    && !pointer.modifiers.control =>
            {
                Some(pointer.position)
            }
            _ => None,
        };
        if let Some(point) = outside_down {
            let mut retired_owners = Vec::new();
            let mut inside_open_popup = false;
            for binding in &bindings {
                let menu = self
                    .root
                    .find_mut(binding.menu)
                    .unwrap()
                    .component_mut::<MenuContent>()
                    .unwrap();
                if menu.menu.is_open() {
                    if menu.context_contains_popup(point) {
                        inside_open_popup = true;
                    } else {
                        // The host receives window-margin clicks too. MenuRuntime
                        // ignores points beyond its own visible bounds, so retire
                        // the original context here before ordinary row routing.
                        menu.retire_context();
                        retired_owners.push(binding.owner);
                    }
                }
            }
            if !retired_owners.is_empty() {
                self.sync_list_trailing_menu_open();
                if self.scope().overlay_id().is_none()
                    && self.overlay_scope_id().is_none()
                    && self.modal.is_none()
                    && let Some((row_id, rect)) = self.find_list_trailing_hit(point)
                    && !retired_owners.contains(&row_id)
                    && let Some(binding) = bindings
                        .iter()
                        .find(|binding| binding.owner == row_id)
                        .copied()
                {
                    let _ = self.open_context_menu_with_anchor(
                        binding,
                        ContentActionSource::Pointer,
                        Some(rect),
                    );
                }
                return Some(ContentResponse::consumed(true));
            }
            if !inside_open_popup
                && self.scope().overlay_id().is_none()
                && self.overlay_scope_id().is_none()
                && self.modal.is_none()
                && let Some((row_id, rect)) = self.find_list_trailing_hit(point)
                && let Some(binding) = bindings
                    .iter()
                    .find(|binding| binding.owner == row_id)
                    .copied()
            {
                let changed = self
                    .open_context_menu_with_anchor(
                        binding,
                        ContentActionSource::Pointer,
                        Some(rect),
                    )
                    .is_ok();
                return Some(ContentResponse::consumed(changed));
            }
        }
        if let ContentEvent::Scroll { position, .. } = event {
            let mut retired = false;
            for binding in &bindings {
                let menu = self
                    .root
                    .find_mut(binding.menu)
                    .unwrap()
                    .component_mut::<MenuContent>()
                    .unwrap();
                if menu.menu.is_open() && !menu.context_contains_popup(*position) {
                    menu.retire_context();
                    retired = true;
                }
            }
            if retired {
                self.sync_list_trailing_menu_open();
                return Some(ContentResponse::consumed(true));
            }
        }
        let (binding, anchor) = match event {
            ContentEvent::Pointer(pointer)
                if pointer.phase == PointerPhase::Down
                    && (pointer.button == Some(PointerButton::Secondary)
                        || pointer.button == Some(PointerButton::Primary)
                            && pointer.modifiers.control) =>
            {
                // Menu rows/child menus retain their existing overlay hit policy.
                if self
                    .scope()
                    .overlay_id()
                    .and_then(|id| self.root.find(id))
                    .and_then(|node| node.component::<MenuContent>())
                    .is_some_and(|menu| menu.context_contains_popup(pointer.position))
                {
                    return None;
                }
                let path = self.scope().anchor_path_at(
                    pointer.position,
                    &bindings
                        .iter()
                        .map(|binding| binding.owner)
                        .collect::<Vec<_>>(),
                )?;
                let binding = path
                    .into_iter()
                    .find_map(|id| bindings.iter().find(|binding| binding.owner == id).copied())?;
                (
                    binding,
                    Some(Rect::new(pointer.position.x, pointer.position.y, 0., 0.)),
                )
            }
            ContentEvent::KeyInput(key)
                if key.down
                    && !key.repeat
                    && !key.modifiers.command
                    && !key.modifiers.control
                    && !key.modifiers.alt
                    && (key.characters_ignoring_modifiers == "\u{f735}"
                        || key.modifiers.shift
                            && key.characters_ignoring_modifiers == "\u{f70d}") =>
            {
                let owner = self.focused?;
                if let Some(list) = self
                    .scope()
                    .find_active(owner)
                    .and_then(|node| node.component::<KeyedSelectableListContent>())
                    && let Some(row_id) = list.focused_row_id()
                    && let Some(binding) = bindings
                        .iter()
                        .find(|binding| binding.owner == row_id)
                        .copied()
                {
                    let anchor = list.trailing_action_rect_for_row(row_id);
                    (binding, anchor)
                } else {
                    let binding = bindings
                        .into_iter()
                        .find(|binding| binding.owner == owner)?;
                    (binding, None)
                }
            }
            _ => return None,
        };
        let source = if matches!(event, ContentEvent::Pointer(_)) {
            ContentActionSource::Pointer
        } else {
            ContentActionSource::Keyboard
        };
        let changed = self
            .open_context_menu_with_anchor(binding, source, anchor)
            .is_ok();
        // Rejected composing/captured requests never fall through to row selection.
        Some(ContentResponse::consumed(changed))
    }
    pub(super) fn context_menu_action_current(&self, payload: &ContentActionPayload) -> bool {
        let ContentActionPayload::MenuSelection(selection) = payload else {
            return true;
        };
        selection.context_request.is_none_or(|request| {
            self.root
                .find_active(request.binding.owner)
                .is_some_and(|owner| owner.mount == request.binding.owner_mount)
        })
    }
}

#[cfg(test)]
mod scope_context_menu_tests {
    use super::*;
    use crate::{ButtonTextAlign, ButtonTextRenderer};
    use tekes_ui_tokens::Theme;

    struct DummyText;
    impl ButtonTextRenderer for DummyText {
        fn measure(&mut self, _: &str, role: tekes_ui_tokens::proposal::TextRole, _: f32) -> Size {
            Size::new(60., role.style().line_height)
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: tekes_ui_tokens::proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            _: Rgba,
        ) {
        }
    }

    fn build_fixture() -> (
        ContentHost,
        ComponentId,
        ComponentId,
        ComponentId,
        ComponentId,
    ) {
        let bound = ComponentId(10);
        let unbound = ComponentId(11);
        let disabled = ComponentId(12);
        let menu_bound = ComponentId(20);
        let menu_disabled = ComponentId(21);
        let mut disabled_btn = Button::new("Disabled");
        disabled_btn.set_disabled(true);
        let root = Content::new(
            ComponentId(1),
            ListContent::new(
                "Root",
                vec![
                    Content::new(bound, Button::new("Bound")),
                    Content::new(unbound, Button::new("Unbound")),
                    Content::new(disabled, disabled_btn),
                    Content::new(
                        menu_bound,
                        MenuContent::context_menu(
                            "BoundMenu",
                            vec![MenuEntry::item("a", "Action")],
                        )
                        .unwrap(),
                    ),
                    Content::new(
                        menu_disabled,
                        MenuContent::context_menu(
                            "DisabledMenu",
                            vec![MenuEntry::item("b", "Action")],
                        )
                        .unwrap(),
                    ),
                ],
            ),
        );
        let mut host = ContentHost::new(root).unwrap();
        host.bind_context_menu(bound, menu_bound).unwrap();
        let _ = host.bind_context_menu(disabled, menu_disabled);
        let frame = Rect::new(0., 0., 400., 300.);
        host.render(
            &mut Scene::new(),
            &mut DummyText,
            frame,
            frame,
            Theme::LIGHT.into(),
        )
        .unwrap();
        (host, bound, unbound, disabled, menu_bound)
    }

    #[test]
    fn semantic_scope_can_show_context_menu_matches_host() {
        let (mut host, bound, unbound, disabled, menu_bound) = build_fixture();
        {
            let scope = host.semantic_scope();
            for id in [bound, unbound, disabled, menu_bound, ComponentId(999)] {
                assert_eq!(
                    scope.can_show_context_menu(id),
                    host.can_show_context_menu(id)
                );
            }
            assert!(scope.can_show_context_menu(bound));
            assert!(!scope.can_show_context_menu(unbound));
            assert!(!scope.can_show_context_menu(disabled));
        }

        // Open the context menu (overlay barrier active)
        let binding = host.context_menu_binding(bound).unwrap();
        let _ = host.request_context_menu(binding, ContentActionSource::Keyboard);
        {
            let scope = host.semantic_scope();
            for id in [bound, unbound, disabled] {
                assert_eq!(
                    scope.can_show_context_menu(id),
                    host.can_show_context_menu(id)
                );
            }
        }
        host.cancel();

        // Inactive window barrier
        host.set_window_active(false);
        let scope = host.semantic_scope();
        assert!(!scope.can_show_context_menu(bound));
        assert_eq!(
            scope.can_show_context_menu(bound),
            host.can_show_context_menu(bound)
        );
    }
}

#[cfg(test)]
mod read_only_menu_tests {
    use super::*;
    use crate::{ButtonTextAlign, ButtonTextRenderer, ControlMotionContext};
    use std::time::Duration;
    use tekes_ui_tokens::Theme;

    struct MotionText {
        millis: u64,
    }
    impl ButtonTextRenderer for MotionText {
        fn motion_context(&self) -> Option<ControlMotionContext> {
            Some(ControlMotionContext {
                now: Duration::from_millis(self.millis),
                reduced_motion: true,
            })
        }
        fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
            Size::new(
                (value.chars().count() as f32 * 8.).min(width),
                role.style().line_height,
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

    fn render(host: &mut ContentHost, text: &mut MotionText) {
        let frame = Rect::new(0., 0., 480., 320.);
        host.render(&mut Scene::new(), text, frame, frame, Theme::LIGHT.into())
            .unwrap();
    }

    fn find_part(host: &ContentHost, menu_id: ComponentId, name: &str) -> SemanticPart {
        host.semantics()
            .into_iter()
            .find(|node| node.id == menu_id)
            .unwrap()
            .parts
            .into_iter()
            .find(|part| part.semantics.name == name)
            .unwrap()
    }

    #[test]
    fn read_only_menu_keeps_readable_checked_rows_and_blocks_selection_and_highlight() {
        let menu_id = ComponentId(8801);
        let mut menu = MenuContent::new("Mode", Vec::new()).with_read_only(true);
        menu.set_trigger_help(Some("Current mode".into()));
        menu.set_entries(vec![
            MenuEntry::Item {
                value: "current".into(),
                label: "Current".into(),
                checked: Some(true),
                disabled: false,
            },
            MenuEntry::Item {
                value: "other".into(),
                label: "Other".into(),
                checked: Some(false),
                disabled: false,
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                value: "locked".into(),
                label: "Locked".into(),
                checked: None,
                disabled: true,
            },
        ])
        .unwrap();
        let mut host = ContentHost::new(Content::new(menu_id, menu)).unwrap();
        host.set_action_events(true);
        let mut text = MotionText { millis: 0 };
        render(&mut host, &mut text);

        // Trigger stays interactive and expandable.
        let trigger = host.get(menu_id).unwrap().frame().center();
        host.event(&ContentEvent::PointerDown(trigger));
        host.event(&ContentEvent::PointerUp(trigger));
        render(&mut host, &mut text);
        assert!(
            host.get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        let checked_part = find_part(&host, menu_id, "Current");
        let other_part = find_part(&host, menu_id, "Other");
        let disabled_part = find_part(&host, menu_id, "Locked");
        assert!(checked_part.semantics.selected);
        assert_eq!(checked_part.semantics.value.as_deref(), Some("on"));
        assert!(!checked_part.semantics.disabled);
        assert!(!checked_part.focused);
        assert!(!other_part.semantics.disabled);
        assert!(!other_part.focused);
        assert!(disabled_part.semantics.disabled);
        assert!(!disabled_part.focused);

        let states = host
            .get(menu_id)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .menu
            .row_button_states();
        assert!(!states[0].disabled);
        assert!(!states[1].disabled);
        assert!(states[3].disabled);
        for state in &states {
            assert!(!state.hovered && !state.pressed && !state.focused && !state.focus_visible);
            assert!(!state.selected);
        }

        // Pointer hover/click, keyboard navigation/activation, and AX actions cannot highlight or dispatch.
        host.event(&ContentEvent::PointerMove(other_part.frame.center()));
        host.event(&ContentEvent::PointerDown(other_part.frame.center()));
        host.event(&ContentEvent::PointerUp(other_part.frame.center()));
        for key in [
            ControlKey::Down,
            ControlKey::Up,
            ControlKey::Home,
            ControlKey::End,
            ControlKey::Enter,
            ControlKey::Space,
        ] {
            host.event(&ContentEvent::Key { key, down: true });
            host.event(&ContentEvent::Key { key, down: false });
        }
        assert!(
            !host
                .accessibility_action(menu_id, Some(other_part.index), AccessibilityAction::Focus)
                .consumed
        );
        assert!(
            !host
                .accessibility_action(menu_id, Some(other_part.index), AccessibilityAction::Press)
                .consumed
        );
        render(&mut host, &mut text);
        assert!(host.drain_action_records().is_empty());
        let menu = host
            .get(menu_id)
            .unwrap()
            .component::<MenuContent>()
            .unwrap();
        assert!(menu.is_open());
        assert_eq!(menu.selected(), None);
        assert!(menu.action_payload(ContentActionKind::Activate).is_none());
        for state in menu.menu.row_button_states() {
            assert!(!state.hovered && !state.pressed && !state.focused && !state.focus_visible);
            assert!(!state.selected);
        }

        // Outside click closes cleanly.
        host.event(&ContentEvent::PointerDown(Point::new(470., 310.)));
        assert!(
            !host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        // Re-open and Escape closes cleanly.
        host.event(&ContentEvent::PointerDown(trigger));
        host.event(&ContentEvent::PointerUp(trigger));
        render(&mut host, &mut text);
        assert!(
            host.get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );
        host.event(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        });
        assert!(
            !host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );
    }

    #[test]
    fn read_only_submenu_blocks_selection_while_parent_remains_editable() {
        let menu_id = ComponentId(8802);
        let mut menu = MenuContent::new("More", Vec::new());
        menu.set_entries(vec![
            MenuEntry::item("edit", "Edit Item"),
            MenuEntry::submenu(
                "ro",
                "Details",
                vec![
                    MenuEntry::Item {
                        value: "current".into(),
                        label: "Current Value".into(),
                        checked: Some(true),
                        disabled: false,
                    },
                    MenuEntry::Item {
                        value: "other".into(),
                        label: "Other Value".into(),
                        checked: Some(false),
                        disabled: false,
                    },
                ],
            ),
        ])
        .unwrap();
        menu.set_submenu_read_only(["ro"], true);
        let mut host = ContentHost::new(Content::new(menu_id, menu)).unwrap();
        host.set_action_events(true);
        let mut text = MotionText { millis: 0 };
        render(&mut host, &mut text);

        assert!(
            host.accessibility_action(menu_id, None, AccessibilityAction::Press)
                .consumed
        );
        render(&mut host, &mut text);
        let sub = find_part(&host, menu_id, "Details");
        assert!(
            host.accessibility_action(menu_id, Some(sub.index), AccessibilityAction::Press)
                .consumed
        );
        render(&mut host, &mut text);

        let current = find_part(&host, menu_id, "Current Value");
        let other = find_part(&host, menu_id, "Other Value");
        assert!(current.semantics.selected);
        assert!(!current.semantics.disabled);
        assert!(!current.focused);
        assert!(!other.semantics.disabled);
        assert!(!other.focused);

        host.event(&ContentEvent::PointerMove(other.frame.center()));
        host.event(&ContentEvent::PointerDown(other.frame.center()));
        host.event(&ContentEvent::PointerUp(other.frame.center()));
        for key in [ControlKey::Down, ControlKey::Enter, ControlKey::Space] {
            host.event(&ContentEvent::Key { key, down: true });
            host.event(&ContentEvent::Key { key, down: false });
        }
        assert!(
            !host
                .accessibility_action(menu_id, Some(other.index), AccessibilityAction::Focus)
                .consumed
        );
        assert!(
            !host
                .accessibility_action(menu_id, Some(other.index), AccessibilityAction::Press)
                .consumed
        );
        assert!(host.drain_action_records().is_empty());

        // Left arrow closes only the read-only submenu and returns focus to parent.
        host.event(&ContentEvent::Key {
            key: ControlKey::Left,
            down: true,
        });
        render(&mut host, &mut text);
        assert!(
            host.get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );
        let edit = find_part(&host, menu_id, "Edit Item");
        assert!(
            host.accessibility_action(menu_id, Some(edit.index), AccessibilityAction::Press)
                .activated
        );
        assert_eq!(host.drain_action_records().len(), 1);

        // Escape dismisses when the read-only submenu is open.
        assert!(
            host.accessibility_action(menu_id, None, AccessibilityAction::Press)
                .consumed
        );
        render(&mut host, &mut text);
        let sub = find_part(&host, menu_id, "Details");
        assert!(
            host.accessibility_action(menu_id, Some(sub.index), AccessibilityAction::Press)
                .consumed
        );
        render(&mut host, &mut text);
        host.event(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        });
        assert!(
            !host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );
    }

    struct RecordingIcons {
        calls: Vec<(String, f32, f32, Rgba)>,
    }
    impl crate::layout_view::IconRenderer for RecordingIcons {
        fn prepare_icon(
            &mut self,
            name: &str,
            size: f32,
            backing_scale: f32,
            tint: Rgba,
        ) -> Result<IconImage, IconRenderError> {
            self.calls
                .push((name.to_owned(), size, backing_scale, tint));
            Ok(IconImage::new(
                tekes_ui_scene::ImageId(92),
                std::rc::Rc::new(()),
            ))
        }
        fn draw_icon(&mut self, _: &mut Scene, name: &str, frame: Rect, tint: Rgba) {
            self.calls
                .push((name.to_owned(), frame.size.width, 1.0, tint));
        }
    }

    struct RecordingText {
        locale: &'static str,
        draws: Vec<(String, proposal::TextRole, Rect, Rgba)>,
        icons: RecordingIcons,
    }
    impl RecordingText {
        fn new(locale: &'static str) -> Self {
            Self {
                locale,
                draws: Vec::new(),
                icons: RecordingIcons { calls: Vec::new() },
            }
        }
        fn clear(&mut self) {
            self.draws.clear();
            self.icons.calls.clear();
        }
    }
    impl ButtonTextRenderer for RecordingText {
        fn icon_renderer(&mut self) -> Option<&mut dyn crate::layout_view::IconRenderer> {
            Some(&mut self.icons)
        }
        fn motion_context(&self) -> Option<ControlMotionContext> {
            Some(ControlMotionContext {
                now: Duration::from_millis(0),
                reduced_motion: true,
            })
        }
        fn ui_locale(&self) -> Option<&str> {
            Some(self.locale)
        }
        fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
            Size::new(
                (value.chars().count() as f32 * 8.0).min(width),
                role.style().line_height,
            )
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            value: &str,
            role: proposal::TextRole,
            rect: Rect,
            _: ButtonTextAlign,
            ink: Rgba,
        ) {
            self.draws.push((value.to_owned(), role, rect, ink));
        }
    }

    #[test]
    fn read_only_menu_header_and_row_inks_follow_ui_locale_and_theme_without_changing_trigger_or_ax()
     {
        for (theme, locale, expected_hint, entries) in [
            (
                Theme::LIGHT,
                "en_US.UTF-8",
                "Read Only",
                vec![
                    MenuEntry::Item {
                        value: "current".into(),
                        label: "当前".into(),
                        checked: Some(true),
                        disabled: false,
                    },
                    MenuEntry::Item {
                        value: "other".into(),
                        label: "其他".into(),
                        checked: Some(false),
                        disabled: false,
                    },
                    MenuEntry::Separator,
                    MenuEntry::Item {
                        value: "disabled".into(),
                        label: "禁用".into(),
                        checked: None,
                        disabled: true,
                    },
                ],
            ),
            (
                Theme::DARK,
                "zh_CN.UTF-8",
                "只读",
                vec![
                    MenuEntry::Item {
                        value: "current".into(),
                        label: "Current".into(),
                        checked: Some(true),
                        disabled: false,
                    },
                    MenuEntry::Item {
                        value: "other".into(),
                        label: "Other".into(),
                        checked: Some(false),
                        disabled: false,
                    },
                    MenuEntry::Separator,
                    MenuEntry::Item {
                        value: "disabled".into(),
                        label: "Disabled".into(),
                        checked: None,
                        disabled: true,
                    },
                ],
            ),
        ] {
            let palette = Palette::from(theme);
            let primary_ink = tekes_ui_tokens::surface_palette::resolve_surface(
                palette,
                "popover",
                "action-quiet",
                "rest",
            )
            .unwrap()
            .text;
            let secondary_ink = tekes_ui_tokens::surface_palette::resolve_surface(
                palette,
                "popover",
                "data-category-label",
                "rest",
            )
            .unwrap()
            .text;
            let disabled_ink = tekes_ui_tokens::surface_palette::resolve_surface(
                palette,
                "popover",
                "action-quiet",
                "disabled",
            )
            .unwrap()
            .text;
            assert_ne!(primary_ink, secondary_ink);
            assert_ne!(secondary_ink, disabled_ink);

            let checked_label = match &entries[0] {
                MenuEntry::Item { label, .. } => label.clone(),
                _ => unreachable!(),
            };
            let unchecked_label = match &entries[1] {
                MenuEntry::Item { label, .. } => label.clone(),
                _ => unreachable!(),
            };
            let disabled_label = match &entries[3] {
                MenuEntry::Item { label, .. } => label.clone(),
                _ => unreachable!(),
            };

            let mut editable = MenuContent::new("Mode", Vec::new());
            editable.set_entries(entries.clone()).unwrap();
            let mut read_only = MenuContent::new("Mode", Vec::new()).read_only(true);
            read_only.set_entries(entries).unwrap();

            let mut text = RecordingText::new(locale);
            let edit_measure = editable.measure(&mut text, Size::new(400.0, 200.0));
            let ro_measure = read_only.measure(&mut text, Size::new(400.0, 200.0));
            assert_eq!(ro_measure, edit_measure);

            let frame = Rect::new(0.0, 0.0, 480.0, 320.0);
            let mut edit_host =
                ContentHost::new(Content::new(ComponentId(8811), editable)).unwrap();
            let mut ro_host = ContentHost::new(Content::new(ComponentId(8812), read_only)).unwrap();
            edit_host
                .render(&mut Scene::new(), &mut text, frame, frame, palette)
                .unwrap();
            ro_host
                .render(&mut Scene::new(), &mut text, frame, frame, palette)
                .unwrap();
            assert_eq!(
                ro_host.get(ComponentId(8812)).unwrap().frame(),
                edit_host.get(ComponentId(8811)).unwrap().frame()
            );
            assert!(text.icons.calls.is_empty());

            assert!(
                edit_host
                    .accessibility_action(ComponentId(8811), None, AccessibilityAction::Press)
                    .consumed
            );
            assert!(
                ro_host
                    .accessibility_action(ComponentId(8812), None, AccessibilityAction::Press)
                    .consumed
            );
            text.clear();
            edit_host
                .render(&mut Scene::new(), &mut text, frame, frame, palette)
                .unwrap();
            assert!(text.icons.calls.is_empty());
            assert!(
                !text
                    .draws
                    .iter()
                    .any(|(label, _, _, _)| label == expected_hint)
            );
            let edit_parts = edit_host
                .semantics()
                .into_iter()
                .find(|node| node.id == ComponentId(8811))
                .unwrap()
                .parts;

            text.clear();
            ro_host
                .render(&mut Scene::new(), &mut text, frame, frame, palette)
                .unwrap();
            let ro_parts = ro_host
                .semantics()
                .into_iter()
                .find(|node| node.id == ComponentId(8812))
                .unwrap()
                .parts;
            assert_eq!(ro_parts.len(), edit_parts.len());
            assert!(!ro_parts.iter().any(|p| p.semantics.name == expected_hint));
            for (ro_p, edit_p) in ro_parts.iter().zip(&edit_parts) {
                assert_eq!(ro_p.semantics.name, edit_p.semantics.name);
                assert_eq!(ro_p.semantics.role, edit_p.semantics.role);
                assert_eq!(ro_p.semantics.selected, edit_p.semantics.selected);
                assert_eq!(ro_p.semantics.value, edit_p.semantics.value);
                assert_eq!(ro_p.semantics.disabled, edit_p.semantics.disabled);
            }

            assert_eq!(text.icons.calls.len(), 1);
            assert_eq!(text.icons.calls[0].0, "tekes-lock-fill");
            assert_eq!(text.icons.calls[0].3, secondary_ink);
            let hint_draw = text
                .draws
                .iter()
                .find(|(label, _, _, _)| label == expected_hint)
                .unwrap();
            assert_eq!(hint_draw.1, proposal::TextRole::UiCaption);
            assert_eq!(hint_draw.3, secondary_ink);

            let checked_draw = text
                .draws
                .iter()
                .find(|(label, _, _, _)| label == &checked_label)
                .unwrap();
            let check_mark = text
                .draws
                .iter()
                .find(|(label, _, _, _)| label == "✓")
                .unwrap();
            let unchecked_draw = text
                .draws
                .iter()
                .find(|(label, _, _, _)| label == &unchecked_label)
                .unwrap();
            let disabled_draw = text
                .draws
                .iter()
                .find(|(label, _, _, _)| label == &disabled_label)
                .unwrap();
            assert_eq!(checked_draw.3, primary_ink);
            assert_eq!(check_mark.3, primary_ink);
            assert_eq!(unchecked_draw.3, secondary_ink);
            assert_eq!(disabled_draw.3, disabled_ink);
            assert!(hint_draw.2.max_y() <= checked_draw.2.min_y());
        }
    }

    #[test]
    fn mixed_menu_applies_read_only_header_and_secondary_ink_only_to_read_only_submenu() {
        let palette = Palette::from(Theme::LIGHT);
        let primary_ink = tekes_ui_tokens::surface_palette::resolve_surface(
            palette,
            "popover",
            "action-quiet",
            "rest",
        )
        .unwrap()
        .text;
        let secondary_ink = tekes_ui_tokens::surface_palette::resolve_surface(
            palette,
            "popover",
            "data-category-label",
            "rest",
        )
        .unwrap()
        .text;
        let menu_id = ComponentId(8813);
        let mut menu = MenuContent::new("More", Vec::new());
        menu.set_entries(vec![
            MenuEntry::item("edit", "Edit Item"),
            MenuEntry::submenu(
                "rw_sub",
                "Writable Group",
                vec![MenuEntry::item("rw_leaf", "Writable Leaf")],
            ),
            MenuEntry::submenu(
                "ro",
                "Read Only Group",
                vec![
                    MenuEntry::Item {
                        value: "current".into(),
                        label: "Current Value".into(),
                        checked: Some(true),
                        disabled: false,
                    },
                    MenuEntry::Item {
                        value: "other".into(),
                        label: "Other Value".into(),
                        checked: Some(false),
                        disabled: false,
                    },
                ],
            ),
        ])
        .unwrap();
        menu.set_submenu_read_only(["ro"], true);

        let mut host = ContentHost::new(Content::new(menu_id, menu)).unwrap();
        let mut text = RecordingText::new("en_US.UTF-8");
        let frame = Rect::new(0.0, 0.0, 480.0, 320.0);
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();

        // Open root menu: no lock header, editable sibling stays primary.
        assert!(
            host.accessibility_action(menu_id, None, AccessibilityAction::Press)
                .consumed
        );
        text.clear();
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        {
            let component = host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap();
            assert!(component.menu.rendered_header_frame().is_none());
        }
        assert!(text.icons.calls.is_empty());
        assert!(
            text.draws
                .iter()
                .any(|(label, _, _, ink)| label == "Edit Item" && *ink == primary_ink)
        );

        // Open editable sibling submenu: still no lock header, leaf stays primary.
        let rw_sub = find_part(&host, menu_id, "Writable Group");
        assert!(
            host.accessibility_action(menu_id, Some(rw_sub.index), AccessibilityAction::Press)
                .consumed
        );
        text.clear();
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        {
            let component = host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap();
            assert!(component.menu.rendered_header_frame().is_none());
            assert!(
                component.menu.content_state.as_ref().unwrap().panels[0]
                    .view
                    .rendered_header_frame()
                    .is_none()
            );
        }
        assert!(text.icons.calls.is_empty());
        assert!(
            text.draws
                .iter()
                .any(|(label, _, _, ink)| label == "Writable Leaf" && *ink == primary_ink)
        );

        // Open read-only submenu: only the read-only panel gets the lock header and secondary unchecked row.
        let ro_sub = find_part(&host, menu_id, "Read Only Group");
        assert!(
            host.accessibility_action(menu_id, Some(ro_sub.index), AccessibilityAction::Press)
                .consumed
        );
        text.clear();
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        {
            let component = host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap();
            assert!(component.menu.rendered_header_frame().is_none());
            assert!(
                component.menu.content_state.as_ref().unwrap().panels[0]
                    .view
                    .rendered_header_frame()
                    .is_some()
            );
        }
        assert_eq!(text.icons.calls.len(), 1);
        assert_eq!(text.icons.calls[0].0, "tekes-lock-fill");
        assert_eq!(text.icons.calls[0].3, secondary_ink);
        assert!(
            text.draws
                .iter()
                .any(|(label, _, _, ink)| label == "Edit Item" && *ink == primary_ink)
        );
        assert!(
            text.draws
                .iter()
                .any(|(label, role, _, ink)| label == "Read Only"
                    && *role == proposal::TextRole::UiCaption
                    && *ink == secondary_ink)
        );
        assert!(
            text.draws
                .iter()
                .any(|(label, _, _, ink)| label == "Current Value" && *ink == primary_ink)
        );
        assert!(
            text.draws
                .iter()
                .any(|(label, _, _, ink)| label == "✓" && *ink == primary_ink)
        );
        assert!(
            text.draws
                .iter()
                .any(|(label, _, _, ink)| label == "Other Value" && *ink == secondary_ink)
        );
    }
}

#[cfg(test)]
mod deep_submenu_tests {
    use super::*;
    use crate::{ButtonTextAlign, ButtonTextRenderer};
    use tekes_ui_tokens::Theme;

    struct StaticText;
    impl ButtonTextRenderer for StaticText {
        fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
            Size::new(
                (value.chars().count() as f32 * 8.0).min(width),
                role.style().line_height,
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

    fn build_four_level_entries() -> Vec<MenuEntry> {
        let mut entries = vec![MenuEntry::item("leaf", "Final action")];
        for level in (1..=3).rev() {
            entries = vec![
                MenuEntry::submenu(format!("l{level}"), format!("Level {level}"), entries),
                MenuEntry::item("other", "Other"),
            ];
        }
        entries
    }

    fn render_at(host: &mut ContentHost, trigger: Rect, viewport: Rect) {
        host.render(
            &mut Scene::new(),
            &mut StaticText,
            trigger,
            viewport,
            Theme::LIGHT.into(),
        )
        .unwrap();
    }

    fn menu_parts(host: &ContentHost, id: ComponentId) -> Vec<SemanticPart> {
        host.semantics()
            .into_iter()
            .find(|node| node.id == id)
            .unwrap()
            .parts
    }

    fn menu_panels(host: &ContentHost, id: ComponentId) -> Vec<Rect> {
        menu_parts(host, id)
            .into_iter()
            .filter(|part| part.semantics.role == ContentRole::Menu)
            .map(|part| part.frame)
            .collect()
    }

    fn find_part(host: &ContentHost, id: ComponentId, name: &str) -> SemanticPart {
        menu_parts(host, id)
            .into_iter()
            .find(|part| part.semantics.name == name)
            .unwrap()
    }

    #[test]
    fn deep_recursive_submenu_four_levels_preserves_cascade_direction_left_step_back_hover_and_escape()
     {
        let menu_id = ComponentId(8901);
        let viewport = Rect::new(0.0, 0.0, 1100.0, 640.0);
        let trailing_trigger = Rect::new(980.0, 12.0, 100.0, 28.0);
        let mut menu = MenuContent::new("Nested", Vec::new());
        menu.set_entries(build_four_level_entries()).unwrap();
        menu.set_popup_viewport(Some(viewport));
        let mut host = ContentHost::new(Content::new(menu_id, menu)).unwrap();
        host.set_action_events(true);
        render_at(&mut host, trailing_trigger, viewport);

        // Open 4 levels near trailing edge via Right key: cascade monotonically leftward.
        assert!(
            host.accessibility_action(menu_id, None, AccessibilityAction::Press)
                .consumed
        );
        render_at(&mut host, trailing_trigger, viewport);
        for _ in 0..3 {
            host.event(&ContentEvent::Key {
                key: ControlKey::Right,
                down: true,
            });
            host.event(&ContentEvent::Key {
                key: ControlKey::Right,
                down: false,
            });
            render_at(&mut host, trailing_trigger, viewport);
        }
        let panels = menu_panels(&host, menu_id);
        assert_eq!(panels.len(), 4);
        for panel in &panels {
            assert_eq!(panel.intersection(&viewport), Some(*panel));
        }
        for pair in panels.windows(2) {
            assert!(
                pair[1].max_x() <= pair[0].min_x(),
                "trailing cascade must continue left without overlapping ancestors: {panels:?}"
            );
        }

        // Left arrow steps back exactly one level at a time.
        for (expected_len, parent_name) in [(3, "Level 3"), (2, "Level 2"), (1, "Level 1")] {
            host.event(&ContentEvent::Key {
                key: ControlKey::Left,
                down: true,
            });
            render_at(&mut host, trailing_trigger, viewport);
            assert_eq!(menu_panels(&host, menu_id).len(), expected_len);
            assert!(find_part(&host, menu_id, parent_name).focused);
        }

        // Re-open all 4 levels and Escape dismisses the whole menu.
        for _ in 0..3 {
            host.event(&ContentEvent::Key {
                key: ControlKey::Right,
                down: true,
            });
            render_at(&mut host, trailing_trigger, viewport);
        }
        assert_eq!(menu_panels(&host, menu_id).len(), 4);
        host.event(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        });
        assert!(
            !host
                .get(menu_id)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );
        assert!(menu_parts(&host, menu_id).is_empty());

        // Hover expansion through 4 levels keeps leftward cascade and delivers full value_path.
        assert!(
            host.accessibility_action(menu_id, None, AccessibilityAction::Press)
                .consumed
        );
        render_at(&mut host, trailing_trigger, viewport);
        for label in ["Level 1", "Level 2", "Level 3"] {
            let point = find_part(&host, menu_id, label).frame.center();
            host.event(&ContentEvent::PointerMove(point));
            render_at(&mut host, trailing_trigger, viewport);
        }
        let hover_panels = menu_panels(&host, menu_id);
        assert_eq!(hover_panels.len(), 4);
        for pair in hover_panels.windows(2) {
            assert!(pair[1].max_x() <= pair[0].min_x());
        }
        let leaf = find_part(&host, menu_id, "Final action").frame.center();
        host.event(&ContentEvent::PointerDown(leaf));
        host.event(&ContentEvent::PointerUp(leaf));
        let records = host.drain_action_records();
        assert_eq!(records.len(), 1);
        match records[0].payload.as_ref() {
            Some(ContentActionPayload::MenuSelection(sel)) => {
                assert_eq!(
                    sel.value_path(),
                    Some(["l1", "l2", "l3", "leaf"].map(String::from).as_slice())
                );
            }
            other => panic!("expected MenuSelection payload, got {other:?}"),
        }

        // Leading-edge trigger cascades monotonically rightward.
        let leading_trigger = Rect::new(20.0, 12.0, 100.0, 28.0);
        render_at(&mut host, leading_trigger, viewport);
        assert!(
            host.accessibility_action(menu_id, None, AccessibilityAction::Press)
                .consumed
        );
        render_at(&mut host, leading_trigger, viewport);
        for _ in 0..3 {
            host.event(&ContentEvent::Key {
                key: ControlKey::Right,
                down: true,
            });
            render_at(&mut host, leading_trigger, viewport);
        }
        let right_panels = menu_panels(&host, menu_id);
        assert_eq!(right_panels.len(), 4);
        for pair in right_panels.windows(2) {
            assert!(
                pair[1].min_x() >= pair[0].max_x(),
                "leading cascade must continue right without overlapping ancestors: {right_panels:?}"
            );
        }

        // Tight viewport: all 4 open panels stay bounded inside viewport even when forced to flip.
        let tight = Rect::new(0.0, 0.0, 360.0, 400.0);
        let tight_trigger = Rect::new(260.0, 12.0, 80.0, 28.0);
        host.get_mut(menu_id)
            .unwrap()
            .component_mut::<MenuContent>()
            .unwrap()
            .close();
        host.get_mut(menu_id)
            .unwrap()
            .component_mut::<MenuContent>()
            .unwrap()
            .set_popup_viewport(Some(tight));
        render_at(&mut host, tight_trigger, tight);
        assert!(
            host.accessibility_action(menu_id, None, AccessibilityAction::Press)
                .consumed
        );
        render_at(&mut host, tight_trigger, tight);
        for _ in 0..3 {
            host.event(&ContentEvent::Key {
                key: ControlKey::Right,
                down: true,
            });
            render_at(&mut host, tight_trigger, tight);
        }
        let tight_panels = menu_panels(&host, menu_id);
        assert_eq!(tight_panels.len(), 4);
        for panel in &tight_panels {
            assert_eq!(panel.intersection(&tight), Some(*panel));
        }
    }
}
