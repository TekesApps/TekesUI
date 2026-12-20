#![allow(clippy::too_many_arguments)]
use super::{
    CollectionEvent, CollectionInteraction, CollectionItemLayout, CollectionLayout, control_state,
    mounted_bounds, own_clip, paint_collection_focus, row_gap, row_height_for, row_key_target,
};
use crate::{
    ButtonModel, ButtonSize, ButtonTextAlign, ButtonTextRenderer, ControlKey,
    button_typography_scale,
    extended::Tree,
    layout_view::{IconRenderer, IconView},
    paint::ButtonVariant,
};
use tekes_ui_scene::{Point, Rect, Scene};
use tekes_ui_tokens::{Palette, proposal};

/// Runtime for the existing hierarchical [`Tree`] model.
#[derive(Clone, Debug)]
pub struct TreeView {
    pub(super) layout: CollectionLayout,
    pub(super) rows: Vec<TreeContentRow>,
    pub(super) unavailable_layout: CollectionLayout,
    pub(super) accepted_identity: Option<std::sync::Arc<()>>,
    pub(super) accepted_revision: Option<u64>,
    pub(super) layout_revision: Option<u64>,
    accepted_nodes: Vec<TreeViewIdentity>,
    pub(super) keyed: bool,
    pub(super) state: CollectionInteraction,
    pub(super) disabled: bool,
    pub(super) compact: bool,
    pub(super) navigation_layout: bool,
    pub(super) navigation_selection_fill_only: bool,
    pub(super) activate_on_click: bool,
    pub(super) buttons: Vec<ButtonModel>,
    pub(super) icons: Vec<IconView>,
    icon_slots: Vec<TreeIconSlot>,
    has_children: Vec<bool>,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct TreeContentRow {
    pub(crate) id: usize,
    pub(crate) content: Rect,
    icon: Rect,
    size: tekes_ui_scene::Size,
    custom: bool,
}
#[derive(Clone, Debug)]
struct TreeViewIdentity {
    key: Option<crate::extended::TreeNodeKey>,
    incarnation: Option<u64>,
    parent: Option<usize>,
}
#[derive(Clone, Copy, Debug)]
struct TreeIconSlot {
    name: &'static str,
    frame: Rect,
    visible: Option<Rect>,
    tint: tekes_ui_tokens::Rgba,
}
impl Default for TreeView {
    fn default() -> Self {
        Self {
            layout: CollectionLayout::default(),
            rows: Vec::new(),
            unavailable_layout: CollectionLayout::default(),
            accepted_identity: None,
            accepted_revision: None,
            layout_revision: None,
            accepted_nodes: Vec::new(),
            keyed: false,
            state: CollectionInteraction {
                window_active: true,
                ..Default::default()
            },
            disabled: false,
            compact: false,
            navigation_layout: false,
            navigation_selection_fill_only: false,
            activate_on_click: false,
            buttons: Vec::new(),
            icons: Vec::new(),
            icon_slots: Vec::new(),
            has_children: Vec::new(),
        }
    }
}
impl TreeView {
    fn model_current(&self, model: &Tree) -> bool {
        self.accepted_identity
            .as_ref()
            .is_some_and(|id| std::sync::Arc::ptr_eq(id, &model.model_identity()))
            && self.accepted_revision == Some(model.model_revision())
            && model.selection_projection_current()
    }
    fn invalidate_layout(&mut self) {
        self.layout = CollectionLayout::default();
        self.rows.clear();
        self.layout_revision = None;
        self.state.captured = None;
        self.state.hovered = None;
        self.buttons.clear();
        self.icons.clear();
        self.icon_slots.clear();
        self.has_children.clear();
    }
    /// Automatic identity reconciliation; callers never need to forward deltas.
    pub fn reconcile_model(&mut self, model: &Tree) {
        if self.model_current(model) {
            return;
        }
        let same_model = self
            .accepted_identity
            .as_ref()
            .is_some_and(|id| std::sync::Arc::ptr_eq(id, &model.model_identity()));
        if model.is_keyed() || self.keyed {
            let visible = model.visible();
            let old_focus = self.state.focused;
            let mut focus = None;
            if same_model && model.is_keyed() {
                let map = |old: usize| {
                    let identity = self.accepted_nodes.get(old)?;
                    let i = model.node_index(identity.key?)?;
                    (model.incarnation(i) == identity.incarnation
                        && visible.contains(&i)
                        && !model.nodes()[i].disabled)
                        .then_some(i)
                };
                focus = old_focus.and_then(map);
                if focus.is_none()
                    && let Some(old) = old_focus
                    && let Some(identity) = self.accepted_nodes.get(old)
                {
                    // Disabled current entities clear focus without ancestor recovery.
                    let current = identity.key.and_then(|key| model.node_index(key));
                    let revoked_or_disabled =
                        current.is_some_and(|i| model.nodes()[i].disabled || visible.contains(&i));
                    if !revoked_or_disabled {
                        let mut ancestor = identity.parent;
                        while let Some(i) = ancestor {
                            if let Some(next) = map(i) {
                                focus = Some(next);
                                break;
                            }
                            ancestor = self.accepted_nodes.get(i).and_then(|node| node.parent);
                        }
                    }
                }
            }
            self.state.focused = focus;
            if focus.is_none() {
                self.state.focus_visible = false;
            }
            self.invalidate_layout();
        }
        self.keyed = model.is_keyed();
        self.accepted_identity = Some(model.model_identity());
        self.accepted_revision = Some(model.model_revision());
        self.accepted_nodes = model
            .nodes()
            .iter()
            .enumerate()
            .map(|(i, node)| TreeViewIdentity {
                key: model.node_key(i),
                incarnation: model.incarnation(i),
                parent: node.parent,
            })
            .collect();
    }
    fn input_current(&mut self, model: &mut Tree) -> bool {
        let tampered = model.restore_selection_projection();
        if tampered {
            self.invalidate_layout();
        }
        self.reconcile_model(model);
        !model.is_keyed() || (!tampered && self.layout_revision == Some(model.model_revision()))
    }
    /// Pure query: stale geometry is unavailable and never reconciles state.
    pub fn layout_for(&self, model: &Tree) -> Option<&CollectionLayout> {
        (!(self.keyed || model.is_keyed())
            || (self.model_current(model) && self.layout_revision == Some(model.model_revision())))
        .then_some(&self.layout)
    }
    pub fn focused_index(&self, model: &Tree) -> Option<usize> {
        if self.disabled || !self.state.window_active {
            return None;
        }
        self.layout_for(model)?;
        self.state.focused.filter(|i| {
            model.nodes().get(*i).is_some_and(|n| !n.disabled) && model.visible().contains(i)
        })
    }
    pub fn focus_model(&mut self, index: usize, keyboard: bool, model: &mut Tree) -> bool {
        if !self.input_current(model)
            || self.disabled
            || !self.state.window_active
            || model.nodes().get(index).is_none_or(|n| n.disabled)
            || !model.visible().contains(&index)
        {
            return false;
        }
        self.state.focus(index, keyboard);
        true
    }
    pub fn pointer_move_model(&mut self, point: Point, model: &mut Tree) -> bool {
        if !self.input_current(model) {
            return false;
        }
        self.pointer_move_impl(point)
    }
    pub fn render_icons_model(
        &mut self,
        scene: &mut Scene,
        renderer: &mut impl IconRenderer,
        model: &mut Tree,
        clip: Option<Rect>,
        palette: Palette,
        icon_size: f32,
    ) {
        if self.input_current(model) {
            self.render_icons_impl(scene, renderer, clip, palette, icon_size);
        }
    }
    /// Mutable paint entry also repairs the compatibility selection projection.
    pub fn render_model(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &mut Tree,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
    ) -> CollectionLayout {
        if model.restore_selection_projection() {
            self.invalidate_layout();
        }
        self.render(scene, text, model, frame, clip, palette)
    }

