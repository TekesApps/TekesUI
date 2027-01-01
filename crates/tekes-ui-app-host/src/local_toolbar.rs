//! Dynamic and menu-capable local container window toolbar declarations.
use anyhow::Result;
use std::collections::BTreeSet;
use tekes_ui_app_protocol::ToolbarItem;
use tekes_ui_controls::composition::{
    ButtonTone, ContentActionPayload, ContentActionSource, MenuEntry, MenuSelection,
};

/// Semantic foreground tone for a local toolbar button or menu trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalToolbarTone {
    #[default]
    Default,
    Secondary,
    Warning,
    Error,
}

impl From<LocalToolbarTone> for ButtonTone {
    fn from(tone: LocalToolbarTone) -> Self {
        match tone {
            LocalToolbarTone::Default => Self::Default,
            LocalToolbarTone::Secondary => Self::Secondary,
            LocalToolbarTone::Warning => Self::Warning,
            LocalToolbarTone::Error => Self::Error,
        }
    }
}

/// A button item declared by a [`crate::LocalContainer`] for the window or container toolbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalToolbarButton {
    pub id: u64,
    pub title: String,
    pub icon: Option<String>,
    pub tooltip: Option<String>,
    pub enabled: bool,
    pub selected: bool,
    pub geometry_dependent: bool,
    pub tone: LocalToolbarTone,
    pub overflow_priority: i32,
}

impl LocalToolbarButton {
    /// Construct an enabled toolbar button with no icon, tooltip, or selection state.
    pub fn new(id: u64, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            icon: None,
            tooltip: None,
            enabled: true,
            selected: false,
            geometry_dependent: false,
            tone: LocalToolbarTone::Default,
            overflow_priority: 0,
        }
    }

    /// Attach a canonical `tekes-ui-icons` template glyph name to this button.
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Attach a hover/accessibility help tooltip for this button.
    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Set whether the button can be activated.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Set whether the button is rendered in its selected/checked state.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Mark whether activation depends on the container having laid out the latest viewport.
    pub fn geometry_dependent(mut self, geometry_dependent: bool) -> Self {
        self.geometry_dependent = geometry_dependent;
        self
    }

    /// Set an optional semantic foreground tone for this button.
    pub fn tone(mut self, tone: LocalToolbarTone) -> Self {
        self.tone = tone;
        self
    }

    /// Set overflow retention priority (higher values stay visible longer; default `0`).
    pub fn overflow_priority(mut self, priority: i32) -> Self {
        self.overflow_priority = priority;
        self
    }

    pub(crate) fn to_protocol_item(&self) -> ToolbarItem {
        ToolbarItem {
            id: self.id,
            title: self.title.clone(),
            enabled: self.enabled,
            geometry_dependent: self.geometry_dependent,
        }
    }
}

impl From<ToolbarItem> for LocalToolbarButton {
    fn from(item: ToolbarItem) -> Self {
        Self {
            id: item.id,
            title: item.title,
            icon: None,
            tooltip: None,
            enabled: item.enabled,
            selected: false,
            geometry_dependent: item.geometry_dependent,
            tone: LocalToolbarTone::Default,
            overflow_priority: 0,
        }
    }
}

/// A native dropdown menu item declared by a [`crate::LocalContainer`] backed by `MenuContent`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalToolbarMenu {
    pub id: u64,
    pub title: String,
    pub icon: Option<String>,
    pub tooltip: Option<String>,
    pub enabled: bool,
    pub read_only: bool,
    pub selected: bool,
    pub dropdown_indicator: bool,
    pub entries: Vec<MenuEntry>,
    pub tone: LocalToolbarTone,
    pub overflow_priority: i32,
}

impl LocalToolbarMenu {
    /// Construct an enabled dropdown menu trigger with a trailing disclosure indicator.
    pub fn new(id: u64, title: impl Into<String>, entries: Vec<MenuEntry>) -> Self {
        Self {
            id,
            title: title.into(),
            icon: None,
            tooltip: None,
            enabled: true,
            read_only: false,
            selected: false,
            dropdown_indicator: true,
            entries,
            tone: LocalToolbarTone::Default,
            overflow_priority: 0,
        }
    }

