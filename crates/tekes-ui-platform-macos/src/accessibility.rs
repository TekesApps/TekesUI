//! Platform-neutral accessibility snapshots published by the host.
//!
//! Coordinates in `AccessibilityNode::frame` are local to the content view,
//! in points, with the same top-left origin as input and painting.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AccessibilityKey {
    pub component: u64,
    pub part: Option<usize>,
}

/// Finite numeric domain. Stored in the role-specific descriptor so existing
/// AccessibilityNode struct literals do not gain a required field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccessibilityRange {
    minimum: f64,
    maximum: f64,
}
// Constructors preserve finite values (no NaN), so equality is reflexive.
impl Eq for AccessibilityRange {}
impl AccessibilityRange {
    pub fn new(minimum: f64, maximum: f64) -> Option<Self> {
        (minimum.is_finite() && maximum.is_finite() && minimum <= maximum)
            .then_some(Self { minimum, maximum })
    }
    pub fn minimum(self) -> f64 {
        self.minimum
    }
    pub fn maximum(self) -> f64 {
        self.maximum
    }
    fn contains(self, value: f64) -> bool {
        value.is_finite() && (self.minimum..=self.maximum).contains(&value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessibilitySortDirection {
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessibilityRole {
    Slider(AccessibilityRange),
    /// Passive progress; None is indeterminate and exposes no numeric value/domain.
    ProgressIndicator(Option<AccessibilityRange>),
    /// The real independently adjustable split divider.
    Splitter(AccessibilityRange),
    Group,
    StaticText,
    Image,
    Button,
    Link,
    Switch,
    /// Checkbox value is `selected`; `value == Some("mixed")` represents indeterminate.
    Checkbox,
    RadioButton,
    RadioGroup,
    TextField,
    SearchField,
    TextArea,
    /// Editable single-line text with an attached option list.
    ComboBox,
    List,
    ListItem,
    Tree,
    TreeItem {
        level: usize,
    },
    Table,
    TableColumn {
        index: usize,
    },
    TableColumnHeader {
        index: usize,
        sort: Option<AccessibilitySortDirection>,
    },
    TableRow {
        index: usize,
    },
    TableCell {
        row: usize,
        column: usize,
    },
    Dialog,
    Menu,
    MenuButton,
    PopUpButton,
    MenuItem,
    TabGroup,
    Tab,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AccessibilityNode {
    pub key: AccessibilityKey,
    pub parent: Option<AccessibilityKey>,
    pub role: AccessibilityRole,
    pub frame: crate::placement::Rect,
    pub label: String,
    pub value: Option<String>,
    pub description: Option<String>,
    pub enabled: bool,
    pub focused: bool,
    pub selected: bool,
    pub expanded: Option<bool>,
    pub invalid: bool,
    /// Whether this element must contain a value for form submission.
    pub required: bool,
    /// UTF-16 selection for text fields; absent for non-text semantic owners.
    pub text_selection: Option<std::ops::Range<usize>>,
    pub read_only: bool,
    /// Original Content owner has a currently eligible context-menu attachment.
    pub can_show_menu: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub enum AccessibilityAction {
    Increment,
    Decrement,
    Focus,
    Press,
    ShowMenu,
    SetValue(String),
    SetSelection(std::ops::Range<usize>),
    ReplaceSelectedText(String),
    SetExpanded(bool),
}

// These events precede focus routing. Keep text and printable key provenance out of diagnostics.
impl std::fmt::Debug for AccessibilityAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Increment => f.write_str("Increment"),
            Self::Decrement => f.write_str("Decrement"),
            Self::Focus => f.write_str("Focus"),
            Self::Press => f.write_str("Press"),
            Self::ShowMenu => f.write_str("ShowMenu"),
            Self::SetValue(_) => f.write_str("SetValue([redacted])"),
            Self::SetSelection(value) => f.debug_tuple("SetSelection").field(value).finish(),
            Self::ReplaceSelectedText(_) => f.write_str("ReplaceSelectedText([redacted])"),
            Self::SetExpanded(value) => f.debug_tuple("SetExpanded").field(value).finish(),
        }
    }
}

/// Complete shaped text layout for one semantic owner, including unfocused and
/// read-only editors. Reuses the text-services geometry; unlike a visible IME
/// snapshot, `state.carets` and `lines` must cover the whole document. Line ranges
/// come from the shaper (including soft wraps and explicit newline characters),
/// never from splitting the string. Coordinates remain content-view points.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessibilityTextLayout {
    pub state: crate::event::TextInputState,
    pub lines: Vec<std::ops::Range<usize>>,
}

impl AccessibilityTextLayout {
    /// Reject partial, stale or malformed layouts rather than expose invented
    /// line numbers. Empty documents still have one shaped empty line.
    pub fn is_valid(&self) -> bool {
        if self.lines.is_empty() {
            return false;
        }
        let mut prev_end = 0usize;
        for (i, line) in self.lines.iter().enumerate() {
            if line.start != prev_end
                || line.end < line.start
                || (line.is_empty() && i + 1 != self.lines.len())
            {
                return false;
            }
            prev_end = line.end;
        }
        let doc_len = prev_end;
        let mut carets_sorted = true;
        let mut last_caret = 0usize;
        for (index, p, size) in &self.state.carets {
            if *index > doc_len
                || !p.x.is_finite()
                || !p.y.is_finite()
                || !size.width.is_finite()
                || !size.height.is_finite()
                || size.height <= 0.
            {
                return false;
            }
            if *index < last_caret {
                carets_sorted = false;
            }
            last_caret = *index;
        }

        let mut line_idx = 0usize;
        let mut caret_idx = 0usize;
        let mut has_surrogate = false;
        let mut u16_pos = 0usize;
        for ch in self.state.text.chars() {
            while line_idx < self.lines.len() && self.lines[line_idx].end == u16_pos {
                line_idx += 1;
            }
            if carets_sorted {
                while caret_idx < self.state.carets.len()
                    && self.state.carets[caret_idx].0 == u16_pos
                {
                    caret_idx += 1;
                }
            }
            let len = ch.len_utf16();
            if len == 2 {
                has_surrogate = true;
                let mid = u16_pos + 1;
                if self.lines.get(line_idx).is_some_and(|line| line.end == mid) {
                    return false;
                }
                if carets_sorted && self.state.carets.get(caret_idx).is_some_and(|c| c.0 == mid) {
                    return false;
                }
            }
            u16_pos += len;
        }
        while line_idx < self.lines.len() && self.lines[line_idx].end == u16_pos {
            line_idx += 1;
        }
        if carets_sorted {
            while caret_idx < self.state.carets.len() && self.state.carets[caret_idx].0 == u16_pos {
                caret_idx += 1;
            }
        }
        if line_idx != self.lines.len() || doc_len != u16_pos {
            return false;
        }
        if !carets_sorted {
            if has_surrogate {
                let mut sorted_carets: Vec<usize> = self.state.carets.iter().map(|c| c.0).collect();
                sorted_carets.sort_unstable();
                let mut ci = 0usize;
                let mut pos = 0usize;
                for ch in self.state.text.chars() {
                    while ci < sorted_carets.len() && sorted_carets[ci] == pos {
                        ci += 1;
                    }
                    if ci < sorted_carets.len()
                        && sorted_carets[ci] == pos + 1
                        && ch.len_utf16() == 2
                    {
                        return false;
                    }
                    pos += ch.len_utf16();
                }
            }
        } else if caret_idx != self.state.carets.len() {
            return false;
        }
        true
    }

    pub fn line_for_index(&self, index: usize) -> Option<usize> {
        if !self.is_valid()
            || crate::event::utf16_slice_exact(&self.state.text, index..index).is_none()
        {
            return None;
        }
        // A soft-wrap boundary belongs to the following line; end-of-document
        // belongs to the last line, including a trailing empty line.
        self.lines.iter().rposition(|line| line.start <= index)
    }

    pub fn range_for_line(&self, line: usize) -> Option<std::ops::Range<usize>> {
        self.is_valid()
            .then(|| self.lines.get(line).cloned())
            .flatten()
    }

    /// The shaped grapheme containing a UTF-16 index, including an index inside
    /// a surrogate pair. Carets already come from CoreText's composed boundaries.
    pub fn range_for_index(&self, index: usize) -> Option<std::ops::Range<usize>> {
        if !self.is_valid() {
            return None;
        }
        let len = crate::event::utf16_len(&self.state.text);
        if index > len {
            return None;
        }
        let mut boundaries: Vec<_> = self.state.carets.iter().map(|c| c.0).collect();
        boundaries.sort_unstable();
        boundaries.dedup();
        if boundaries.first() != Some(&0) || boundaries.last() != Some(&len) {
            return None;
        }
        if index == len {
            return Some(len..len);
        }
        boundaries
            .windows(2)
            .find(|p| p[0] <= index && index < p[1])
            .map(|p| p[0]..p[1])
    }

    /// Entire shaped lines intersecting the viewport vertically, including
    /// horizontally clipped characters, as required by AppKit's text contract.
    pub fn visible_range(
        &self,
        viewport: crate::placement::Rect,
    ) -> Option<std::ops::Range<usize>> {
        if !self.is_valid()
            || !viewport.origin.y.is_finite()
            || !viewport.size.height.is_finite()
            || viewport.size.height <= 0.
        {
            return None;
        }
        let mut visible: Option<std::ops::Range<usize>> = None;
        for line in &self.lines {
            let (y, height) = self.line_geometry(line.start)?;
            if y + height > viewport.origin.y && y < viewport.origin.y + viewport.size.height {
                visible = Some(visible.map_or(line.clone(), |r| r.start..line.end));
            }
        }
        visible
    }

    /// Hit-test the real visual grapheme intervals on a shaped line. No
    /// character-width approximation and no fallback to another focused editor.
    pub fn range_for_position(&self, point: crate::event::Point) -> Option<std::ops::Range<usize>> {
        if !self.is_valid() || !point.x.is_finite() || !point.y.is_finite() {
            return None;
        }
        for line in &self.lines {
            let (y, height) = self.line_geometry(line.start)?;
            if point.y < y || point.y >= y + height {
                continue;
            }
            let mut carets: Vec<_> = self
                .state
                .carets
                .iter()
                .filter(|c| (c.1.y - y).abs() < 0.01 && line.start <= c.0 && c.0 <= line.end)
                .collect();
            carets.sort_by_key(|c| c.0);
            for pair in carets.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if a.0 < b.0 && point.x >= a.1.x.min(b.1.x) && point.x < a.1.x.max(b.1.x) {
                    return Some(a.0..b.0);
                }
            }
            return None;
        }
        None
    }

    fn line_geometry(&self, start: usize) -> Option<(f64, f64)> {
        self.state
            .carets
            .iter()
            .filter(|c| c.0 == start)
            .max_by(|a, b| a.1.y.total_cmp(&b.1.y))
            .map(|c| (c.1.y, c.2.height))
    }

    /// Bounding frame of the requested range across all shaped lines. No
    /// focused editor fallback, string-based line estimation, or screen scaling.
    pub fn frame_for_range(&self, range: std::ops::Range<usize>) -> Option<crate::placement::Rect> {
        let first_line = self.line_for_index(range.start)?;
        crate::event::utf16_slice_exact(&self.state.text, range.clone())?;
        let mut bounds: Option<crate::placement::Rect> = None;
        for (index, line) in self.lines.iter().enumerate().skip(first_line) {
            if index > first_line && line.start >= range.end {
                break;
            }
            // A soft-wrap boundary has two carets: choose the downstream line.
            let y = self
                .state
                .carets
                .iter()
                .filter(|c| c.0 == line.start)
                .map(|c| c.1.y)
                .max_by(f64::total_cmp)?;
            let (_, origin, size) = crate::event::TextInputState::first_rect_for_validated_range(
                self.state
                    .carets
                    .iter()
                    .filter(|c| (c.1.y - y).abs() < 0.01),
                None,
                range.start.max(line.start)..range.end.min(line.end),
            )?;
            let frame = crate::placement::Rect { origin, size };
            bounds = Some(match bounds {
                None => frame,
                Some(old) => {
                    let x = old.origin.x.min(origin.x);
                    let y = old.origin.y.min(origin.y);
                    crate::placement::Rect {
                        origin: crate::event::Point { x, y },
                        size: crate::event::Size {
                            width: (old.origin.x + old.size.width).max(origin.x + size.width) - x,
                            height: (old.origin.y + old.size.height).max(origin.y + size.height)
                                - y,
                        },
                    }
                }
            });
        }
        bounds
    }
}

fn text_in_range(text: &str, range: std::ops::Range<usize>) -> Option<&str> {
    crate::event::utf16_slice_exact(text, range)
}

/// Lease granted by a higher-level content accessibility publication to back native hit testing,
/// range bounds, structural-only filtering, validation, and queued-event authorization.
pub trait AccessibilityGeometryLease: std::fmt::Debug {
    fn as_any(&self) -> &dyn std::any::Any;
    fn is_current(&self) -> bool;
    fn is_valid(&self) -> bool;
    fn revoke(&self);
    fn nodes(&self) -> &[AccessibilityNode];
    fn text_layouts(
        &self,
    ) -> Option<&std::collections::HashMap<AccessibilityKey, AccessibilityTextLayout>>;
    fn is_structural_only(&self, key: AccessibilityKey) -> bool;
    fn contains(&self, key: AccessibilityKey, point: crate::event::Point) -> bool;
    fn hit_test(&self, point: crate::event::Point) -> Option<AccessibilityKey>;
    fn frame_for_range(
        &self,
        key: AccessibilityKey,
        range: std::ops::Range<usize>,
    ) -> Option<crate::placement::Rect>;
    fn authorizes_target(&self, target: AccessibilityKey) -> bool;
}

/// The actual raw Window snapshot admission policy, shared with headless tests.
/// Invalid snapshots are rejected as a whole, without retaining a valid prefix.
pub fn accept_accessibility_nodes(nodes: Vec<AccessibilityNode>) -> Vec<AccessibilityNode> {
    if validate_accessibility_nodes(&nodes) {
        nodes
    } else {
        Vec::new()
    }
}

/// Reject malformed host snapshots before they reach AppKit. Keeping this
/// validator platform independent makes tree integrity testable without AX.
pub fn validate_accessibility_nodes(nodes: &[AccessibilityNode]) -> bool {
    validate_accessibility_nodes_with_geometry(nodes, &std::collections::HashSet::new())
}
pub fn validate_accessibility_nodes_with_geometry(
    nodes: &[AccessibilityNode],
    geometry_keys: &std::collections::HashSet<AccessibilityKey>,
) -> bool {
    use std::collections::HashMap;

    let mut parents = HashMap::with_capacity(nodes.len());
    let mut key_to_idx = HashMap::with_capacity(nodes.len());
    for (idx, node) in nodes.iter().enumerate() {
        let frame = node.frame;
        if !frame.origin.x.is_finite()
            || !frame.origin.y.is_finite()
            || !frame.size.width.is_finite()
            || !frame.size.height.is_finite()
            || frame.size.width < 0.0
            || frame.size.height < 0.0
            || ((frame.size.width == 0.0 || frame.size.height == 0.0)
                && !(geometry_keys.contains(&node.key)
                    && frame.origin.x == 0.0
                    && frame.origin.y == 0.0
                    && frame.size.width == 0.0
                    && frame.size.height == 0.0))
            || !(frame.origin.x + frame.size.width).is_finite()
            || !(frame.origin.y + frame.size.height).is_finite()
            || parents.insert(node.key, node.parent).is_some()
            || matches!(node.role, AccessibilityRole::Slider(domain) | AccessibilityRole::Splitter(domain) | AccessibilityRole::ProgressIndicator(Some(domain))
                if node.value.as_ref().and_then(|v|v.parse::<f64>().ok()).is_none_or(|v|!domain.contains(v)))
            || matches!(node.role, AccessibilityRole::ProgressIndicator(_))
                && (!node.read_only || node.focused)
            || matches!(node.role, AccessibilityRole::ProgressIndicator(None))
                && node.value.is_some()
            || node.text_selection.as_ref().is_some_and(|range| {
                !matches!(
                    node.role,
                    AccessibilityRole::TextField
                        | AccessibilityRole::SearchField
                        | AccessibilityRole::TextArea
                        | AccessibilityRole::ComboBox
                ) || text_in_range(node.value.as_deref().unwrap_or(""), range.clone()).is_none()
            })
            || (node.role == AccessibilityRole::Image
                && (node.label.trim().is_empty()
                    || node.value.is_some()
                    || node.text_selection.is_some()))
        {
            return false;
        }
        key_to_idx.insert(node.key, idx);
    }

    if parents
        .values()
        .flatten()
        .any(|parent| !parents.contains_key(parent))
    {
        return false;
    }

    // Single-allocation O(N) 3-color cycle check (0=unvisited, 1=visiting, 2=done).
    let mut state = vec![0u8; nodes.len()];
    let mut trail = Vec::new();
    for start in 0..nodes.len() {
        if state[start] != 0 {
            continue;
        }
        let mut cursor = Some(start);
        trail.clear();
        while let Some(idx) = cursor {
            match state[idx] {
                2 => break,
                1 => return false,
                _ => {
                    state[idx] = 1;
                    trail.push(idx);
                    cursor = nodes[idx].parent.map(|p| key_to_idx[&p]);
                }
            }
        }
        for idx in trail.drain(..) {
            state[idx] = 2;
        }
    }
    true
}

// The node vector and both indexes share a single publication boundary.
// Direct mutations in native contract fixtures invalidate them just like replacement.
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
pub(crate) struct AccessibilityNodes(std::cell::RefCell<AccessibilitySnapshot>);

#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
pub(crate) struct AccessibilitySnapshot {
    nodes: Vec<AccessibilityNode>,
    positions: std::cell::OnceCell<std::collections::HashMap<AccessibilityKey, usize>>,
    roots: std::cell::OnceCell<Vec<AccessibilityKey>>,
    children:
        std::cell::OnceCell<std::collections::HashMap<AccessibilityKey, Vec<AccessibilityKey>>>,
}

#[cfg(any(target_os = "macos", test))]
impl AccessibilityNodes {
    pub(crate) fn borrow(&self) -> std::cell::Ref<'_, Vec<AccessibilityNode>> {
        std::cell::Ref::map(self.0.borrow(), |snapshot| &snapshot.nodes)
    }