    pub fn new() -> Self {
        Self {
            state: CollectionInteraction {
                window_active: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        if disabled {
            self.state.blur();
        }
    }
    pub fn with_compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
    pub fn set_compact(&mut self, compact: bool) {
        self.compact = compact;
    }
    pub fn set_navigation_layout(&mut self, navigation: bool) {
        if self.navigation_layout != navigation {
            self.navigation_layout = navigation;
            self.invalidate_layout();
        }
    }
    pub fn navigation_layout(&self) -> bool {
        self.navigation_layout
    }
    pub fn set_navigation_selection_fill_only(&mut self, fill_only: bool) {
        self.navigation_selection_fill_only = fill_only;
    }
    pub fn navigation_selection_fill_only(&self) -> bool {
        self.navigation_selection_fill_only
    }
    pub(crate) fn tree_row_ink_at(
        &self,
        id: usize,
        palette: Palette,
        surface: &str,
    ) -> Option<(tekes_ui_tokens::Rgba, tekes_ui_tokens::Rgba)> {
        let button = self.buttons.get(id)?;
        let resolved_surface = if surface == "base" { "canvas" } else { surface };
        let colors = button.surface_colors(palette, ButtonVariant::Quiet, resolved_surface);
        Some((colors.text, colors.icon))
    }
    pub fn compact(&self) -> bool {
        self.compact
    }
    pub fn focus(&mut self, index: usize, keyboard: bool) {
        if self.keyed || self.disabled || !self.state.window_active {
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
        if self.keyed {
            &self.unavailable_layout
        } else {
            &self.layout
        }
    }
    pub fn render(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &Tree,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
    ) -> CollectionLayout {
        let metrics = Self::measure_rows(
            model,
            frame.size.width,
            text,
            self.compact,
            |text, id, width, _| {
                (
                    text.measure(&model.nodes()[id].label, proposal::TextRole::UiBody, width),
                    false,
                )
            },
        );
        self.arrange_rows(text, model, frame, clip, &metrics);
        self.paint_rows(scene, text, model, clip, palette, "base");
        self.layout.clone()
    }
    /// One row geometry resolver shared by legacy text and mounted Content.
    pub(crate) fn measure_rows(
        model: &Tree,
        width: f32,
        text: &mut dyn ButtonTextRenderer,
        compact: bool,
        mut measure: impl FnMut(
            &mut dyn ButtonTextRenderer,
            usize,
            f32,
            f32,
        ) -> (tekes_ui_scene::Size, bool),
    ) -> Vec<(usize, tekes_ui_scene::Size, bool)> {
        let slot =
            proposal::metric("size", "size-inline-action").expect("Tree expand action slot token");
        let per_level = tree_indent_step(false);
        let depths = compute_tree_depths(model);
        let min_row = row_height_for(compact);
        let inset = ButtonSize::Body.scaled_horizontal_inset(text, proposal::TextRole::UiBody);
        model
            .visible()
            .into_iter()
            .map(|id| {
                let indent = depths.get(id).copied().unwrap_or(0) as f32 * per_level;
                let row_width = (width - indent).max(0.);
                let width = (row_width - inset * 2. - slot).max(0.);
                let resolved = crate::ButtonLayout::resolve_with_text(
                    text,
                    Rect::new(0., 0., row_width, min_row),
                    None,
                    tekes_ui_scene::Size::default(),
                    ButtonSize::Body,
                    proposal::TextRole::UiBody,
                    ButtonTextAlign::Leading,
                    crate::ButtonFramePolicy::Minimum,
                );
                let custom_width = (resolved.content.size.width - slot).max(0.);
                let (size, custom) = measure(text, id, width, custom_width);
                (id, size, custom)
            })
            .collect()
    }
    pub(crate) fn resolved_row_height_for(
        text: &mut dyn ButtonTextRenderer,
        size: tekes_ui_scene::Size,
        custom: bool,
        width: f32,
        compact: bool,
        navigation_layout: bool,
    ) -> f32 {
        let min_row = if navigation_layout {
            proposal::metric("size", "size-nav-row-height").unwrap_or(28.0)
        } else {
            row_height_for(compact)
        };
        if custom {
            if navigation_layout {
                let v_pad = tekes_ui_tokens::Spacing::Tight.value() * 2.0;
                (size.height + v_pad).max(min_row)
            } else {
                ButtonModel::measure_content(
                    text,
                    size,
                    width,
                    ButtonSize::Body,
                    proposal::TextRole::UiBody,
                )
                .height
                .max(min_row)
            }
        } else {
            let v_pad = if navigation_layout {
                tekes_ui_tokens::Spacing::Tight.value() * 2.0
            } else {
                tekes_ui_tokens::Spacing::Tight.value()
                    * 2.0
                    * button_typography_scale(text, proposal::TextRole::UiBody)
            };
            (size.height + v_pad).max(min_row)
        }
    }
    fn effective_row_gap(navigation_layout: bool) -> f32 {
        if navigation_layout {
            proposal::metric("spacing", "space-nav-row-gap").unwrap_or(2.0)
        } else {
            row_gap()
        }
    }
    pub(crate) fn rows_height_for(
        text: &mut dyn ButtonTextRenderer,
        width: f32,
        metrics: &[(usize, tekes_ui_scene::Size, bool)],
        compact: bool,
        navigation_layout: bool,
    ) -> f32 {
        let gap = Self::effective_row_gap(navigation_layout);
        metrics
            .iter()
            .map(|(_, size, custom)| {
                Self::resolved_row_height_for(
                    text,
                    *size,
                    *custom,
                    width,
                    compact,
                    navigation_layout,
                )
            })
            .sum::<f32>()
            + gap * metrics.len().saturating_sub(1) as f32
    }
    pub(crate) fn arrange_rows(
        &mut self,
        text: &mut impl ButtonTextRenderer,
        model: &Tree,
        frame: Rect,
        clip: Option<Rect>,
        metrics: &[(usize, tekes_ui_scene::Size, bool)],
    ) {
        self.reconcile_model(model);
        if !model.selection_projection_current() {
            self.invalidate_layout();
            return;
        }
        self.layout_revision = Some(model.model_revision());
        self.rows.clear();
        self.icon_slots.clear();
        let ids = model.visible();
        self.state.retain_ids(&ids);
        let own = own_clip(frame, clip);
        let gap = Self::effective_row_gap(self.navigation_layout);
        self.layout = CollectionLayout {
            frame,
            visible: own,
            content_height: Self::rows_height_for(
                text,
                frame.size.width,
                metrics,
                self.compact,
                self.navigation_layout,
            ),
            items: Vec::new(),
        };
        if own.is_none() {
            self.state.captured = None;
            self.state.hovered = None;
            for b in &mut self.buttons {
                b.clear_layout();
            }
            if !mounted_bounds(frame, clip) {
                self.state.blur();
                return;
            }
        }
        self.has_children = vec![false; model.nodes().len()];
        for node in model.nodes() {
            if let Some(p) = node.parent
                && p < self.has_children.len()
            {
                self.has_children[p] = true;
            }
        }
        let any_branch = self.has_children.iter().any(|&b| b);
        let depths = compute_tree_depths(model);
        let per_level = tree_indent_step(self.navigation_layout);
        let nav_inset = self
            .navigation_layout
            .then(|| proposal::metric("spacing", "space-nav-row-inset").unwrap_or(8.0));
        let slot = if any_branch {
            proposal::metric("size", "size-inline-action").expect("Tree expand action slot token")
        } else {
            0.0
        };
        let dir = text.layout_direction();
        let mut y = frame.min_y();
        for &(id, size, custom) in metrics {
            let depth = depths.get(id).copied().unwrap_or(0);
            let indent = depth as f32 * per_level;
            let width = (frame.size.width - indent).max(0.);
            let height = Self::resolved_row_height_for(
                text,
                size,
                custom,
                width,
                self.compact,
                self.navigation_layout,
            );
            let mut r = Rect::new(frame.min_x() + indent, y, width, height);
            if dir.is_rtl() {
                r = dir.mirror_rect(frame, r);
            }
            let button = crate::ButtonLayout::resolve_with_text_and_insets(
                text,
                r,
                own,
                if custom {
                    size
                } else {
                    tekes_ui_scene::Size::default()
                },
                ButtonSize::Body,
                proposal::TextRole::UiBody,
                ButtonTextAlign::Leading,
                crate::ButtonFramePolicy::Minimum,
                nav_inset.map(|i| (i, i)),
            );
            let content = button.content;
            let side = slot.min(content.size.width);
            let text_width = (content.size.width - side).max(0.);
            let label_height = size.height.min(r.size.height);
            let mut display = Rect::new(
                content.min_x() + side,
                r.center().y - label_height * 0.5,
                text_width,
                label_height,
            );
            let mut icon = Rect::new(content.min_x(), r.min_y(), side, r.size.height);
            if dir.is_rtl() {
                display = dir.mirror_rect(r, display);
                icon = dir.mirror_rect(r, icon);
            }
            self.layout.items.push(CollectionItemLayout {
                id,
                frame: r,
                visible: if own.is_some() { button.visible } else { None },
                depth,
            });
            self.rows.push(TreeContentRow {
                id,
                content: display,
                icon,
                size,
                custom,
            });
            y += height + gap;
        }
        self.layout.content_height =
            (y - frame.min_y() - if metrics.is_empty() { 0. } else { gap }).max(0.);
    }
    pub(crate) fn content_rows(&self, model: &Tree) -> Option<&[TreeContentRow]> {
        self.layout_for(model)?;
        Some(&self.rows)
    }
    pub(crate) fn invalidate_content_layout(&mut self) {
        self.invalidate_layout();
    }
    pub(crate) fn paint_rows(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &Tree,
        clip: Option<Rect>,
        palette: Palette,
        surface: &'static str,
    ) {
        if self.layout_for(model).is_none() {
            return;
        }
        self.icon_slots.clear();
        let Some(own) = self.layout.visible else {
            return;
        };
        if self.has_children.len() != model.nodes().len() {
            self.has_children = vec![false; model.nodes().len()];
            for node in model.nodes() {
                if let Some(p) = node.parent
                    && p < self.has_children.len()
                {
                    self.has_children[p] = true;
                }
            }
        }
        self.buttons
            .resize_with(model.nodes().len(), ButtonModel::default);
        self.buttons.truncate(model.nodes().len());
        let start = self
            .layout
            .items
            .partition_point(|item| item.frame.max_y() <= own.min_y());
        let end = start
            + self.layout.items[start..].partition_point(|item| item.frame.min_y() < own.max_y());
        let resolved_surface = if surface == "base" { "canvas" } else { surface };
        let row_radius = tekes_ui_scene::CornerRadii::uniform(
            proposal::metric("radius", "radius-row").expect("Tree row radius token"),
        );
        let nav_insets = self.navigation_layout.then(|| {
            let i = proposal::metric("spacing", "space-nav-row-inset").unwrap_or(8.0);
            (i, i)
        });
        scene.push_clip(own);
        for (item, row) in self.layout.items[start..end]
            .iter()
            .zip(&self.rows[start..end])
        {
            let id = item.id;
            let node = &model.nodes()[id];
            let focused = self.state.focused == Some(id) && self.state.window_active;
            let button = &mut self.buttons[id];
            button.set_selection_fill_only(self.navigation_selection_fill_only);
            button.set_corner_radii(Some(row_radius));
            button.set_transparent_rest(true);
            button.set_horizontal_inset_override(nav_insets);
            button.state = control_state(
                model.selected == Some(id),
                self.state.hovered == Some(id),
                focused,
                self.disabled || node.disabled,
                self.state.captured == Some(id),
            );
            button.set_surface(resolved_surface);
            let transparent_bg = !button.state.selected && !button.state.hovered;
            let context = text.motion_context();
            button.render_with_motion_context(
                scene,
                text,
                "",
                item.frame,
                Some(own),
                palette,
                ButtonVariant::Quiet,
                ButtonSize::Body,
                proposal::TextRole::UiBody,
                ButtonTextAlign::Leading,
                context,
                row.custom.then_some(row.size),
                None,
                None,
                transparent_bg,
            );
            let colors = button.surface_colors(palette, ButtonVariant::Quiet, resolved_surface);
            // The original string View and mounted Content share the Quiet
            // Surface packet, including rest/selected/disabled text and icons.
            let tint = colors.text;
            if !row.custom
                && item.visible.is_some()
                && !node.label.is_empty()
                && !row.content.is_empty()
            {
                text.draw(
                    scene,
                    &node.label,
                    proposal::TextRole::UiBody,
                    row.content,
                    ButtonTextAlign::Leading,
                    tint,
                );
            }
            if self.has_children.get(id).copied().unwrap_or(false) {
                self.icon_slots.push(TreeIconSlot {
                    name: if node.expanded {
                        "tekes-expand"
                    } else {
                        "tekes-forward"
                    },
                    frame: row.icon,
                    visible: item.visible,
                    tint: colors.icon,
                });
            }
        }
        scene.pop_clip();
        if !self.disabled
            && self.state.window_active
            && self.state.focus_visible
            && let Some(item) = self
                .layout
                .items
                .iter()
                .find(|i| Some(i.id) == self.state.focused)
            && model.nodes().get(item.id).is_some_and(|n| !n.disabled)
        {
            paint_collection_focus(scene, item, self.layout.frame, clip, palette);
        }
    }
    /// Draw the branch affordances after releasing the host text-shaper borrow.
    /// Every row reserves the same leading slot, including leaf rows.
    pub fn render_icons(
        &mut self,
        scene: &mut Scene,
        renderer: &mut impl IconRenderer,
        clip: Option<Rect>,
        palette: Palette,
        icon_size: f32,
    ) {
        if self.keyed {
            return;
        }
        self.render_icons_impl(scene, renderer, clip, palette, icon_size);
    }
    fn render_icons_impl(
        &mut self,
        scene: &mut Scene,
        renderer: &mut impl IconRenderer,
        clip: Option<Rect>,
        palette: Palette,
        icon_size: f32,
    ) {
        self.icons
            .resize_with(self.icon_slots.len(), IconView::default);
        for (view, slot) in self.icons.iter_mut().zip(&self.icon_slots) {
            let effective_clip = match (slot.visible, clip) {
                (Some(visible), Some(clip)) => visible.intersection(&clip),
                (Some(visible), None) => Some(visible),
                (None, _) => None,
            };
            if effective_clip.is_none() {
                continue;
            }
            view.render_tinted(
                scene,
                renderer,
                slot.name,
                slot.frame,
                icon_size,
                effective_clip,
                palette,
                slot.tint,
            );
        }
    }
    pub fn pointer_move(&mut self, point: Point) -> bool {
        if self.keyed {
            return false;
        }
        self.pointer_move_impl(point)
    }
    fn pointer_move_impl(&mut self, point: Point) -> bool {
        if self.disabled || !self.state.window_active {
            let changed = self.state.hovered.take().is_some();
            return changed;
        }
        let next = self
            .layout
            .items
            .iter()
            .find(|i| i.visible.is_some_and(|r| r.contains(point)))
            .map(|i| i.id);
        let changed = self.state.hovered != next;
        self.state.hovered = next;
        changed
    }
    pub fn pointer_down(&mut self, point: Point, model: &mut Tree) -> CollectionEvent {
        if !self.input_current(model) {
            return CollectionEvent::Ignored;
        }
        if self.disabled || !self.state.window_active {
            return CollectionEvent::Ignored;
        }
        let Some(id) = self
            .layout
            .items
            .iter()
            .find(|i| i.visible.is_some_and(|r| r.contains(point)))
            .map(|i| i.id)
        else {
            return CollectionEvent::Ignored;
        };
        if model.nodes().get(id).is_none_or(|n| n.disabled) || !model.visible().contains(&id) {
            return CollectionEvent::Ignored;
        }
        self.state.focus(id, false);
        self.state.captured = Some(id);
        if model.select(id) {
            CollectionEvent::Changed
        } else {
            CollectionEvent::Handled
        }
    }
    pub fn pointer_up(&mut self, point: Point, model: &mut Tree) -> CollectionEvent {
        if !self.input_current(model) {
            return CollectionEvent::Ignored;
        }
        let Some(id) = self.state.captured.take() else {
            return CollectionEvent::Ignored;
        };
        if !self.state.window_active
            || self.disabled
            || model.nodes().get(id).is_none_or(|n| n.disabled)
            || !model.visible().contains(&id)
        {
            return CollectionEvent::Ignored;
        }
        if !self
            .layout
            .items
            .iter()
            .any(|i| i.id == id && i.visible.is_some_and(|r| r.contains(point)))
        {
            return CollectionEvent::Handled;
        }
        if model.nodes().iter().any(|n| n.parent == Some(id)) {
            self.set_expanded(id, !model.nodes()[id].expanded, model)
        } else if self.activate_on_click {
            CollectionEvent::Activated(id)
        } else {
            CollectionEvent::Handled
        }
    }
    /// Opt leaf rows into emitting `CollectionEvent::Activated` on mouse pointer-up.
    pub fn set_activate_on_click(&mut self, activate: bool) {
        self.activate_on_click = activate;
    }
    pub fn key(&mut self, key: ControlKey, down: bool, model: &mut Tree) -> CollectionEvent {
        if !self.input_current(model) {
            return CollectionEvent::Ignored;
        }
        if !down || self.disabled || !self.state.window_active {
            return CollectionEvent::Ignored;
        }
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
        if model.nodes().get(id).is_none_or(|node| node.disabled)
            || !model.visible().contains(&id)
            || !self.layout.items.iter().any(|item| item.id == id)
        {
            return CollectionEvent::Ignored;
        }
        if key == ControlKey::Enter {
            self.state.focus_visible = true;
            model.select(id);
            return CollectionEvent::Activated(id);
        }
        if !matches!(
            key,
            ControlKey::Up
                | ControlKey::Down
                | ControlKey::Home
                | ControlKey::End
                | ControlKey::Left
                | ControlKey::Right
        ) {
            return CollectionEvent::Ignored;
        }
        self.state.focus_visible = true;
        if matches!(
            key,
            ControlKey::Up | ControlKey::Down | ControlKey::Home | ControlKey::End
        ) {
            let ids = model
                .visible()
                .into_iter()
                .filter(|id| !model.nodes()[*id].disabled)
                .collect::<Vec<_>>();
            let target = row_key_target(key, id, &ids).unwrap_or(id);
            self.state.focus(target, true);
            return if model.select(target) {
                CollectionEvent::Changed
            } else {
                CollectionEvent::Handled
            };
        }
        if (key == ControlKey::Left && model.nodes()[id].expanded)
            || (key == ControlKey::Right && !model.nodes()[id].expanded)
        {
            return self.set_expanded(id, key == ControlKey::Right, model);
        }
        let selected = model.select(id);
        let moved = model.key(key);
        if selected || moved {
            self.state.focus(model.selected.unwrap_or(id), true);
            CollectionEvent::Changed
        } else {
            CollectionEvent::Handled
        }
    }
    /// Set a mounted branch's disclosure state without reinterpreting Enter.
    /// Preserve selection/focus unless collapse conceals the current owner.
    pub fn set_expanded(
        &mut self,
        index: usize,
        expanded: bool,
        model: &mut Tree,
    ) -> CollectionEvent {
        if !self.input_current(model) {
            return CollectionEvent::Ignored;
        }
        if self.disabled
            || !self.state.window_active
            || model.nodes().get(index).is_none_or(|n| n.disabled)
            || !model.visible().contains(&index)
            || !self.layout.items.iter().any(|item| item.id == index)
            || !model.nodes().iter().any(|n| n.parent == Some(index))
        {
            return CollectionEvent::Ignored;
        }
        if model.nodes()[index].expanded == expanded {
            return CollectionEvent::Handled;
        }
        if !model.toggle(index) {
            return CollectionEvent::Ignored;
        }
        let visible = model.visible();
        if model.selected.is_some_and(|id| !visible.contains(&id)) {
            model.select(index);
        }
        if self.state.focused.is_some_and(|id| !visible.contains(&id)) {
            self.state.focus(index, true);
        }
        self.state.captured = None;
        self.reconcile_model(model);
        CollectionEvent::Toggled(index)
    }
    pub fn cancel(&mut self) {
        self.state.captured = None;
    }
}

fn tree_indent_step(navigation_layout: bool) -> f32 {
    if navigation_layout {
        proposal::metric("spacing", "space-nav-indent-step").unwrap_or(16.0)
    } else {
        proposal::metric("size", "size-icon-standard").expect("tree indent icon")
            + tekes_ui_tokens::Spacing::Tight.value()
    }
}
fn compute_tree_depths(tree: &Tree) -> Vec<usize> {
    let nodes = tree.nodes();
    let n = nodes.len();
    let mut depths = vec![usize::MAX; n];
    let mut stack = Vec::new();
    for start in 0..n {
        if depths[start] != usize::MAX {
            continue;
        }
        let mut cur = start;
        while cur < n && depths[cur] == usize::MAX && stack.len() <= n {
            stack.push(cur);
            match nodes[cur].parent {
                Some(p) if p < n => cur = p,
                _ => break,
            }
        }
        let mut d = if stack.len() > n {
            // Bounded cycle fallback matching original tree_depth cap.
            0
        } else if let Some(&last) = stack.last() {
            match nodes[last].parent {
                Some(p) if p < n && depths[p] != usize::MAX => depths[p] + 1,
                _ => 0,
            }
        } else {
            0
        };
        while let Some(idx) = stack.pop() {
            if depths[idx] == usize::MAX {
                depths[idx] = d;
            }
            d += 1;
        }
    }
    depths
}