    /// Attach a canonical `tekes-ui-icons` template glyph name to the trigger button.
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Attach a hover/accessibility help tooltip for the trigger button.
    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Set whether the menu trigger button is interactive.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Show menu entries for read-only inspection while keeping the trigger expandable.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// Set whether the menu trigger button shows its selected chrome.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Show or hide the trailing chevron indicator alongside the title, with or without a leading icon.
    /// Useful for locked-identity menus where the trigger remains readable without a chevron.
    pub fn dropdown_indicator(mut self, dropdown_indicator: bool) -> Self {
        self.dropdown_indicator = dropdown_indicator;
        self
    }

    /// Replace the menu's declared `MenuEntry` tree.
    pub fn entries(mut self, entries: Vec<MenuEntry>) -> Self {
        self.entries = entries;
        self
    }

    /// Set an optional semantic foreground tone for the trigger button.
    pub fn tone(mut self, tone: LocalToolbarTone) -> Self {
        self.tone = tone;
        self
    }

    /// Set overflow retention priority (higher values stay visible longer; default `0`).
    pub fn overflow_priority(mut self, priority: i32) -> Self {
        self.overflow_priority = priority;
        self
    }
}

/// Narrow-width overflow policy for a [`LocalToolbarGroup`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalToolbarGroupOverflow {
    /// Fold the entire group atomically into the column overflow menu when it does not fit.
    #[default]
    Together,
    /// Keep a fitting prefix in the toolbar and move the remaining segments to overflow.
    Split,
}

/// Logical toolbar group of related [`LocalToolbarItem`] buttons and menus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalToolbarGroup {
    pub id: u64,
    pub items: Vec<LocalToolbarItem>,
    pub divided: bool,
    /// Use standard toolbar spacing and individual unframed controls.
    pub plain: bool,
    pub label: Option<String>,
    pub tooltip: Option<String>,
    pub overflow: LocalToolbarGroupOverflow,
    pub overflow_priority: i32,
    /// Member ID groups that must enter and exit overflow together under [`LocalToolbarGroupOverflow::Split`].
    pub overflow_clusters: Vec<Vec<u64>>,
}

impl LocalToolbarGroup {
    /// Construct a divided capsule toolbar group whose members overflow together by default.
    pub fn new(id: u64, items: Vec<LocalToolbarItem>) -> Self {
        Self {
            id,
            items,
            divided: true,
            plain: false,
            label: None,
            tooltip: None,
            overflow: LocalToolbarGroupOverflow::Together,
            overflow_priority: 0,
            overflow_clusters: Vec::new(),
        }
    }

    /// Preserve group order and overflow behavior without a capsule or dividers.
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }

    pub(crate) fn chrome(&self) -> tekes_ui_controls::composition::ToolbarGroupChrome {
        use tekes_ui_controls::composition::ToolbarGroupChrome;
        if self.plain {
            ToolbarGroupChrome::Plain
        } else {
            ToolbarGroupChrome::Capsule {
                divided: self.divided,
            }
        }
    }

    /// Control whether 1px dividers are painted between adjacent segments (`true` by default).
    pub fn divided(mut self, divided: bool) -> Self {
        self.divided = divided;
        self
    }

    /// Set the accessible group label and overflow submenu title.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        let label = label.into();
        self.label = (!label.trim().is_empty()).then_some(label);
        self
    }

    /// Set an optional descriptive tooltip for the group.
    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        let tooltip = tooltip.into();
        self.tooltip = (!tooltip.trim().is_empty()).then_some(tooltip);
        self
    }

    /// Configure how the group participates in narrow-toolbar overflow.
    pub fn overflow(mut self, overflow: LocalToolbarGroupOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Set overflow retention priority (higher values stay visible longer; default `0`).
    pub fn overflow_priority(mut self, priority: i32) -> Self {
        self.overflow_priority = priority;
        self
    }

    /// Keep a set of member IDs together across [`LocalToolbarGroupOverflow::Split`] boundaries.
    pub fn overflow_cluster(mut self, ids: impl IntoIterator<Item = u64>) -> Self {
        let cluster: Vec<u64> = ids.into_iter().filter(|&id| id != 0).collect();
        if cluster.len() > 1 {
            self.overflow_clusters.push(cluster);
        }
        self
    }

    pub(crate) fn allows_split_at(&self, keep: usize) -> bool {
        if keep == 0 || keep >= self.items.len() {
            return true;
        }
        let (left, right) = self.items.split_at(keep);
        !self.overflow_clusters.iter().any(|cluster| {
            let has_left = left.iter().any(|item| cluster.contains(&item.id()));
            let has_right = right.iter().any(|item| cluster.contains(&item.id()));
            has_left && has_right
        })
    }
}