    pub(crate) fn borrow_mut(&self) -> std::cell::RefMut<'_, Vec<AccessibilityNode>> {
        std::cell::RefMut::map(self.0.borrow_mut(), |snapshot| {
            snapshot.positions.take();
            snapshot.roots.take();
            snapshot.children.take();
            &mut snapshot.nodes
        })
    }

    pub(crate) fn replace(&self, nodes: Vec<AccessibilityNode>) -> Vec<AccessibilityNode> {
        std::mem::replace(&mut *self.borrow_mut(), nodes)
    }

    pub(crate) fn snapshot(&self) -> std::cell::Ref<'_, AccessibilitySnapshot> {
        self.0.borrow()
    }
}

#[cfg(any(target_os = "macos", test))]
impl AccessibilitySnapshot {
    // Replaces the transient set used for native element retention.
    pub(crate) fn positions(&self) -> &std::collections::HashMap<AccessibilityKey, usize> {
        self.positions.get_or_init(|| {
            self.nodes
                .iter()
                .enumerate()
                .map(|(i, n)| (n.key, i))
                .collect()
        })
    }

    fn find(&self, key: AccessibilityKey) -> Option<&AccessibilityNode> {
        self.nodes.get(*self.positions().get(&key)?)
    }

    fn children_of(&self, parent: Option<AccessibilityKey>) -> &[AccessibilityKey] {
        // Layout notifications request roots even when no AX client is reading descendants.
        let Some(parent) = parent else {
            return self.roots.get_or_init(|| {
                self.nodes
                    .iter()
                    .filter(|n| n.parent.is_none())
                    .map(|n| n.key)
                    .collect()
            });
        };
        let children = self.children.get_or_init(|| {
            let mut children = std::collections::HashMap::<_, Vec<_>>::new();
            for node in &self.nodes {
                if let Some(parent) = node.parent {
                    children.entry(parent).or_default().push(node.key);
                }
            }
            children
        });
        children.get(&parent).map_or(&[], Vec::as_slice)
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod native {
    use std::rc::{Rc, Weak};

    use objc2::rc::Retained;
    use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
    use objc2_app_kit::{NSAccessibility, NSAccessibilityElement, NSAccessibilityRole};
    use objc2_foundation::{
        MainThreadMarker, NSArray, NSAttributedString, NSObjectProtocol, NSPoint, NSRange, NSRect,
        NSSize, NSString, NSValue,
    };

    use super::{AccessibilityAction, AccessibilityKey, AccessibilityNode, AccessibilityRole};
    use crate::event::Event;
    use crate::shared::Shared;

    #[derive(Debug)]
    pub(crate) struct ElementIvars {
        shared: Weak<Shared>,
        key: AccessibilityKey,
    }

    define_class!(
        #[unsafe(super = NSAccessibilityElement)]
        #[thread_kind = MainThreadOnly]
        #[ivars = ElementIvars]
        pub(crate) struct NativeAccessibilityElement;

        unsafe impl NSObjectProtocol for NativeAccessibilityElement {}
        unsafe impl NSAccessibility for NativeAccessibilityElement {}

        #[allow(non_snake_case)]
        impl NativeAccessibilityElement {
            #[unsafe(method(isAccessibilityElement))]
            fn isAccessibilityElement(&self) -> bool {
                crate::ffi_boundary("NativeAccessibilityElement::isAccessibilityElement", || {
                    let structural = self.ivars().shared.upgrade().is_some_and(|shared| {
                        shared
                            .content_geometry
                            .borrow()
                            .as_ref()
                            .is_some_and(|s| s.is_structural_only(self.ivars().key))
                    });
                    !structural && self.node().is_some()
                })
            }

            #[unsafe(method_id(accessibilityRole))]
            fn accessibilityRole(&self) -> Retained<NSAccessibilityRole> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityRole", || {
                    let role = unsafe {
                        match self
                            .node()
                            .map(|n| n.role)
                            .unwrap_or(AccessibilityRole::Group)
                        {
                            AccessibilityRole::Slider(_) => {
                                objc2_app_kit::NSAccessibilitySliderRole
                            }
                            AccessibilityRole::ProgressIndicator(_) => {
                                objc2_app_kit::NSAccessibilityProgressIndicatorRole
                            }
                            AccessibilityRole::Splitter(_) => {
                                objc2_app_kit::NSAccessibilitySplitterRole
                            }
                            AccessibilityRole::Group => objc2_app_kit::NSAccessibilityGroupRole,
                            AccessibilityRole::StaticText => {
                                objc2_app_kit::NSAccessibilityStaticTextRole
                            }
                            AccessibilityRole::Image => objc2_app_kit::NSAccessibilityImageRole,
                            AccessibilityRole::Button => objc2_app_kit::NSAccessibilityButtonRole,
                            AccessibilityRole::Link => objc2_app_kit::NSAccessibilityLinkRole,
                            AccessibilityRole::Switch | AccessibilityRole::Checkbox => {
                                objc2_app_kit::NSAccessibilityCheckBoxRole
                            }
                            AccessibilityRole::RadioButton => {
                                objc2_app_kit::NSAccessibilityRadioButtonRole
                            }
                            AccessibilityRole::RadioGroup => {
                                objc2_app_kit::NSAccessibilityRadioGroupRole
                            }
                            AccessibilityRole::TextField | AccessibilityRole::SearchField => {
                                objc2_app_kit::NSAccessibilityTextFieldRole
                            }
                            AccessibilityRole::TextArea => {
                                objc2_app_kit::NSAccessibilityTextAreaRole
                            }
                            AccessibilityRole::ComboBox => {
                                objc2_app_kit::NSAccessibilityComboBoxRole
                            }
                            AccessibilityRole::List => objc2_app_kit::NSAccessibilityListRole,
                            AccessibilityRole::ListItem
                            | AccessibilityRole::TreeItem { .. }
                            | AccessibilityRole::TableRow { .. } => {
                                objc2_app_kit::NSAccessibilityRowRole
                            }
                            AccessibilityRole::Tree => objc2_app_kit::NSAccessibilityOutlineRole,
                            AccessibilityRole::Table => objc2_app_kit::NSAccessibilityTableRole,
                            AccessibilityRole::TableColumn { .. } => {
                                objc2_app_kit::NSAccessibilityColumnRole
                            }
                            AccessibilityRole::TableColumnHeader { .. } => {
                                objc2_app_kit::NSAccessibilityButtonRole
                            }
                            AccessibilityRole::TableCell { .. } => {
                                objc2_app_kit::NSAccessibilityCellRole
                            }
                            AccessibilityRole::Dialog => objc2_app_kit::NSAccessibilityGroupRole,
                            AccessibilityRole::Menu => objc2_app_kit::NSAccessibilityMenuRole,
                            AccessibilityRole::MenuButton => {
                                objc2_app_kit::NSAccessibilityMenuButtonRole
                            }
                            AccessibilityRole::PopUpButton => {
                                objc2_app_kit::NSAccessibilityPopUpButtonRole
                            }
                            AccessibilityRole::MenuItem => {
                                objc2_app_kit::NSAccessibilityMenuItemRole
                            }
                            AccessibilityRole::Tab => objc2_app_kit::NSAccessibilityRadioButtonRole,
                            AccessibilityRole::TabGroup => {
                                objc2_app_kit::NSAccessibilityTabGroupRole
                            }
                        }
                    };
                    role.retain()
                })
            }

            #[unsafe(method_id(accessibilitySubrole))]
            fn accessibilitySubrole(&self) -> Retained<NSString> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilitySubrole", || {
                    if self
                        .node()
                        .is_some_and(|n| n.role == AccessibilityRole::Dialog)
                    {
                        unsafe { objc2_app_kit::NSAccessibilityDialogSubrole.retain() }
                    } else if self
                        .node()
                        .is_some_and(|n| matches!(n.role, AccessibilityRole::TreeItem { .. }))
                    {
                        unsafe { objc2_app_kit::NSAccessibilityOutlineRowSubrole.retain() }
                    } else if self
                        .node()
                        .is_some_and(|n| n.role == AccessibilityRole::SearchField)
                    {
                        unsafe { objc2_app_kit::NSAccessibilitySearchFieldSubrole.retain() }
                    } else {
                        NSString::from_str("")
                    }
                })
            }

            #[unsafe(method_id(accessibilityLabel))]
            fn accessibilityLabel(&self) -> Retained<NSString> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityLabel", || {
                    NSString::from_str(&self.node().map(|n| n.label).unwrap_or_default())
                })
            }

            #[unsafe(method_id(accessibilityValue))]
            fn accessibilityValue(&self) -> Option<Retained<objc2::runtime::AnyObject>> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityValue", || {
                    let node = self.node();
                    if node.as_ref().is_some_and(|node| {
                        matches!(node.role, AccessibilityRole::ProgressIndicator(None))
                    }) {
                        None
                    } else {
                        Some(match node {
                            Some(node) if Self::boolean_accessibility_value(&node).is_some() => {
                                objc2_foundation::NSNumber::new_i32(
                                    Self::boolean_accessibility_value(&node)
                                        .expect("validated boolean accessibility value"),
                                )
                                .into()
                            }
                            Some(node)
                                if matches!(
                                    node.role,
                                    AccessibilityRole::Slider(_) | AccessibilityRole::Splitter(_)
                                ) =>
                            {
                                objc2_foundation::NSNumber::new_f64(
                                    node.value.and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.),
                                )
                                .into()
                            }
                            Some(node)
                                if matches!(
                                    node.role,
                                    AccessibilityRole::ProgressIndicator(Some(_))
                                ) =>
                            {
                                objc2_foundation::NSNumber::new_f64(
                                    node.value
                                        .expect("validated known progress value")
                                        .parse::<f64>()
                                        .expect("validated numeric progress"),
                                )
                                .into()
                            }
                            Some(node) => {
                                NSString::from_str(&node.value.unwrap_or_default()).into()
                            }
                            None => NSString::from_str("").into(),
                        })
                    }
                })
            }

            #[unsafe(method_id(accessibilityHelp))]
            fn accessibilityHelp(&self) -> Retained<NSString> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityHelp", || {
                    NSString::from_str(&self.node().and_then(|n| n.description).unwrap_or_default())
                })
            }

            #[unsafe(method(accessibilityNumberOfCharacters))]
            fn accessibilityNumberOfCharacters(&self) -> isize {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityNumberOfCharacters",
                    || {
                        self.node()
                            .and_then(|n| n.value)
                            .map_or(0, |v| crate::event::utf16_len(&v) as isize)
                    },
                )
            }

            #[unsafe(method(accessibilitySelectedTextRange))]
            fn accessibilitySelectedTextRange(&self) -> NSRange {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilitySelectedTextRange",
                    || {
                        self.node()
                            .and_then(|n| n.text_selection)
                            .map_or(NSRange::new(isize::MAX as usize, 0), |r| {
                                NSRange::new(r.start, r.end - r.start)
                            })
                    },
                )
            }

            #[unsafe(method_id(accessibilitySelectedText))]
            fn accessibilitySelectedText(&self) -> Option<Retained<NSString>> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilitySelectedText",
                    || {
                        let node = self.node()?;
                        let value =
                            super::text_in_range(node.value.as_deref()?, node.text_selection?)?;
                        Some(NSString::from_str(value))
                    },
                )
            }

            #[unsafe(method_id(accessibilityStringForRange:))]
            fn accessibilityStringForRange(&self, range: NSRange) -> Option<Retained<NSString>> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityStringForRange:",
                    || {
                        let node = self.node()?;
                        if !matches!(
                            node.role,
                            AccessibilityRole::TextField
                                | AccessibilityRole::SearchField
                                | AccessibilityRole::TextArea
                                | AccessibilityRole::ComboBox
                        ) {
                            return None;
                        }
                        let end = range.location.checked_add(range.length)?;
                        super::text_in_range(node.value.as_deref()?, range.location..end)
                            .map(NSString::from_str)
                    },
                )
            }

            #[unsafe(method_id(accessibilityAttributedStringForRange:))]
            fn accessibilityAttributedStringForRange(
                &self,
                range: NSRange,
            ) -> Option<Retained<NSAttributedString>> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityAttributedStringForRange:",
                    || {
                        self.trace_text(&format!("attributed-string {range:?}"));
                        NSAccessibility::accessibilityStringForRange(self, range).map(|text| {
                            NSAttributedString::initWithString(NSAttributedString::alloc(), &text)
                        })
                    },
                )
            }

            #[unsafe(method_id(accessibilitySelectedTextRanges))]
            fn accessibilitySelectedTextRanges(&self) -> Option<Retained<NSArray<NSValue>>> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilitySelectedTextRanges",
                    || {
                        let node = self.node()?;
                        if !matches!(
                            node.role,
                            AccessibilityRole::TextField
                                | AccessibilityRole::SearchField
                                | AccessibilityRole::TextArea
                                | AccessibilityRole::ComboBox
                        ) {
                            return None;
                        }
                        let r = node.text_selection?;
                        let value =
                            unsafe { NSValue::valueWithRange(NSRange::new(r.start, r.len())) };
                        Some(NSArray::from_retained_slice(&[value]))
                    },
                )
            }

            #[unsafe(method(setAccessibilitySelectedTextRanges:))]
            fn setAccessibilitySelectedTextRanges(&self, ranges: Option<&NSArray>) {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::setAccessibilitySelectedTextRanges:",
                    || {
                        self.trace_text("set-selection-ranges");
                        let Some(ranges) = ranges.filter(|r| r.count() == 1) else {
                            return;
                        };
                        let Some(value) = ranges.firstObject() else {
                            return;
                        };
                        let Some(value) = value.downcast_ref::<NSValue>() else {
                            return;
                        };
                        let template = unsafe { NSValue::valueWithRange(NSRange::new(0, 0)) };
                        // AX clients are external: an arbitrary NSValue is not a range.
                        let correct_type = unsafe {
                            std::ffi::CStr::from_ptr(value.objCType().as_ptr())
                                == std::ffi::CStr::from_ptr(template.objCType().as_ptr())
                        };
                        if correct_type {
                            NSAccessibility::setAccessibilitySelectedTextRange(self, unsafe {
                                value.rangeValue()
                            });
                        }
                    },
                );
            }

            #[unsafe(method(accessibilityVisibleCharacterRange))]
            fn accessibilityVisibleCharacterRange(&self) -> NSRange {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityVisibleCharacterRange",
                    || {
                        self.trace_text("visible-character-range");
                        let range = self
                            .node()
                            .and_then(|n| self.text_layout()?.visible_range(n.frame));
                        Self::native_range(range)
                    },
                )
            }

            #[unsafe(method(accessibilityRangeForIndex:))]
            fn accessibilityRangeForIndex(&self, index: isize) -> NSRange {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityRangeForIndex:",
                    || {
                        self.trace_text(&format!("range-for-index {index}"));
                        Self::native_range(
                            usize::try_from(index)
                                .ok()
                                .and_then(|i| self.text_layout()?.range_for_index(i)),
                        )
                    },
                )
            }

            #[unsafe(method(accessibilityRangeForPosition:))]
            fn accessibilityRangeForPosition(&self, point: NSPoint) -> NSRange {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityRangeForPosition:",
                    || {
                        self.trace_text(&format!("range-for-position {point:?}"));
                        let Some((shared, node)) = self.shared_and_node() else {
                            return Self::native_range(None);
                        };
                        let Some(objects) = shared.objects() else {
                            return Self::native_range(None);
                        };
                        let local = objects.view.convertPoint_fromView(
                            objects.window.convertPointFromScreen(point),
                            None,
                        );
                        if shared.content_geometry.borrow().as_ref().is_some_and(|s| {
                            !s.contains(
                                node.key,
                                crate::event::Point {
                                    x: local.x,
                                    y: local.y,
                                },
                            )
                        }) {
                            return Self::native_range(None);
                        }
                        let f = node.frame;
                        if local.x < f.origin.x
                            || local.y < f.origin.y
                            || local.x >= f.origin.x + f.size.width
                            || local.y >= f.origin.y + f.size.height
                        {
                            return Self::native_range(None);
                        }
                        Self::native_range(self.text_layout().and_then(|l| {
                            l.range_for_position(crate::event::Point {
                                x: local.x,
                                y: local.y,
                            })
                        }))
                    },
                )
            }

            #[unsafe(method(accessibilityLineForIndex:))]
            fn accessibilityLineForIndex(&self, index: isize) -> isize {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityLineForIndex:",
                    || {
                        self.trace_text(&format!("line-for-index {index}"));
                        usize::try_from(index)
                            .ok()
                            .and_then(|i| self.text_layout()?.line_for_index(i))
                            .and_then(|i| isize::try_from(i).ok())
                            .unwrap_or(isize::MAX)
                    },
                )
            }

            #[unsafe(method(accessibilityRangeForLine:))]
            fn accessibilityRangeForLine(&self, line: isize) -> NSRange {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityRangeForLine:",
                    || {
                        self.trace_text(&format!("range-for-line {line}"));
                        usize::try_from(line)
                            .ok()
                            .and_then(|i| self.text_layout()?.range_for_line(i))
                            .map_or(NSRange::new(isize::MAX as usize, 0), |r| {
                                NSRange::new(r.start, r.len())
                            })
                    },
                )
            }

            #[unsafe(method(accessibilityInsertionPointLineNumber))]
            fn accessibilityInsertionPointLineNumber(&self) -> isize {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityInsertionPointLineNumber",
                    || {
                        self.text_layout()
                            .and_then(|l| l.line_for_index(l.state.caret_index))
                            .and_then(|i| isize::try_from(i).ok())
                            .unwrap_or(isize::MAX)
                    },
                )
            }

            #[unsafe(method(accessibilityFrameForRange:))]
            fn accessibilityFrameForRange(&self, range: NSRange) -> NSRect {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityFrameForRange:",
                    || {
                        self.trace_text(&format!("frame-for-range {range:?}"));
                        // A retained old element must not borrow the next publication's
                        // same-key geometry after lawful recovery.
                        if self.node().is_none() {
                            return NSRect::ZERO;
                        }
                        let Some(end) = range.location.checked_add(range.length) else {
                            return NSRect::ZERO;
                        };
                        let frame = {
                            let snapshot_frame = self.ivars().shared.upgrade().and_then(|shared| {
                                shared.content_geometry.borrow().as_ref().map(|s| {
                                    s.frame_for_range(self.ivars().key, range.location..end)
                                })
                            });
                            snapshot_frame.unwrap_or_else(|| {
                                self.text_layout()
                                    .and_then(|l| l.frame_for_range(range.location..end))
                            })
                        };
                        let Some(frame) = frame else {
                            return NSRect::ZERO;
                        };
                        let Some(shared) = self.ivars().shared.upgrade() else {
                            return NSRect::ZERO;
                        };
                        let Some(objects) = shared.objects() else {
                            return NSRect::ZERO;
                        };
                        let local = NSRect::new(
                            NSPoint::new(frame.origin.x, frame.origin.y),
                            NSSize::new(frame.size.width, frame.size.height),
                        );
                        let window_rect = objects.view.convertRect_toView(local, None);
                        objects.window.convertRectToScreen(window_rect)
                    },
                )
            }

            #[unsafe(method(setAccessibilitySelectedTextRange:))]
            fn setAccessibilitySelectedTextRange(&self, range: NSRange) {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::setAccessibilitySelectedTextRange:",
                    || {
                        self.trace_text(&format!("set-selection {range:?}"));
                        let Some(end) = range.location.checked_add(range.length) else {
                            return;
                        };
                        if self.node().is_some_and(|n| {
                            matches!(
                                n.role,
                                AccessibilityRole::TextField
                                    | AccessibilityRole::SearchField
                                    | AccessibilityRole::TextArea
                                    | AccessibilityRole::ComboBox
                            ) && n.text_selection.is_some()
                        }) {
                            self.dispatch(AccessibilityAction::SetSelection(range.location..end));
                        }
                    },
                );
            }

            #[unsafe(method(setAccessibilitySelectedText:))]
            unsafe fn setAccessibilitySelectedText(
                &self,
                value: Option<&objc2::runtime::AnyObject>,
            ) {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::setAccessibilitySelectedText:",
                    || {
                        if self.node().is_some_and(|n| {
                            matches!(
                                n.role,
                                AccessibilityRole::TextField
                                    | AccessibilityRole::SearchField
                                    | AccessibilityRole::TextArea
                                    | AccessibilityRole::ComboBox
                            ) && !n.read_only
                        }) && let Some(value) = value.and_then(|v| v.downcast_ref::<NSString>())
                        {
                            self.dispatch(AccessibilityAction::ReplaceSelectedText(
                                value.to_string(),
                            ));
                        }
                    },
                );
            }

            #[unsafe(method_id(accessibilityHitTest:))]
            fn content_curve_hit_test(
                &self,
                point: NSPoint,
            ) -> Option<Retained<objc2::runtime::AnyObject>> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityHitTest:", || {
                    if let Some((shared, _)) = self.shared_and_node()
                        && shared
                            .content_geometry
                            .borrow()
                            .as_ref()
                            .is_some_and(|s| s.is_current())
                        && let Some(objects) = shared.objects()
                    {
                        unsafe { msg_send![&*objects.view, accessibilityHitTest:point] }
                    } else {
                        unsafe { msg_send![super(self), accessibilityHitTest:point] }
                    }
                })
            }
            #[unsafe(method(accessibilityFrame))]
            fn accessibilityFrame(&self) -> NSRect {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityFrame", || {
                    let Some((shared, node)) = self.shared_and_node() else {
                        return NSRect::ZERO;
                    };
                    if shared
                        .content_geometry
                        .borrow()
                        .as_ref()
                        .is_some_and(|s| !s.is_current())
                    {
                        return NSRect::ZERO;
                    }
                    let local = NSRect::new(
                        NSPoint::new(node.frame.origin.x, node.frame.origin.y),
                        NSSize::new(node.frame.size.width, node.frame.size.height),
                    );
                    let Some(objects) = shared.objects() else {
                        return NSRect::ZERO;
                    };
                    let window_rect = objects.view.convertRect_toView(local, None);
                    objects.window.convertRectToScreen(window_rect)
                })
            }

            #[unsafe(method_id(accessibilityParent))]
            fn accessibilityParent(&self) -> Option<Retained<objc2::runtime::AnyObject>> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityParent",
                    || match self.shared_and_node() {
                        Some((shared, node)) => match node.parent {
                            Some(parent) => shared
                                .accessibility_elements
                                .borrow()
                                .get(&parent)
                                .map(|e| e.retain().into()),
                            None => shared.objects().map(|o| o.view.retain().into()),
                        },
                        None => None,
                    },
                )
            }

            #[unsafe(method_id(accessibilityChildren))]
            fn accessibilityChildren(&self) -> Retained<NSArray> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityChildren", || {
                    let parent = self.shared_and_node().map(|(_, n)| n.key);
                    self.elements_for_parent(parent)
                })
            }

            #[unsafe(method(isAccessibilityEnabled))]
            fn accessibilityEnabled(&self) -> bool {
                crate::ffi_boundary("NativeAccessibilityElement::isAccessibilityEnabled", || {
                    self.node().is_some_and(|n| n.enabled)
                })
            }

            #[unsafe(method(isAccessibilityRequired))]
            fn accessibilityRequired(&self) -> bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::isAccessibilityRequired",
                    || self.node().is_some_and(|n| n.required),
                )
            }

            #[unsafe(method(isAccessibilityFocused))]
            fn isAccessibilityFocused(&self) -> bool {
                crate::ffi_boundary("NativeAccessibilityElement::isAccessibilityFocused", || {
                    self.node().is_some_and(|n| n.focused)
                })
            }

            #[unsafe(method(isAccessibilitySelected))]
            fn accessibilitySelected(&self) -> bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::isAccessibilitySelected",
                    || self.node().is_some_and(|n| n.selected),
                )
            }

            #[unsafe(method(isAccessibilityExpanded))]
            fn accessibilityExpanded(&self) -> bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::isAccessibilityExpanded",
                    || self.node().and_then(|n| n.expanded).unwrap_or(false),
                )
            }

            #[unsafe(method(setAccessibilityExpanded:))]
            fn accessibilitySetExpanded(&self, expanded: bool) {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::setAccessibilityExpanded:",
                    || {
                        if self
                            .node()
                            .as_ref()
                            .is_some_and(Self::supports_set_expanded)
                        {
                            self.dispatch(AccessibilityAction::SetExpanded(expanded));
                        }
                    },
                );
            }
            #[unsafe(method(isAccessibilityDisclosed))]
            fn accessibilityDisclosed(&self) -> bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::isAccessibilityDisclosed",
                    || self.node().and_then(|n| n.expanded).unwrap_or(false),
                )
            }
            #[unsafe(method(setAccessibilityDisclosed:))]
            fn accessibilitySetDisclosed(&self, expanded: bool) {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::setAccessibilityDisclosed:",
                    || {
                        if self.node().is_some_and(|n| {
                            matches!(n.role, AccessibilityRole::TreeItem { .. })
                                && n.expanded.is_some()
                        }) {
                            self.dispatch(AccessibilityAction::SetExpanded(expanded));
                        }
                    },
                );
            }
            #[unsafe(method(accessibilityDisclosureLevel))]
            fn accessibilityDisclosureLevel(&self) -> isize {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityDisclosureLevel",
                    || match self.node().map(|n| n.role) {
                        Some(AccessibilityRole::TreeItem { level }) => {
                            level.try_into().unwrap_or(isize::MAX)
                        }
                        _ => 0,
                    },
                )
            }
            #[unsafe(method(accessibilityIndex))]
            fn accessibilityIndex(&self) -> isize {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityIndex",
                    || match self.node().map(|n| n.role) {
                        Some(
                            AccessibilityRole::TableRow { index }
                            | AccessibilityRole::TableColumn { index }
                            | AccessibilityRole::TableColumnHeader { index, .. },
                        ) => index.try_into().unwrap_or(isize::MAX),
                        _ => 0,
                    },
                )
            }
            #[unsafe(method(accessibilityRowIndexRange))]
            fn accessibilityRowIndexRange(&self) -> NSRange {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityRowIndexRange",
                    || match self.node().map(|n| n.role) {
                        Some(AccessibilityRole::TableCell { row, .. }) => NSRange::new(row, 1),
                        _ => NSRange::new(0, 0),
                    },
                )
            }
            #[unsafe(method(accessibilityColumnIndexRange))]
            fn accessibilityColumnIndexRange(&self) -> NSRange {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityColumnIndexRange",
                    || match self.node().map(|n| n.role) {
                        Some(AccessibilityRole::TableCell { column, .. }) => {
                            NSRange::new(column, 1)
                        }
                        _ => NSRange::new(0, 0),
                    },
                )
            }
            #[unsafe(method(accessibilitySortDirection))]
            fn accessibilitySortDirection(&self) -> objc2_app_kit::NSAccessibilitySortDirection {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilitySortDirection",
                    || {
                        use super::AccessibilitySortDirection as D;
                        match self.node().map(|n| n.role) {
                            Some(AccessibilityRole::TableColumnHeader {
                                sort: Some(D::Ascending),
                                ..
                            }) => objc2_app_kit::NSAccessibilitySortDirection::Ascending,
                            Some(AccessibilityRole::TableColumnHeader {
                                sort: Some(D::Descending),
                                ..
                            }) => objc2_app_kit::NSAccessibilitySortDirection::Descending,
                            _ => objc2_app_kit::NSAccessibilitySortDirection::Unknown,
                        }
                    },
                )
            }
            #[unsafe(method_id(accessibilityRows))]
            fn accessibilityRows(&self) -> Retained<NSArray> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityRows", || {
                    self.collection_rows()
                })
            }
            #[unsafe(method_id(accessibilityVisibleRows))]
            fn accessibilityVisibleRows(&self) -> Retained<NSArray> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityVisibleRows",
                    || self.collection_rows(),
                )
            }
            #[unsafe(method_id(accessibilitySelectedRows))]
            fn accessibilitySelectedRows(&self) -> Retained<NSArray> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilitySelectedRows",
                    || {
                        self.collection_elements(|n| {
                            n.selected
                                && matches!(
                                    n.role,
                                    AccessibilityRole::TreeItem { .. }
                                        | AccessibilityRole::TableRow { .. }
                                )
                        })
                    },
                )
            }
            #[unsafe(method_id(accessibilityColumns))]
            fn accessibilityColumns(&self) -> Retained<NSArray> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityColumns", || {
                    self.collection_elements(|n| {
                        matches!(n.role, AccessibilityRole::TableColumn { .. })
                    })
                })
            }
            #[unsafe(method_id(accessibilityVisibleColumns))]
            fn accessibilityVisibleColumns(&self) -> Retained<NSArray> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityVisibleColumns",
                    || {
                        self.collection_elements(|n| {
                            matches!(n.role, AccessibilityRole::TableColumn { .. })
                        })
                    },
                )
            }
            #[unsafe(method_id(accessibilityColumnHeaderUIElements))]
            fn accessibilityColumnHeaderUIElements(&self) -> Retained<NSArray> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityColumnHeaderUIElements",
                    || {
                        self.collection_elements(|n| {
                            matches!(n.role, AccessibilityRole::TableColumnHeader { .. })
                        })
                    },
                )
            }
            #[unsafe(method_id(accessibilityDisclosedRows))]
            fn accessibilityDisclosedRows(&self) -> Retained<NSArray> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityDisclosedRows",
                    || self.elements_for_parent(Some(self.ivars().key)),
                )
            }
            #[unsafe(method_id(accessibilityDisclosedByRow))]
            fn accessibilityDisclosedByRow(&self) -> Option<Retained<objc2::runtime::AnyObject>> {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityDisclosedByRow",
                    || self.disclosed_by_row(),
                )
            }

            #[unsafe(method_id(accessibilityMinValue))]
            fn accessibilityMinValue(&self) -> Option<Retained<objc2_foundation::NSNumber>> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityMinValue", || {
                    match self.node().map(|n| n.role) {
                        Some(
                            AccessibilityRole::Slider(range)
                            | AccessibilityRole::Splitter(range)
                            | AccessibilityRole::ProgressIndicator(Some(range)),
                        ) => Some(objc2_foundation::NSNumber::new_f64(range.minimum())),
                        _ => None,
                    }
                })
            }
            #[unsafe(method_id(accessibilityMaxValue))]
            fn accessibilityMaxValue(&self) -> Option<Retained<objc2_foundation::NSNumber>> {
                crate::ffi_boundary("NativeAccessibilityElement::accessibilityMaxValue", || {
                    match self.node().map(|n| n.role) {
                        Some(
                            AccessibilityRole::Slider(range)
                            | AccessibilityRole::Splitter(range)
                            | AccessibilityRole::ProgressIndicator(Some(range)),
                        ) => Some(objc2_foundation::NSNumber::new_f64(range.maximum())),
                        _ => None,
                    }
                })
            }
            #[unsafe(method(accessibilityPerformIncrement))]
            fn accessibilityPerformIncrement(&self) -> bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityPerformIncrement",
                    || {
                        self.node().is_some_and(|n| {
                            matches!(
                                n.role,
                                AccessibilityRole::Slider(_) | AccessibilityRole::Splitter(_)
                            ) && !n.read_only
                        }) && self.dispatch(AccessibilityAction::Increment)
                    },
                )
            }
            #[unsafe(method(accessibilityPerformDecrement))]
            fn accessibilityPerformDecrement(&self) -> bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityPerformDecrement",
                    || {
                        self.node().is_some_and(|n| {
                            matches!(
                                n.role,
                                AccessibilityRole::Slider(_) | AccessibilityRole::Splitter(_)
                            ) && !n.read_only
                        }) && self.dispatch(AccessibilityAction::Decrement)
                    },
                )
            }

            #[unsafe(method(accessibilityPerformPress))]
            fn accessibilityPerformPress(&self) -> bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityPerformPress",
                    || {
                        self.node()
                            .is_some_and(|node| Self::is_pressable(node.role))
                            && self.dispatch(AccessibilityAction::Press)
                    },
                )
            }

            #[unsafe(method(accessibilityPerformShowMenu))]
            fn accessibilityPerformShowMenu(&self) -> bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::accessibilityPerformShowMenu",
                    || {
                        self.node().is_some_and(|node| node.can_show_menu)
                            && self.dispatch(AccessibilityAction::ShowMenu)
                    },
                )
            }

            #[unsafe(method(setAccessibilityValue:))]
            unsafe fn accessibilitySetValue(&self, value: Option<&objc2::runtime::AnyObject>) {
                crate::ffi_boundary("NativeAccessibilityElement::setAccessibilityValue:", || {
                    let Some((_, node)) = self.shared_and_node() else {
                        return;
                    };
                    if !node.enabled || node.read_only {
                        return;
                    }
                    if matches!(
                        node.role,
                        AccessibilityRole::Slider(_) | AccessibilityRole::Splitter(_)
                    ) {
                        if let Some(value) = value
                            .and_then(|v| v.downcast_ref::<objc2_foundation::NSNumber>())
                            .map(|v| v.as_f64())
                            .filter(|v| v.is_finite())
                        {
                            self.dispatch(AccessibilityAction::SetValue(value.to_string()));
                        }
                        return;
                    }
                    if !matches!(
                        node.role,
                        AccessibilityRole::TextField
                            | AccessibilityRole::SearchField
                            | AccessibilityRole::TextArea
                            | AccessibilityRole::ComboBox
                    ) {
                        return;
                    }
                    if let Some(value) = value.and_then(|value| value.downcast_ref::<NSString>()) {
                        self.dispatch(AccessibilityAction::SetValue(value.to_string()));
                    }
                });
            }

            #[unsafe(method(setAccessibilityFocused:))]
            fn accessibilitySetFocused(&self, focused: bool) {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::setAccessibilityFocused:",
                    || {
                        self.trace_text(&format!("set-focus {focused}"));
                        if focused
                            && self
                                .node()
                                .is_some_and(|node| Self::is_focusable(node.role))
                        {
                            self.dispatch(AccessibilityAction::Focus);
                        }
                    },
                );
            }

            #[unsafe(method(isAccessibilitySelectorAllowed:))]
            fn accessibility_is_selector_allowed(
                &self,
                selector: objc2::runtime::Sel,
            ) -> objc2::runtime::Bool {
                crate::ffi_boundary(
                    "NativeAccessibilityElement::isAccessibilitySelectorAllowed:",
                    || {
                        let Some(node) = self.node() else {
                            return objc2::runtime::Bool::NO;
                        };
                        if matches!(
                            node.role,
                            AccessibilityRole::TextField
                                | AccessibilityRole::SearchField
                                | AccessibilityRole::TextArea
                                | AccessibilityRole::ComboBox
                        ) {
                            self.trace_text(&format!(
                                "allowed-query {}",
                                selector.name().to_string_lossy()
                            ));
                        }
                        if selector == sel!(isAccessibilityRequired) {
                            return objc2::runtime::Bool::YES;
                        }
                        if selector == sel!(setAccessibilityRequired:) {
                            return objc2::runtime::Bool::NO;
                        }
                        let disclosure = matches!(node.role, AccessibilityRole::TreeItem { .. });
                        let attribute = if selector == sel!(accessibilityLineForIndex:)
                            || selector == sel!(accessibilityRangeForLine:)
                            || selector == sel!(accessibilityInsertionPointLineNumber)
                            || selector == sel!(accessibilityFrameForRange:)
                            || selector == sel!(accessibilityRangeForIndex:)
                            || selector == sel!(accessibilityRangeForPosition:)
                            || selector == sel!(accessibilityVisibleCharacterRange)
                        {
                            Some(self.text_layout().is_some())
                        } else if selector == sel!(accessibilityAttributedStringForRange:)
                            || selector == sel!(accessibilitySelectedTextRanges)
                        {
                            Some(
                                matches!(
                                    node.role,
                                    AccessibilityRole::TextField
                                        | AccessibilityRole::SearchField
                                        | AccessibilityRole::TextArea
                                        | AccessibilityRole::ComboBox
                                ) && if selector == sel!(accessibilityAttributedStringForRange:) {
                                    node.value.is_some()
                                } else {
                                    node.text_selection.is_some()
                                },
                            )
                        } else if selector == sel!(isAccessibilityExpanded) {
                            Some(node.expanded.is_some())
                        } else if selector == sel!(isAccessibilityDisclosed) {
                            Some(disclosure && node.expanded.is_some())
                        } else if selector == sel!(accessibilityDisclosureLevel)
                            || selector == sel!(accessibilityDisclosedByRow)
                            || selector == sel!(accessibilityDisclosedRows)
                        {
                            Some(disclosure)
                        } else if selector == sel!(accessibilityRows)
                            || selector == sel!(accessibilityVisibleRows)
                        {
                            Some(matches!(
                                node.role,
                                AccessibilityRole::Tree
                                    | AccessibilityRole::Table
                                    | AccessibilityRole::TableColumn { .. }
                            ))
                        } else if selector == sel!(accessibilityColumns)
                            || selector == sel!(accessibilityVisibleColumns)
                            || selector == sel!(accessibilityColumnHeaderUIElements)
                            || selector == sel!(accessibilitySelectedRows)
                        {
                            Some(matches!(
                                node.role,
                                AccessibilityRole::Tree
                                    | AccessibilityRole::Table
                                    | AccessibilityRole::TableColumn { .. }
                            ))
                        } else if selector == sel!(accessibilityIndex) {
                            Some(matches!(
                                node.role,
                                AccessibilityRole::TableColumn { .. }
                                    | AccessibilityRole::TableColumnHeader { .. }
                                    | AccessibilityRole::TableRow { .. }
                            ))
                        } else if selector == sel!(accessibilitySortDirection) {
                            Some(matches!(
                                node.role,
                                AccessibilityRole::TableColumnHeader { .. }
                            ))
                        } else if selector == sel!(accessibilityRowIndexRange)
                            || selector == sel!(accessibilityColumnIndexRange)
                        {
                            Some(matches!(node.role, AccessibilityRole::TableCell { .. }))
                        } else {
                            None
                        };
                        if let Some(allowed) = attribute {
                            return objc2::runtime::Bool::new(allowed);
                        }
                        let mutation = selector == sel!(setAccessibilityExpanded:)
                            || selector == sel!(setAccessibilityDisclosed:)
                            || selector == sel!(accessibilityPerformPress)
                            || selector == sel!(accessibilityPerformShowMenu)
                            || selector == sel!(setAccessibilityValue:)
                            || selector == sel!(setAccessibilitySelectedText:)
                            || selector == sel!(setAccessibilitySelectedTextRange:)
                            || selector == sel!(setAccessibilitySelectedTextRanges:)
                            || selector == sel!(setAccessibilityFocused:)
                            || selector == sel!(accessibilityPerformIncrement)
                            || selector == sel!(accessibilityPerformDecrement);
                        if !mutation {
                            return unsafe {
                                msg_send![super(self), isAccessibilitySelectorAllowed: selector]
                            };
                        }
                        let allowed = self.node().is_some_and(|node| {
                            node.enabled
                                && Self::collection_has_action_geometry(&node)
                                && (((selector == sel!(setAccessibilityExpanded:)
                                    && Self::supports_set_expanded(&node))
                                    || (selector == sel!(setAccessibilityDisclosed:)
                                        && matches!(
                                            node.role,
                                            AccessibilityRole::TreeItem { .. }
                                        )
                                        && node.expanded.is_some()))
                                    || (selector == sel!(accessibilityPerformPress)
                                        && Self::is_pressable(node.role))
                                    || (selector == sel!(accessibilityPerformShowMenu)
                                        && node.can_show_menu)
                                    || (selector == sel!(setAccessibilityValue:)
                                        && matches!(
                                            node.role,
                                            AccessibilityRole::TextField
                                                | AccessibilityRole::SearchField
                                                | AccessibilityRole::TextArea
                                                | AccessibilityRole::ComboBox
                                                | AccessibilityRole::Slider(_)
                                                | AccessibilityRole::Splitter(_)
                                        )
                                        && !node.read_only)
                                    || (selector == sel!(setAccessibilitySelectedText:)
                                        && matches!(
                                            node.role,
                                            AccessibilityRole::TextField
                                                | AccessibilityRole::SearchField
                                                | AccessibilityRole::TextArea
                                                | AccessibilityRole::ComboBox
                                        )
                                        && !node.read_only)
                                    || ((selector == sel!(accessibilityPerformIncrement)
                                        || selector == sel!(accessibilityPerformDecrement))
                                        && matches!(
                                            node.role,
                                            AccessibilityRole::Slider(_)
                                                | AccessibilityRole::Splitter(_)
                                        )
                                        && !node.read_only)
                                    || ((selector == sel!(setAccessibilitySelectedTextRange:)
                                        || selector == sel!(setAccessibilitySelectedTextRanges:))
                                        && matches!(
                                            node.role,
                                            AccessibilityRole::TextField
                                                | AccessibilityRole::SearchField
                                                | AccessibilityRole::TextArea
                                                | AccessibilityRole::ComboBox
                                        )
                                        && node.text_selection.is_some())
                                    || (selector == sel!(setAccessibilityFocused:)
                                        && Self::is_focusable(node.role)))
                        });
                        objc2::runtime::Bool::new(allowed)
                    },
                )
            }
        }
    );

    impl NativeAccessibilityElement {
        fn native_range(range: Option<std::ops::Range<usize>>) -> NSRange {
            range.map_or(NSRange::new(isize::MAX as usize, 0), |r| {
                NSRange::new(r.start, r.len())
            })
        }

        // Explicit opt-in native diagnostic; no event synthesis or polling.
        fn trace_text(&self, detail: &str) {
            static TRACE_AX: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *TRACE_AX.get_or_init(|| std::env::var_os("TEKESUI_TRACE_AX").is_some()) {
                eprintln!(
                    "TEKESUI_AX component={} part={:?} {detail}",
                    self.ivars().key.component,
                    self.ivars().key.part
                );
            }
        }

        pub(super) fn boolean_accessibility_value(node: &AccessibilityNode) -> Option<i32> {
            match node.role {
                AccessibilityRole::Checkbox if node.value.as_deref() == Some("mixed") => Some(-1),
                AccessibilityRole::Switch
                | AccessibilityRole::Checkbox
                | AccessibilityRole::RadioButton
                | AccessibilityRole::Tab => Some(i32::from(node.selected)),
                _ => None,
            }
        }

        pub(super) fn supports_set_expanded(node: &AccessibilityNode) -> bool {
            matches!(
                node.role,
                AccessibilityRole::TreeItem { .. }
                    | AccessibilityRole::ComboBox
                    | AccessibilityRole::PopUpButton
                    | AccessibilityRole::MenuButton
            ) && node.expanded.is_some()
        }

        pub(super) fn is_pressable(role: AccessibilityRole) -> bool {
            matches!(
                role,
                AccessibilityRole::Button
                    | AccessibilityRole::Link
                    | AccessibilityRole::ComboBox
                    | AccessibilityRole::Switch
                    | AccessibilityRole::Checkbox
                    | AccessibilityRole::RadioButton
                    | AccessibilityRole::Tab
                    | AccessibilityRole::MenuButton
                    | AccessibilityRole::PopUpButton
                    | AccessibilityRole::MenuItem
                    | AccessibilityRole::ListItem
                    | AccessibilityRole::TreeItem { .. }
                    | AccessibilityRole::TableRow { .. }
                    | AccessibilityRole::TableColumnHeader { .. }
            )
        }

        fn collection_has_action_geometry(node: &AccessibilityNode) -> bool {
            !matches!(
                node.role,
                AccessibilityRole::Tree
                    | AccessibilityRole::TreeItem { .. }
                    | AccessibilityRole::Table
                    | AccessibilityRole::TableColumn { .. }
                    | AccessibilityRole::TableColumnHeader { .. }
                    | AccessibilityRole::TableRow { .. }
                    | AccessibilityRole::TableCell { .. }
            ) || (node.frame.size.width > 0.0 && node.frame.size.height > 0.0)
        }

        pub(super) fn is_focusable(role: AccessibilityRole) -> bool {
            matches!(
                role,
                AccessibilityRole::Slider(_)
                    | AccessibilityRole::Splitter(_)
                    | AccessibilityRole::Button
                    | AccessibilityRole::Link
                    | AccessibilityRole::Switch
                    | AccessibilityRole::Checkbox
                    | AccessibilityRole::RadioButton
                    | AccessibilityRole::Tab
                    | AccessibilityRole::TextField
                    | AccessibilityRole::SearchField
                    | AccessibilityRole::TextArea
                    | AccessibilityRole::ComboBox
                    | AccessibilityRole::MenuButton
                    | AccessibilityRole::PopUpButton
                    | AccessibilityRole::MenuItem
                    | AccessibilityRole::ListItem
                    | AccessibilityRole::TreeItem { .. }
                    | AccessibilityRole::TableRow { .. }
                    | AccessibilityRole::TableColumnHeader { .. }
                    | AccessibilityRole::Dialog
            )
        }

        fn shared_and_node(&self) -> Option<(Rc<Shared>, AccessibilityNode)> {
            let shared = self.ivars().shared.upgrade()?;
            if shared.is_inactive_surface() {
                return None;
            }
            if shared
                .content_geometry
                .borrow()
                .as_ref()
                .is_some_and(|p| !p.is_current())
            {
                return None;
            }
            let current = shared
                .accessibility_elements
                .borrow()
                .get(&self.ivars().key)
                .cloned()?;
            if !std::ptr::eq(self, current.as_ref()) {
                return None;
            }
            let node = shared
                .accessibility_nodes
                .snapshot()
                .find(self.ivars().key)?
                .clone();
            Some((shared, node))
        }

        fn text_layout(&self) -> Option<super::AccessibilityTextLayout> {
            let (shared, node) = self.shared_and_node()?;
            if !matches!(
                node.role,
                AccessibilityRole::TextField
                    | AccessibilityRole::SearchField
                    | AccessibilityRole::TextArea
                    | AccessibilityRole::ComboBox
            ) {
                return None;
            }
            let layout = shared
                .accessibility_text_layouts
                .borrow()
                .get(&node.key)?
                .clone();
            (node.value.as_deref() == Some(layout.state.text.as_str()) && layout.is_valid())
                .then_some(layout)
        }

        fn node(&self) -> Option<AccessibilityNode> {
            self.shared_and_node().map(|(_, n)| n)
        }

        fn dispatch(&self, action: AccessibilityAction) -> bool {
            let Some((shared, node)) = self.shared_and_node() else {
                return false;
            };
            if shared.is_inactive_surface()
                || !node.enabled
                || !Self::collection_has_action_geometry(&node)
            {
                return false;
            }
            shared.dispatch(Event::Accessibility {
                target: node.key,
                action,
            });
            true
        }

        fn collection_rows(&self) -> Retained<NSArray> {
            let Some(owner) = self.node() else {
                return NSArray::new();
            };
            let column = match owner.role {
                AccessibilityRole::TableColumn { index } => Some(index),
                _ => None,
            };
            self.collection_elements(|n| {
                if let Some(col) = column {
                    matches!(n.role, AccessibilityRole::TableCell { column, .. } if column == col)
                } else {
                    matches!(
                        n.role,
                        AccessibilityRole::TreeItem { .. } | AccessibilityRole::TableRow { .. }
                    )
                }
            })
        }
        fn disclosed_by_row(&self) -> Option<Retained<objc2::runtime::AnyObject>> {
            let (shared, node) = self.shared_and_node()?;
            let parent = node.parent?;
            if shared
                .accessibility_nodes
                .snapshot()
                .find(parent)
                .is_none_or(|n| !matches!(n.role, AccessibilityRole::TreeItem { .. }))
            {
                return None;
            }
            shared
                .accessibility_elements
                .borrow()
                .get(&parent)
                .cloned()
                .map(Into::into)
        }

        // All table/outline relationships use the currently accepted snapshot
        // and cached native objects, retaining the existing stale-object fence.
        fn collection_elements(
            &self,
            predicate: impl Fn(&AccessibilityNode) -> bool,
        ) -> Retained<NSArray> {
            let Some((shared, owner)) = self.shared_and_node() else {
                return NSArray::new();
            };
            let snapshot = shared.accessibility_nodes.snapshot();
            let nodes = &snapshot.nodes;
            let root = |mut key: AccessibilityKey| {
                for _ in 0..nodes.len() {
                    let n = snapshot.find(key)?;
                    if matches!(n.role, AccessibilityRole::Table | AccessibilityRole::Tree) {
                        return Some(key);
                    }
                    key = n.parent?;
                }
                None
            };
            let Some(owner_root) = root(owner.key) else {
                return NSArray::new();
            };
            let cache = shared.accessibility_elements.borrow();
            let elements: Vec<Retained<objc2::runtime::AnyObject>> = nodes
                .iter()
                .filter(|n| predicate(n) && root(n.key) == Some(owner_root))
                .filter_map(|n| cache.get(&n.key).cloned().map(Into::into))
                .collect();
            drop(cache);
            drop(snapshot);
            NSArray::from_retained_slice(&elements)
        }

        fn elements_for_parent(&self, parent: Option<AccessibilityKey>) -> Retained<NSArray> {
            let Some((shared, _)) = self.shared_and_node() else {
                return NSArray::new();
            };
            elements_for_parent(&shared, parent)
        }

        pub(crate) fn new(
            mtm: MainThreadMarker,
            shared: &Rc<Shared>,
            key: AccessibilityKey,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(ElementIvars {
                shared: Rc::downgrade(shared),
                key,
            });
            // SAFETY: NSAccessibilityElement inherits NSObject's init initializer.
            unsafe { msg_send![super(this), init] }
        }
    }

    pub(crate) fn elements_for_parent(
        shared: &Rc<Shared>,
        parent: Option<AccessibilityKey>,
    ) -> Retained<NSArray> {
        if shared.is_inactive_surface() {
            return NSArray::new();
        }
        if shared
            .content_geometry
            .borrow()
            .as_ref()
            .is_some_and(|p| !p.is_current())
        {
            return NSArray::new();
        }
        let elements: Vec<Retained<objc2::runtime::AnyObject>> = {
            let cache = shared.accessibility_elements.borrow();
            let snapshot = shared.accessibility_nodes.snapshot();
            snapshot
                .children_of(parent)
                .iter()
                .filter_map(|k| cache.get(k).cloned().map(Into::into))
                .collect()
        };
        NSArray::from_retained_slice(&elements)
    }

    pub(crate) use NativeAccessibilityElement as Element;
}