fn normalize_progress_fraction(fraction: f32) -> f32 {
    if !fraction.is_finite() {
        return 0.0;
    }
    let clamped = fraction.clamp(0.0, 1.0);
    if clamped == 0.0 { 0.0 } else { clamped }
}

/// A passive, read-only circular progress indicator declared by a [`crate::LocalContainer`].
#[derive(Clone, Debug)]
pub struct LocalToolbarProgressRing {
    pub id: u64,
    fraction: f32,
    pub tooltip: Option<String>,
    pub overflow_priority: i32,
}

impl PartialEq for LocalToolbarProgressRing {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.fraction.to_bits() == other.fraction.to_bits()
            && self.tooltip == other.tooltip
            && self.overflow_priority == other.overflow_priority
    }
}

impl Eq for LocalToolbarProgressRing {}

impl LocalToolbarProgressRing {
    /// Construct a read-only toolbar progress ring with `fraction` normalized to `0..=1`.
    pub fn new(id: u64, fraction: f32, tooltip: impl Into<String>) -> Self {
        let tooltip = tooltip.into();
        Self {
            id,
            fraction: normalize_progress_fraction(fraction),
            tooltip: (!tooltip.trim().is_empty()).then_some(tooltip),
            overflow_priority: 0,
        }
    }

    /// Return the normalized progress fraction in `0..=1`.
    pub fn fraction(&self) -> f32 {
        self.fraction
    }

    /// Return the rounded display percentage in `0..=100`.
    pub fn percent(&self) -> u32 {
        (self.fraction * 100.0).round().clamp(0.0, 100.0) as u32
    }

    /// Set overflow retention priority (higher values stay visible longer; default `0`).
    pub fn overflow_priority(mut self, priority: i32) -> Self {
        self.overflow_priority = priority;
        self
    }
}

/// A button, dropdown menu, grouped capsule, or read-only progress ring contributed by a [`crate::LocalContainer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalToolbarItem {
    Button(LocalToolbarButton),
    Menu(LocalToolbarMenu),
    Group(LocalToolbarGroup),
    ProgressRing(LocalToolbarProgressRing),
}

impl LocalToolbarItem {
    /// Shorthand for constructing a [`LocalToolbarItem::Button`].
    pub fn button(id: u64, title: impl Into<String>) -> Self {
        Self::Button(LocalToolbarButton::new(id, title))
    }

    /// Shorthand for constructing a [`LocalToolbarItem::Menu`].
    pub fn menu(id: u64, title: impl Into<String>, entries: Vec<MenuEntry>) -> Self {
        Self::Menu(LocalToolbarMenu::new(id, title, entries))
    }

    /// Shorthand for constructing a [`LocalToolbarItem::Group`].
    pub fn group(id: u64, items: Vec<LocalToolbarItem>) -> Self {
        Self::Group(LocalToolbarGroup::new(id, items))
    }

    /// Shorthand for constructing a read-only [`LocalToolbarItem::ProgressRing`].
    pub fn progress_ring(id: u64, fraction: f32, tooltip: impl Into<String>) -> Self {
        Self::ProgressRing(LocalToolbarProgressRing::new(id, fraction, tooltip))
    }

    /// Return the stable item identifier within the owning container.
    pub fn id(&self) -> u64 {
        match self {
            Self::Button(button) => button.id,
            Self::Menu(menu) => menu.id,
            Self::Group(group) => group.id,
            Self::ProgressRing(ring) => ring.id,
        }
    }

    /// Return the trigger, group, or progress ring tooltip title.
    pub fn title(&self) -> &str {
        match self {
            Self::Button(button) => &button.title,
            Self::Menu(menu) => &menu.title,
            Self::Group(group) => group
                .label
                .as_deref()
                .or(group.tooltip.as_deref())
                .unwrap_or(""),
            Self::ProgressRing(ring) => ring.tooltip.as_deref().unwrap_or(""),
        }
    }

    /// Return whether this item is enabled.
    pub fn enabled(&self) -> bool {
        match self {
            Self::Button(button) => button.enabled,
            Self::Menu(menu) => menu.enabled,
            Self::Group(group) => group.items.iter().any(Self::enabled),
            Self::ProgressRing(_) => false,
        }
    }

    /// Return the overflow retention priority (higher values stay visible longer; default `0`).
    pub fn overflow_priority(&self) -> i32 {
        match self {
            Self::Button(button) => button.overflow_priority,
            Self::Menu(menu) => menu.overflow_priority,
            Self::Group(group) => group.overflow_priority,
            Self::ProgressRing(ring) => ring.overflow_priority,
        }
    }
}

impl From<ToolbarItem> for LocalToolbarItem {
    fn from(item: ToolbarItem) -> Self {
        Self::Button(item.into())
    }
}

impl From<LocalToolbarButton> for LocalToolbarItem {
    fn from(button: LocalToolbarButton) -> Self {
        Self::Button(button)
    }
}

impl From<LocalToolbarMenu> for LocalToolbarItem {
    fn from(menu: LocalToolbarMenu) -> Self {
        Self::Menu(menu)
    }
}

impl From<LocalToolbarGroup> for LocalToolbarItem {
    fn from(group: LocalToolbarGroup) -> Self {
        Self::Group(group)
    }
}

impl From<LocalToolbarProgressRing> for LocalToolbarItem {
    fn from(ring: LocalToolbarProgressRing) -> Self {
        Self::ProgressRing(ring)
    }
}

/// Owned toolbar activation record delivered back to the originating [`crate::LocalContainer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalToolbarAction {
    pub id: u64,
    pub source: ContentActionSource,
    pub payload: Option<ContentActionPayload>,
}

impl LocalToolbarAction {
    /// Return the [`MenuSelection`] payload if this action came from a toolbar menu.
    pub fn menu_selection(&self) -> Option<&MenuSelection> {
        match self.payload.as_ref()? {
            ContentActionPayload::MenuSelection(selection) => Some(selection),
            _ => None,
        }
    }

    /// Return the full selected value path (including any parent submenu values).
    pub fn menu_value_path(&self) -> Option<&[String]> {
        self.menu_selection()?.value_path()
    }

    /// Return the leaf selected value for a menu selection.
    pub fn menu_value(&self) -> Option<&str> {
        self.menu_value_path()?.last().map(String::as_str)
    }
}

pub(crate) fn validate_unique_ids(container_id: &str, items: &[LocalToolbarItem]) -> Result<()> {
    let mut ids = BTreeSet::new();
    for item in items {
        let id = item.id();
        anyhow::ensure!(
            id != 0,
            "invalid toolbar item id 0 for container {container_id}"
        );
        anyhow::ensure!(
            ids.insert(id),
            "duplicate toolbar item id {id} for container {container_id}"
        );
        if let LocalToolbarItem::Group(group) = item {
            for member in &group.items {
                anyhow::ensure!(
                    !matches!(member, LocalToolbarItem::Group(_)),
                    "nested toolbar group {} inside group {id} is not allowed for container {container_id}",
                    member.id()
                );
                let member_id = member.id();
                anyhow::ensure!(
                    member_id != 0,
                    "invalid toolbar item id 0 in group {id} for container {container_id}"
                );
                anyhow::ensure!(
                    ids.insert(member_id),
                    "duplicate toolbar item id {member_id} for container {container_id}"
                );
            }
        }
    }
    Ok(())
}