#[cfg(target_os = "macos")]
pub(crate) use native::Element as NativeAccessibilityElement;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Point, Size};
    use crate::placement::Rect;

    #[test]
    fn text_selection_snapshots_reject_split_surrogates_and_non_text_owners() {
        for role in [
            AccessibilityRole::TextField,
            AccessibilityRole::TextArea,
            AccessibilityRole::ComboBox,
        ] {
            let mut n = node(1, None, None);
            n.role = role;
            n.value = Some("A😀中".into());
            n.text_selection = Some(1..3);
            assert!(validate_accessibility_nodes(&[n.clone()]));
            assert_eq!(text_in_range("A😀中", 1..3), Some("😀"));
            assert_eq!(text_in_range("A😀中", 1..2), None);
            assert_eq!(text_in_range("A😀中", 2..2), None);
            n.text_selection = Some(2..3);
            assert!(!validate_accessibility_nodes(&[n.clone()]));
            n.text_selection = Some(1..3);
            n.role = AccessibilityRole::Button;
            assert!(!validate_accessibility_nodes(&[n.clone()]));
            n.role = role;
            n.text_selection = Some(0..usize::MAX);
            assert!(!validate_accessibility_nodes(&[n]));
        }
    }

    #[test]
    fn slider_domains_and_numeric_snapshot_values_are_finite_and_bounded() {
        for (min, max) in [(f64::NAN, 100.), (0., f64::INFINITY), (10., 0.)] {
            assert!(AccessibilityRange::new(min, max).is_none());
        }
        let domain = AccessibilityRange::new(0., 100.).unwrap();
        assert_eq!(domain, domain);
        let mut n = node(1, None, None);
        n.role = AccessibilityRole::Slider(domain);
        for value in ["0", "50", "100"] {
            n.value = Some(value.into());
            assert!(validate_accessibility_nodes(&[n.clone()]));
        }
        for value in ["NaN", "inf", "-1", "101", "not numeric"] {
            n.value = Some(value.into());
            assert!(!validate_accessibility_nodes(&[n.clone()]));
        }
        n.value = None;
        assert!(!validate_accessibility_nodes(&[n]));
        assert!(AccessibilityRange::new(5., 5.).is_some());
        let mut splitter = node(2, None, None);
        splitter.role = AccessibilityRole::Splitter(domain);
        for value in ["0", "50", "100"] {
            splitter.value = Some(value.into());
            assert!(validate_accessibility_nodes(&[splitter.clone()]));
        }
        for value in ["NaN", "inf", "-1", "101", "not numeric"] {
            splitter.value = Some(value.into());
            assert!(!validate_accessibility_nodes(&[splitter.clone()]));
        }
    }

    #[test]
    fn progress_snapshots_distinguish_readonly_known_and_indeterminate_values() {
        let mut n = node(1, None, None);
        n.role = AccessibilityRole::ProgressIndicator(AccessibilityRange::new(0., 100.));
        n.read_only = true;
        for value in ["0", "45", "100"] {
            n.value = Some(value.into());
            assert!(validate_accessibility_nodes(&[n.clone()]));
        }
        for value in [
            None,
            Some("NaN"),
            Some("inf"),
            Some("-1"),
            Some("101"),
            Some("45%"),
        ] {
            n.value = value.map(str::to_owned);
            assert!(!validate_accessibility_nodes(&[n.clone()]));
        }
        n.value = Some("45".into());
        n.read_only = false;
        assert!(!validate_accessibility_nodes(&[n.clone()]));
        n.read_only = true;
        n.focused = true;
        assert!(!validate_accessibility_nodes(&[n.clone()]));
        n.focused = false;
        n.role = AccessibilityRole::ProgressIndicator(None);
        assert!(!validate_accessibility_nodes(&[n.clone()]));
        n.value = None;
        assert!(validate_accessibility_nodes(&[n]));
    }

    #[test]
    fn image_snapshot_rejects_blank_alt_and_text_capabilities_as_a_whole() {
        let mut image = node(
            2,
            None,
            Some(AccessibilityKey {
                component: 1,
                part: None,
            }),
        );
        image.role = AccessibilityRole::Image;
        image.label = "Chart summary".into();
        let mut prefix = node(1, None, None);
        prefix.role = AccessibilityRole::StaticText;
        prefix.label = "prefix".into();
        assert_eq!(
            accept_accessibility_nodes(vec![prefix.clone(), image.clone()]),
            vec![prefix.clone(), image.clone()]
        );

        for blank in ["", " \t\n"] {
            let mut invalid = image.clone();
            invalid.label = blank.into();
            assert!(accept_accessibility_nodes(vec![prefix.clone(), invalid]).is_empty());
        }

        let mut text_owner = image.clone();
        text_owner.text_selection = Some(0..0);
        assert!(accept_accessibility_nodes(vec![prefix.clone(), text_owner]).is_empty());
        let mut valued = image;
        valued.value = Some("not image alt".into());
        assert!(accept_accessibility_nodes(vec![prefix, valued]).is_empty());
    }

    fn node(
        component: u64,
        part: Option<usize>,
        parent: Option<AccessibilityKey>,
    ) -> AccessibilityNode {
        AccessibilityNode {
            key: AccessibilityKey { component, part },
            parent,
            role: AccessibilityRole::Group,
            frame: Rect {
                origin: Point::default(),
                size: Size {
                    width: 10.0,
                    height: 10.0,
                },
            },
            label: String::new(),
            value: None,
            description: None,
            enabled: true,
            focused: false,
            selected: false,
            expanded: None,
            invalid: false,
            required: false,
            text_selection: None,
            read_only: false,
            can_show_menu: false,
        }
    }

    fn large_ax_tree() -> Vec<AccessibilityNode> {
        let mut nodes = vec![node(2, None, None), node(1, None, None)];
        for i in (0..4096).rev() {
            let parent = nodes[i % 2].key;
            nodes.push(node(3, Some(i), Some(parent)));
        }
        nodes
    }

    #[test]
    fn accessibility_snapshot_indexes_follow_republication_and_clear() {
        let store = AccessibilityNodes::default();
        let nodes = large_ax_tree();
        assert!(validate_accessibility_nodes(&nodes));
        let first = nodes[0].key;
        let second = nodes[1].key;
        let last = nodes.last().unwrap().key;
        store.replace(nodes);
        {
            let snapshot = store.snapshot();
            assert!(snapshot.positions.get().is_none());
            assert_eq!(snapshot.children_of(None), &[first, second]);
            assert!(snapshot.children.get().is_none());
            for node in &snapshot.nodes {
                assert_eq!(snapshot.find(node.key), Some(node));
            }
            for parent in [first, second, last] {
                let expected: Vec<_> = snapshot
                    .nodes
                    .iter()
                    .filter(|n| n.parent == Some(parent))
                    .map(|n| n.key)
                    .collect();
                assert_eq!(snapshot.children_of(Some(parent)), expected);
            }
        }
        let mut moved = node(last.component, last.part, Some(second));
        moved.label = "updated".into();
        let old = store.replace(vec![node(1, None, None), moved.clone()]);
        assert_eq!(old.len(), 4098);
        {
            let snapshot = store.snapshot();
            assert_eq!(snapshot.find(last), Some(&moved));
            assert_eq!(snapshot.find(first), None);
            assert_eq!(snapshot.children_of(None), &[second]);
            assert_eq!(snapshot.children_of(Some(second)), &[last]);
            assert!(snapshot.children_of(Some(first)).is_empty());
        }
        store.borrow_mut().clear();
        assert!(store.borrow().is_empty());
        let snapshot = store.snapshot();
        assert_eq!(snapshot.find(last), None);
        assert!(snapshot.children_of(None).is_empty());
        assert!(snapshot.children_of(Some(second)).is_empty());
    }

    #[test]
    #[ignore = "manual AX lookup comparison, no timing threshold"]
    fn accessibility_snapshot_lookup_comparison() {
        use std::hint::black_box;
        use std::time::Instant;

        let store = AccessibilityNodes::default();
        store.replace(large_ax_tree());
        let snapshot = store.snapshot();
        let nodes = &snapshot.nodes;
        let start = Instant::now();
        let linear: Vec<_> = nodes
            .iter()
            .map(|query| {
                let key = black_box(query.key);
                let found = nodes.iter().find(|n| n.key == key);
                let children: Vec<_> = nodes
                    .iter()
                    .filter(|n| n.parent == Some(key))
                    .map(|n| n.key)
                    .collect();
                (found, children)
            })
            .collect();
        let scan = start.elapsed();
        for pass in ["cold", "warm"] {
            let start = Instant::now();
            let indexed: Vec<_> = nodes
                .iter()
                .map(|query| {
                    let key = black_box(query.key);
                    (snapshot.find(key), snapshot.children_of(Some(key)).to_vec())
                })
                .collect();
            let elapsed = start.elapsed();
            assert_eq!(linear, indexed);
            eprintln!(
                "AX nodes={} linear={scan:?} indexed_{pass}={elapsed:?}",
                nodes.len()
            );
        }
    }

    fn shaped_text() -> AccessibilityTextLayout {
        use crate::event::{Point, Size, TextInputState};
        AccessibilityTextLayout {
            state: TextInputState {
                text: "A😀中\nZ".into(),
                caret_index: 5,
                selection: 5..5,
                carets: vec![
                    (0, 10., 20.),
                    (1, 20., 20.),
                    (3, 40., 20.),
                    (3, 10., 40.),
                    (4, 20., 40.),
                    (5, 20., 40.),
                    (5, 10., 60.),
                    (6, 20., 60.),
                ]
                .into_iter()
                .map(|(i, x, y)| {
                    (
                        i,
                        Point { x, y },
                        Size {
                            width: 1.,
                            height: 20.,
                        },
                    )
                })
                .collect(),
                ..Default::default()
            },
            lines: vec![0..3, 3..5, 5..6],
        }
    }

    #[test]
    fn shaped_ax_lines_include_soft_wrap_and_newline_in_utf16() {
        let l = shaped_text();
        assert!(l.is_valid());
        assert_eq!(l.line_for_index(0), Some(0));
        assert_eq!(l.line_for_index(2), None, "inside surrogate pair");
        assert_eq!(l.line_for_index(3), Some(1), "downstream soft wrap");
        assert_eq!(l.range_for_line(1), Some(3..5));
        assert_eq!(l.line_for_index(6), Some(2));
        assert_eq!(l.line_for_index(7), None);
        assert_eq!(l.range_for_line(3), None);
    }

    #[test]
    fn shaped_ax_geometry_uses_downstream_line_and_multiline_bounds() {
        let l = shaped_text();
        let r = l.frame_for_range(3..6).unwrap();
        assert_eq!(r.origin, crate::event::Point { x: 10., y: 40. });
        assert_eq!(r.size.width, 10.);
        assert_eq!(r.size.height, 40.);
        assert_eq!(l.frame_for_range(3..3).unwrap().origin.y, 40.);
        assert!(l.frame_for_range(2..3).is_none());
        assert!(l.frame_for_range(3..7).is_none());
    }

    #[test]
    fn shaped_ax_rejects_partial_or_malformed_layouts() {
        let mut l = shaped_text();
        l.lines.remove(0);
        assert!(!l.is_valid());
        l = shaped_text();
        l.lines[1] = 2..5;
        assert!(!l.is_valid());
        l = shaped_text();
        l.state.carets[0].1.x = f64::NAN;
        assert!(!l.is_valid());
        l = shaped_text();
        l.lines.clear();
        assert!(!l.is_valid());
    }

    #[test]
    fn ax_character_queries_reuse_shaped_graphemes_including_surrogate_indices() {
        let layout = shaped_text();
        assert_eq!(layout.range_for_index(2), Some(1..3));
        assert_eq!(layout.range_for_index(3), Some(3..4));
        assert_eq!(layout.range_for_index(6), Some(6..6));
        assert_eq!(layout.range_for_index(7), None);
        let mut partial = layout;
        partial.state.carets.clear();
        assert_eq!(partial.range_for_index(0), None);
    }

    #[test]
    fn ax_visible_range_uses_actual_lines_not_the_focused_caret_or_horizontal_clip() {
        use crate::{Point, Rect, Size};
        let layout = shaped_text();
        let viewport = Rect {
            origin: Point { x: 999., y: 40. },
            size: Size {
                width: 1.,
                height: 20.,
            },
        };
        assert_eq!(layout.visible_range(viewport), Some(3..5));
        assert_eq!(
            layout.visible_range(Rect {
                origin: Point { x: 0., y: 39. },
                ..viewport
            }),
            Some(0..5)
        );
        assert_eq!(
            layout.visible_range(Rect {
                origin: Point { x: 0., y: 80. },
                ..viewport
            }),
            None
        );
    }

    #[test]
    fn ax_point_queries_use_real_visual_intervals_and_reject_absent_glyphs() {
        use crate::Point;
        let layout = shaped_text();
        assert_eq!(
            layout.range_for_position(Point { x: 25., y: 25. }),
            Some(1..3)
        );
        assert_eq!(
            layout.range_for_position(Point { x: 15., y: 45. }),
            Some(3..4)
        );
        assert_eq!(layout.range_for_position(Point { x: 100., y: 45. }), None);
        assert_eq!(
            layout.range_for_position(Point {
                x: f64::NAN,
                y: 45.
            }),
            None
        );
        let mut rtl = layout;
        for caret in &mut rtl.state.carets {
            caret.1.x = 100. - caret.1.x;
        }
        assert_eq!(rtl.range_for_position(Point { x: 75., y: 25. }), Some(1..3));
    }

    #[test]
    fn shaped_ax_empty_and_trailing_empty_lines_are_addressable() {
        let mut l = shaped_text();
        l.lines.push(6..6);
        assert_eq!(l.line_for_index(6), Some(3));
        l.state.text.clear();
        l.state.carets.clear();
        l.lines.clear();
        l.lines.push(0..0);
        assert!(l.is_valid());
        assert_eq!(l.line_for_index(0), Some(0));
        assert_eq!(l.range_for_line(0), Some(0..0));
        assert!(l.frame_for_range(0..0).is_none(), "no invented geometry");
    }

    #[test]
    fn snapshot_validator_accepts_forest_and_rejects_bad_links() {
        let root = AccessibilityKey {
            component: 1,
            part: None,
        };
        assert!(validate_accessibility_nodes(&[
            node(1, None, None),
            node(2, Some(0), Some(root))
        ]));
        assert!(!validate_accessibility_nodes(&[
            node(1, None, None),
            node(1, None, None)
        ]));
        assert!(!validate_accessibility_nodes(&[node(
            1,
            None,
            Some(AccessibilityKey {
                component: 9,
                part: None
            })
        )]));
    }

    #[test]
    fn snapshot_validator_rejects_cycles_and_invalid_frames() {
        let a = AccessibilityKey {
            component: 1,
            part: None,
        };
        let b = AccessibilityKey {
            component: 2,
            part: None,
        };
        assert!(!validate_accessibility_nodes(&[
            node(1, None, Some(b)),
            node(2, None, Some(a))
        ]));
        let mut bad_frame = node(1, None, None);
        bad_frame.frame.size.width = f64::INFINITY;
        assert!(!validate_accessibility_nodes(&[bad_frame]));
        let mut zero_frame = node(1, None, None);
        zero_frame.frame.size.height = 0.0;
        assert!(!validate_accessibility_nodes(&[zero_frame]));
    }

    #[test]
    fn ax_frame_and_hit_test_support_bidi_split_carets() {
        use crate::event::{Point, Size, TextInputState};
        let layout = AccessibilityTextLayout {
            state: TextInputState {
                text: "Hello שלום".into(),
                carets: vec![
                    (0, 0., 10.),
                    (5, 32., 10.),
                    (6, 36., 10.),
                    (6, 68., 10.),
                    (7, 57., 10.),
                    (8, 50., 10.),
                    (9, 46., 10.),
                    (10, 36., 10.),
                ]
                .into_iter()
                .map(|(i, x, y)| {
                    (
                        i,
                        Point { x, y },
                        Size {
                            width: 1.,
                            height: 18.,
                        },
                    )
                })
                .collect(),
                ..Default::default()
            },
            lines: std::iter::once(0..10).collect(),
        };
        assert!(layout.is_valid());
        let first_rtl = layout.frame_for_range(6..7).unwrap();
        assert_eq!(first_rtl.origin, Point { x: 57., y: 10. });
        assert_eq!(first_rtl.size.width, 11.);
        assert_eq!(
            layout.range_for_position(Point { x: 60., y: 15. }),
            Some(6..7)
        );
        assert_eq!(
            layout.range_for_position(Point { x: 34., y: 15. }),
            Some(5..6)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn tab_and_menu_button_ax_contracts_are_supported() {
        let mut selected_tab = node(10, Some(0), None);
        selected_tab.role = AccessibilityRole::Tab;
        selected_tab.selected = true;
        selected_tab.label = "General".into();
        let mut unselected_tab = node(10, Some(1), None);
        unselected_tab.role = AccessibilityRole::Tab;
        unselected_tab.selected = false;
        unselected_tab.label = "Advanced".into();
        assert!(validate_accessibility_nodes(&[
            selected_tab.clone(),
            unselected_tab.clone()
        ]));

        assert_eq!(
            NativeAccessibilityElement::boolean_accessibility_value(&selected_tab),
            Some(1)
        );
        assert_eq!(
            NativeAccessibilityElement::boolean_accessibility_value(&unselected_tab),
            Some(0)
        );
        assert!(NativeAccessibilityElement::is_pressable(
            AccessibilityRole::Tab
        ));
        assert!(NativeAccessibilityElement::is_focusable(
            AccessibilityRole::Tab
        ));

        let mut menu_button = node(11, None, None);
        menu_button.role = AccessibilityRole::MenuButton;
        menu_button.label = "Actions".into();
        menu_button.expanded = Some(false);
        assert!(validate_accessibility_nodes(&[menu_button.clone()]));
        assert!(NativeAccessibilityElement::supports_set_expanded(
            &menu_button
        ));
        menu_button.expanded = Some(true);
        assert!(NativeAccessibilityElement::supports_set_expanded(
            &menu_button
        ));
        menu_button.expanded = None;
        assert!(!NativeAccessibilityElement::supports_set_expanded(
            &menu_button
        ));
    }
}