pub(crate) fn find_member(items: &[LocalToolbarItem], id: u64) -> Option<&LocalToolbarItem> {
    for item in items {
        match item {
            LocalToolbarItem::Button(b) if b.id == id => return Some(item),
            LocalToolbarItem::Menu(m) if m.id == id => return Some(item),
            LocalToolbarItem::ProgressRing(r) if r.id == id => return Some(item),
            LocalToolbarItem::Group(group) => {
                for member in &group.items {
                    match member {
                        LocalToolbarItem::Button(b) if b.id == id => return Some(member),
                        LocalToolbarItem::Menu(m) if m.id == id => return Some(member),
                        LocalToolbarItem::ProgressRing(r) if r.id == id => return Some(member),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn collect_protocol_buttons(items: &[LocalToolbarItem]) -> Vec<ToolbarItem> {
    let mut out = Vec::new();
    for item in items {
        match item {
            LocalToolbarItem::Button(button) => out.push(button.to_protocol_item()),
            LocalToolbarItem::Menu(_) | LocalToolbarItem::ProgressRing(_) => {}
            LocalToolbarItem::Group(group) => {
                for member in &group.items {
                    if let LocalToolbarItem::Button(button) = member {
                        out.push(button.to_protocol_item());
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn entry_enabled(entries: &[MenuEntry], value_path: &[String]) -> bool {
    let Some((head, tail)) = value_path.split_first() else {
        return false;
    };
    for entry in entries {
        match entry {
            MenuEntry::Item {
                value, disabled, ..
            } if tail.is_empty() && value == head => {
                return !*disabled;
            }
            MenuEntry::Submenu {
                value,
                disabled,
                entries: children,
                ..
            } if !tail.is_empty() && value == head => {
                return !*disabled && entry_enabled(children, tail);
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_defaults_builders_and_tones() {
        let group = LocalToolbarGroup::new(
            10,
            vec![
                LocalToolbarItem::menu(101, "", vec![MenuEntry::item("a", "A")]),
                LocalToolbarItem::button(102, "Go"),
            ],
        );
        assert!(group.divided);
        assert!(group.overflow_clusters.is_empty());
        assert_eq!(group.overflow, LocalToolbarGroupOverflow::Together);
        assert_eq!(group.label, None);
        assert_eq!(group.tooltip, None);

        let configured = group
            .divided(false)
            .label("  ")
            .label("Controls")
            .tooltip("Session controls")
            .overflow(LocalToolbarGroupOverflow::Split)
            .overflow_cluster([101, 102]);
        assert!(!configured.divided);
        assert_eq!(configured.overflow_clusters, vec![vec![101, 102]]);
        assert!(!configured.allows_split_at(1));
        assert_eq!(configured.label.as_deref(), Some("Controls"));
        assert_eq!(configured.tooltip.as_deref(), Some("Session controls"));
        assert_eq!(configured.overflow, LocalToolbarGroupOverflow::Split);

        let five = LocalToolbarGroup::new(
            20,
            vec![
                LocalToolbarItem::menu(1, "Harness", vec![]),
                LocalToolbarItem::menu(2, "Approval", vec![]),
                LocalToolbarItem::menu(3, "Model", vec![]),
                LocalToolbarItem::menu(4, "Effort", vec![]),
                LocalToolbarItem::menu(5, "Mode", vec![]),
            ],
        )
        .plain()
        .overflow(LocalToolbarGroupOverflow::Split)
        .overflow_cluster([3, 4]);
        assert!(five.allows_split_at(4));
        assert!(!five.allows_split_at(3));
        assert!(five.allows_split_at(2));
        assert!(five.allows_split_at(1));

        let item = LocalToolbarItem::from(configured);
        assert_eq!(item.id(), 10);
        assert_eq!(item.title(), "Controls");
        assert!(item.enabled());

        assert_eq!(
            ButtonTone::from(LocalToolbarTone::Default),
            ButtonTone::Default
        );
        assert_eq!(
            ButtonTone::from(LocalToolbarTone::Secondary),
            ButtonTone::Secondary
        );
        assert_eq!(
            ButtonTone::from(LocalToolbarTone::Warning),
            ButtonTone::Warning
        );
        assert_eq!(ButtonTone::from(LocalToolbarTone::Error), ButtonTone::Error);
    }

    #[test]
    fn validate_rejects_zero_duplicate_and_nested_group_ids() {
        assert!(validate_unique_ids("c", &[LocalToolbarItem::button(0, "Zero")]).is_err());
        assert!(
            validate_unique_ids(
                "c",
                &[LocalToolbarItem::group(
                    0,
                    vec![LocalToolbarItem::button(1, "Ok")]
                )]
            )
            .is_err()
        );
        assert!(
            validate_unique_ids(
                "c",
                &[LocalToolbarItem::group(
                    10,
                    vec![LocalToolbarItem::button(0, "Zero")]
                )]
            )
            .is_err()
        );
        // Top-level collides with group ID.
        assert!(
            validate_unique_ids(
                "c",
                &[
                    LocalToolbarItem::button(10, "Top"),
                    LocalToolbarItem::group(10, vec![LocalToolbarItem::button(11, "Member")])
                ]
            )
            .is_err()
        );
        // Top-level collides with member ID.
        assert!(
            validate_unique_ids(
                "c",
                &[
                    LocalToolbarItem::button(11, "Top"),
                    LocalToolbarItem::group(10, vec![LocalToolbarItem::button(11, "Member")])
                ]
            )
            .is_err()
        );
        // Group ID collides with its own member.
        assert!(
            validate_unique_ids(
                "c",
                &[LocalToolbarItem::group(
                    10,
                    vec![LocalToolbarItem::button(10, "Self")]
                )]
            )
            .is_err()
        );
        // Member ID collides across two groups.
        assert!(
            validate_unique_ids(
                "c",
                &[
                    LocalToolbarItem::group(10, vec![LocalToolbarItem::button(99, "A")]),
                    LocalToolbarItem::group(20, vec![LocalToolbarItem::button(99, "B")]),
                ]
            )
            .is_err()
        );
        // Nested group rejected.
        assert!(
            validate_unique_ids(
                "c",
                &[LocalToolbarItem::group(
                    10,
                    vec![LocalToolbarItem::group(
                        20,
                        vec![LocalToolbarItem::button(21, "Nested")]
                    )]
                )]
            )
            .is_err()
        );
    }

    #[test]
    fn find_member_and_collect_protocol_buttons_cover_group_members() {
        let items = vec![
            LocalToolbarItem::button(1, "Top"),
            LocalToolbarItem::group(
                10,
                vec![
                    LocalToolbarItem::Menu(LocalToolbarMenu::new(
                        101,
                        "Model",
                        vec![MenuEntry::item("m1", "M1")],
                    )),
                    LocalToolbarItem::button(102, "Apply"),
                ],
            ),
        ];
        assert!(validate_unique_ids("c", &items).is_ok());
        assert_eq!(find_member(&items, 1).unwrap().id(), 1);
        assert_eq!(find_member(&items, 101).unwrap().id(), 101);
        assert_eq!(find_member(&items, 102).unwrap().id(), 102);
        assert!(find_member(&items, 10).is_none());

        let proto = collect_protocol_buttons(&items);
        let ids: Vec<u64> = proto.into_iter().map(|b| b.id).collect();
        assert_eq!(ids, vec![1, 102]);
    }

    #[test]
    fn menu_read_only_defaults_false_and_preserves_enabled() {
        let menu = LocalToolbarMenu::new(7, "State", vec![MenuEntry::item("a", "A")]);
        assert!(!menu.read_only);
        assert!(menu.enabled);
        let ro = menu.read_only(true);
        assert!(ro.read_only);
        assert!(ro.enabled);
    }

    #[test]
    fn progress_ring_normalizes_fraction_validates_ids_and_stays_non_protocol() {
        let neg_zero = LocalToolbarItem::progress_ring(50, -0.0, "Quota usage");
        let nan = LocalToolbarItem::progress_ring(50, f32::NAN, "Quota usage");
        let clamped_low = LocalToolbarItem::progress_ring(50, -0.4, "Quota usage");
        let clamped_high = LocalToolbarItem::progress_ring(51, 1.8, "   ");
        assert_eq!(neg_zero, nan);
        assert_eq!(neg_zero, clamped_low);
        assert_eq!(neg_zero.id(), 50);
        assert_eq!(neg_zero.title(), "Quota usage");
        assert!(!neg_zero.enabled());
        assert_eq!(clamped_high.title(), "");
        match &clamped_high {
            LocalToolbarItem::ProgressRing(ring) => {
                assert_eq!(ring.fraction(), 1.0);
                assert_eq!(ring.percent(), 100);
                assert_eq!(ring.tooltip, None);
            }
            _ => unreachable!(),
        }
        let items = vec![
            LocalToolbarItem::button(1, "Run"),
            LocalToolbarItem::progress_ring(2, 0.42, "Sync progress"),
            LocalToolbarItem::group(10, vec![LocalToolbarItem::progress_ring(11, 0.75, "Stage")]),
        ];
        assert!(validate_unique_ids("c", &items).is_ok());
        assert!(
            validate_unique_ids("c", &[LocalToolbarItem::progress_ring(0, 0.5, "Zero")]).is_err()
        );
        assert_eq!(find_member(&items, 2).unwrap().id(), 2);
        assert_eq!(find_member(&items, 11).unwrap().id(), 11);
        let proto = collect_protocol_buttons(&items);
        let ids: Vec<u64> = proto.into_iter().map(|b| b.id).collect();
        assert_eq!(ids, vec![1]);
    }
}
