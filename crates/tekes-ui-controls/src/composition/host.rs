use super::content_node::{
    PaddingFocusBinding, PaddingFocusHit, TextWheelDispatch, TextWheelLease,
};
use super::*;
use crate::{ButtonTextRenderer, ControlKey};
use std::collections::BTreeSet;
use tekes_ui_scene::{Point, Rect, Scene};
use tekes_ui_tokens::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HostLabelMetricsKey {
    body_size: u32,
    caption_size: u32,
    headline_size: u32,
    backing_scale: u32,
    type_scale: u32,
    has_text_services: bool,
    layout_direction: crate::layout::LayoutDirection,
}
impl HostLabelMetricsKey {
    fn capture(
        text: &mut dyn ButtonTextRenderer,
        layout_direction: crate::layout::LayoutDirection,
    ) -> Self {
        let (has_text_services, type_scale) = text
            .text_surface_host()
            .map_or((false, 0), |host| (true, host.type_scale().to_bits()));
        Self {
            body_size: text
                .resolved_font_size(tekes_ui_tokens::proposal::TextRole::UiBody)
                .to_bits(),
            caption_size: text
                .resolved_font_size(tekes_ui_tokens::proposal::TextRole::UiCaption)
                .to_bits(),
            headline_size: text
                .resolved_font_size(tekes_ui_tokens::proposal::TextRole::UiHeading)
                .to_bits(),
            backing_scale: text.backing_scale().to_bits(),
            type_scale,
            has_text_services,
            layout_direction,
        }
    }
}

#[derive(PartialEq)]
struct PassiveEventSnapshot {
    dirty: bool,
    reveal_pending: bool,
    focused: Option<ComponentId>,
    focus_epoch: u64,
    captured: Option<ComponentId>,
    captured_mount: Option<u64>,
    modal: Option<(ComponentId, Option<(ComponentId, u64)>)>,
    overlays: usize,
    popovers: usize,
    actions: usize,
    text_wheel: bool,
    text_wheel_retired: bool,
    item_reveal: bool,
    list_navigation_reveal: bool,
    help: Option<help::Request>,
}
#[derive(Debug)]
pub struct ContentHost {
    pub(super) root: Content,
    pub(super) curve_shapes: Option<tekes_ui_scene::ShapeTable>,
    /// Parent-authorized external geometry constrains this original Host's
    /// input/AX/reveal tree. Its AA clip is deferred to the parent composite.
    pub(super) external_curve_chain: Option<(u64, std::sync::Arc<[tekes_ui_scene::ClipShape]>)>,
    pub(super) reveal_clock: content_reveal_plan::RevealClock,
    pub(super) focused: Option<ComponentId>,
    pub(super) focus_wrap: bool,
    pub(super) overlay_scopes: Vec<overlay_scope::ScopedOverlay>,
    pub(super) popover_order: Vec<PopoverSession>,
    pub(super) captured: Option<ComponentId>,
    pub(super) captured_button: PointerButton,
    pub(super) text_wheel: Option<TextWheelLease>,
    pub(super) text_wheel_retired: bool,
    pub(super) text_wheel_dispatch: Option<TextWheelDispatch>,
    pub(super) captured_overlay: bool,
    // Capture source, distinct from merely being inside an overlay scope.
    // Meaningful only while captured is Some; set at every acquisition.
    pub(super) captured_overlay_handler: bool,
    pub(super) retired_combo_release: bool,
    pub(super) captured_mount: Option<u64>,
    pub(super) capture_epoch: u64,
    pub(super) dirty: bool,
    pub(super) paint_dirty: bool,
    pub(super) inherited_surface: &'static str,
    pub(super) inherited_surface_declared: bool,
    pub(super) modal: Option<(ComponentId, Option<(ComponentId, u64)>)>,
    pub(super) modal_focus_pending: bool,
    pub(super) modal_destructive_guard: Option<ComponentId>,
    // Paint-only owner after close. It is never used as the event/focus scope.
    pub(super) presented_dialog: Option<ComponentId>,
    pub(super) text_keys: Vec<key::KeyFrame>,
    pub(super) deferred_text_key: Option<key::KeyFrame>,
    pub(super) completed_text_key: Option<(ContentResponse, bool)>,
    pub(super) last_text_key: u64,
    pub(super) focus_epoch: u64,
    pub(super) focus_modality: FocusModality,
    pub(super) window_active: bool,
    pub(super) animation_frame_requested: bool,
    pub(super) layout_animation_frame_requested: bool,
    pub(super) tree_generation: u64,
    pub(super) ids_validated_stamp: Option<(u64, (u64, u64))>,
    pub(super) inputs_reconciled: bool,
    pub(super) focus_flags_dirty: bool,
    pub(super) last_label_metrics: Option<(HostLabelMetricsKey, u64)>,
    pub(super) label_layout_reset_count: u64,
    pub(super) ax_dirty_generation: u64,
    pub(super) actions: Option<Vec<actions::PendingAction>>,
    pub(super) reading_transaction: bool,
    pub(super) last_layout: Option<(Rect, Rect)>,
    pub(super) last_render_stamp: Option<(u64, u64)>,
    pub(super) last_render_geometry: Option<(u64, u64)>,
    pub(super) last_palette: Option<Palette>,
    pub(super) last_surface: Option<(&'static str, bool)>,
    pub(super) reduce_transparency: bool,
    pub(super) last_reduce_transparency: Option<bool>,
    pub(super) layout_direction: crate::layout::LayoutDirection,
    pub(super) last_layout_direction: Option<crate::layout::LayoutDirection>,
    pub(super) item_reveal: Option<content_reveal::ItemReveal>,
    pub(super) list_navigation_reveal: Option<selectable_list::ListNavigationReveal>,
    pub(super) reading_scroll_source: Option<(ComponentId, u64)>,
    pub(super) help: help::HelpState,
    pub(super) help_overlay_deferred: bool,
    pub(super) event_bubbled: Option<bool>,
    pub(super) pointer_focus_requested: bool,
    pub(super) command_responders:
        std::collections::HashMap<ComponentId, command::ComponentCommandResponder>,
    pub(super) next_command_responder_token: u64,
    pub(super) executing_command_responders: Vec<(ComponentId, u64)>,
    pub(super) command_parent_cache: std::cell::RefCell<Option<command::ParentIndexCache>>,
    pub(super) command_parent_index_rebuilds: std::cell::Cell<u64>,
}
impl ContentHost {
    pub fn new(mut root: Content) -> Result<Self, CompositionError> {
        root.validate_curve_tree(false)?;
        root.ids(&mut BTreeSet::new())?;
        root.lifecycle(Lifecycle::Mounted);
        let mut host = Self::from_mounted(root);
        host.ids_validated_stamp = host
            .reveal_clock
            .stamp()
            .ok()
            .map(|stamp| (host.tree_generation, stamp));
        Ok(host)
    }
    /// Construct a host with semantic action recording enabled by default.
    pub fn with_actions(root: Content) -> Result<Self, CompositionError> {
        let mut host = Self::new(root)?;
        host.set_action_events(true);
        Ok(host)
    }
    pub(super) fn from_mounted(root: Content) -> Self {
        Self {
            root,
            curve_shapes: None,
            external_curve_chain: None,
            reveal_clock: Default::default(),
            focused: None,
            focus_wrap: true,
            overlay_scopes: Vec::new(),
            popover_order: Vec::new(),
            captured: None,
            captured_button: PointerButton::Primary,
            text_wheel: None,
            text_wheel_retired: false,
            text_wheel_dispatch: None,
            captured_overlay: false,
            captured_overlay_handler: false,
            retired_combo_release: false,
            captured_mount: None,
            capture_epoch: 0,
            dirty: true,
            paint_dirty: false,
            inherited_surface: "canvas",
            inherited_surface_declared: false,
            modal: None,
            modal_focus_pending: false,
            modal_destructive_guard: None,
            presented_dialog: None,
            text_keys: Vec::new(),
            deferred_text_key: None,
            completed_text_key: None,
            last_text_key: 0,
            focus_epoch: 0,
            focus_modality: FocusModality::Pointer,
            window_active: true,
            animation_frame_requested: false,
            layout_animation_frame_requested: false,
            tree_generation: 0,
            ids_validated_stamp: None,
            inputs_reconciled: false,
            focus_flags_dirty: true,
            last_label_metrics: None,
            label_layout_reset_count: 0,
            ax_dirty_generation: 1,
            actions: None,
            reading_transaction: false,
            last_layout: None,
            last_render_stamp: None,
            last_render_geometry: None,
            last_palette: None,
            last_surface: None,
            reduce_transparency: false,
            last_reduce_transparency: None,
            layout_direction: crate::layout::LayoutDirection::Ltr,
            last_layout_direction: None,
            item_reveal: None,
            list_navigation_reveal: None,
            reading_scroll_source: None,
            help: Default::default(),
            help_overlay_deferred: false,
            event_bubbled: None,
            pointer_focus_requested: false,
            command_responders: std::collections::HashMap::new(),
            next_command_responder_token: 1,
            executing_command_responders: Vec::new(),
            command_parent_cache: std::cell::RefCell::new(None),
            command_parent_index_rebuilds: std::cell::Cell::new(0),
        }
    }
    pub fn set_inherited_surface(
        &mut self,
        name: &str,
    ) -> Result<bool, tekes_ui_tokens::surface_palette::SurfaceError> {
        let surface = tekes_ui_tokens::surface_palette::canonical_surface(name)?;
        let changed = !self.inherited_surface_declared || self.inherited_surface != surface;
        self.inherited_surface = surface;
        self.inherited_surface_declared = true;
        if changed {
            self.dirty = true;
            self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
        }
        Ok(changed)
    }
    pub fn inherited_surface(&self) -> &'static str {
        self.inherited_surface
    }
    pub fn set_reduce_transparency(&mut self, reduced: bool) -> bool {
        let changed = self.reduce_transparency != reduced;
        self.reduce_transparency = reduced;
        self.dirty |= changed;
        changed
    }
    pub fn reduce_transparency(&self) -> bool {
        self.reduce_transparency
    }
    pub fn set_layout_direction(&mut self, direction: crate::layout::LayoutDirection) -> bool {
        let changed = self.layout_direction != direction;
        self.layout_direction = direction;
        if changed {
            self.reveal_clock.invalidate_geometry();
            self.dirty = true;
            self.inputs_reconciled = false;
            self.focus_flags_dirty = true;
            self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
        }
        changed
    }
    pub fn layout_direction(&self) -> crate::layout::LayoutDirection {
        self.layout_direction
    }
    /// Install the validated external ancestor chain received for the current
    /// remote View grant. These shapes constrain original Host geometry while
    /// their antialias coverage remains deferred to the parent's final image
    /// composite, preventing the child from baking the same edge twice.
    pub fn set_external_curve_chain(
        &mut self,
        parent_generation: Option<u64>,
        shapes: std::sync::Arc<[tekes_ui_scene::ClipShape]>,
    ) -> Result<(), CompositionError> {
        let next = if let Some(generation) = parent_generation {
            if generation == 0 || shapes.is_empty() || shapes.len() > 256 {
                return Err(CompositionError::CurveGeometry(
                    tekes_ui_scene::ClipError::InvalidInput,
                ));
            }
            Some((generation, shapes))
        } else {
            if !shapes.is_empty() {
                return Err(CompositionError::CurveGeometry(
                    tekes_ui_scene::ClipError::InvalidInput,
                ));
            }
            None
        };
        if self
            .external_curve_chain
            .as_ref()
            .map(|(generation, current)| (*generation, current.as_ref()))
            == next
                .as_ref()
                .map(|(generation, current)| (*generation, current.as_ref()))
        {
            return Ok(());
        }
        self.reveal_clock.invalidate_geometry();
        self.root.clear_curve_geometry_context();
        self.external_curve_chain = next;
        self.curve_shapes = None;
        self.dirty = true;
        self.inputs_reconciled = false;
        self.focus_flags_dirty = true;
        self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
        Ok(())
    }
    /// Current geometry generation and lease, decoupled from passive `HostRevealPlan`
    /// input-stamp bumps so passive `PointerMove` still rejects stale reveal plans
    /// while preserving `repaint_current` and zero-rebuild AX publication.
    fn current_geometry_stamp(&self) -> Option<(u64, u64)> {
        let (geometry, _) = self.reveal_clock.stamp().ok()?;
        let lease = self
            .reveal_clock
            .geometry_lease
            .load(std::sync::atomic::Ordering::Acquire);
        Some((geometry, lease))
    }
    /// Current child geometry generation after a successful original Host
    /// render under the installed external chain.
    pub fn external_curve_ack(&self) -> Option<(u64, u64)> {
        let (parent_generation, _) = self.external_curve_chain.as_ref()?;
        let current = self.current_geometry_stamp()?;
        if self.reveal_clock.pending
            || self.last_render_geometry != Some(current)
            || self.last_layout.is_none()
        {
            return None;
        }
        let snapshot = self.geometry_snapshot()?;
        snapshot
            .is_current()
            .then_some((*parent_generation, snapshot.generation))
    }
    pub(super) fn bump_tree_generation(&mut self) {
        self.tree_generation = self.tree_generation.wrapping_add(1);
        self.ids_validated_stamp = None;
        self.inputs_reconciled = false;
        self.focus_flags_dirty = true;
        self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
    }
    pub(super) fn validate_ids_if_needed(&mut self) -> Result<(), CompositionError> {
        let current = self
            .current_geometry_stamp()
            .map(|stamp| (self.tree_generation, stamp));
        if current.is_some() && self.ids_validated_stamp == current {
            return Ok(());
        }
        self.root.ids(&mut BTreeSet::new())?;
        self.ids_validated_stamp = current;
        Ok(())
    }
    pub(super) fn reconcile_active_inputs_if_needed(&mut self) {
        if !self.inputs_reconciled {
            self.reconcile_active_inputs();
        }
    }
    pub fn get(&self, id: ComponentId) -> Option<&Content> {
        self.root.find(id)
    }
    pub fn get_mut(&mut self, id: ComponentId) -> Option<&mut Content> {
        self.reveal_clock.invalidate_input();
        self.reveal_clock.pending = true;
        self.dirty = true;
        self.bump_tree_generation();
        self.root.find_mut(id)
    }
    /// Whether visual state, layout reveal, help tooltip, or dialog/popover
    /// animations need a render (excluding input-lease retirement on no-op events).
    pub fn has_visual_changes(&self) -> bool {
        self.dirty
            || self.paint_dirty
            || self.reveal_clock.pending
            || self.help.needs_frame()
            || self.popover_animation_pending()
            || self
                .presented_dialog
                .and_then(|id| self.root.find(id))
                .and_then(|node| node.component::<DialogContent>())
                .is_some_and(DialogContent::needs_animation)
    }
    /// Whether this host can paint its last arranged layout directly via
    /// [`ContentHost::repaint_current`] without re-running measure/arrange.
    pub fn can_repaint_current(&self) -> bool {
        !self.dirty
            && !self.reveal_clock.pending
            && !self.layout_animation_frame_requested
            && !self.help.needs_frame()
            && !self.popover_animation_pending()
            && !self
                .presented_dialog
                .and_then(|id| self.root.find(id))
                .and_then(|node| node.component::<DialogContent>())
                .is_some_and(DialogContent::needs_animation)
            && self
                .last_render_geometry
                .is_some_and(|last| self.current_geometry_stamp() == Some(last))
    }
    /// Whether any active node in this host currently tracks a hovered pointer subtree.
    pub fn has_hovered_pointer(&self) -> bool {
        self.root.pointer_hovered_subtree
    }
    /// Number of full-tree `reset_label_layouts` passes performed by this host.
    pub fn label_layout_reset_count(&self) -> u64 {
        self.label_layout_reset_count
    }
    /// Lightweight semantic/layout generation stamp for gating redundant AX publication
    /// on paint-only and hover-animation frames.
    pub fn ax_publication_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.ax_dirty_generation.hash(&mut hasher);
        self.current_geometry_stamp().hash(&mut hasher);
        self.focused.hash(&mut hasher);
        self.window_active.hash(&mut hasher);
        self.modal.is_some().hash(&mut hasher);
        self.overlay_scopes.len().hash(&mut hasher);
        self.popover_order.len().hash(&mut hasher);
        hasher.finish()
    }
    /// Mutation and event invalidation; animation callbacks remain on the
    /// existing text adapter. A successful render acknowledges this flag.
    pub fn needs_render(&self) -> bool {
        self.has_visual_changes()
            // Even refused input retires the frozen geometry's input lease.
            // The next frame must acknowledge that generation before repaint.
            || self
                .last_render_geometry
                .is_some_and(|last| self.current_geometry_stamp() != Some(last))
    }
    pub fn focus_targets(&self) -> Vec<(ComponentId, Rect)> {
        let mut ids = Vec::new();
        self.scope().focus_ids(&mut ids);
        ids.into_iter()
            .filter_map(|id| self.root.find(id).map(|c| (id, c.frame)))
            .collect()
    }
    /// Visible original pointer/hover regions, including disabled controls.
    /// No semantic-frame approximation or second control layout is computed.
    pub fn pointer_regions(&self) -> Vec<Rect> {
        self.try_pointer_regions().unwrap_or_default()
    }
    /// Curved domains cannot be exported as exact rectangle pointer regions.
    pub fn try_pointer_regions(&self) -> Result<Vec<Rect>, CompositionError> {
        if self.requires_curve_geometry() {
            return Err(CompositionError::CurvePointerRegionsUnsupported);
        }
        fn collect(node: &Content, regions: &mut Vec<Rect>) {
            if !node.active() {
                return;
            }
            regions.extend(node.component.pointer_regions(node.frame, node.clip));
            for child in node.component.children() {
                collect(child, regions);
            }
        }
        let mut regions = Vec::new();
        collect(self.scope(), &mut regions);
        Ok(regions)
    }
    /// Visible text hit regions for the platform's native text cursor. Uses
    /// each component's visible text geometry, including ancestor and scroll clips;
    /// it does not focus a field or modify its editing state.
    pub fn text_cursor_regions(&self) -> Vec<Rect> {
        if !self.window_active {
            return Vec::new();
        }
        fn collect(node: &Content, regions: &mut Vec<Rect>) {
            if !node.active() || node.component.semantic_subtree_hidden() {
                return;
            }
            regions.extend(node.component.text_cursor_regions());
            for child in node.component.children() {
                collect(child, regions);
            }
        }
        let mut regions = Vec::new();
        collect(self.scope(), &mut regions);
        regions
    }
    /// Visible resize hit regions for mounted `SplitViewContent` dividers in the active scope.
    pub fn resize_cursor_regions(&self) -> Vec<(Rect, Axis)> {
        if !self.window_active {
            return Vec::new();
        }
        fn collect(node: &Content, regions: &mut Vec<(Rect, Axis)>) {
            if !node.active() || node.component.semantic_subtree_hidden() {
                return;
            }
            if let Some(split) = node.component::<SplitViewContent>() {
                regions.extend(split.resize_regions());
            }
            for child in node.component.children() {
                collect(child, regions);
            }
        }
        let mut regions = Vec::new();
        collect(self.scope(), &mut regions);
        regions
    }
    /// Visible pointer-hand hit regions for mounted enabled links in the active scope.
    pub fn pointer_hand_cursor_regions(&self) -> Vec<Rect> {
        if !self.window_active {
            return Vec::new();
        }
        fn collect(node: &Content, regions: &mut Vec<Rect>) {
            if !node.active() || node.component.semantic_subtree_hidden() {
                return;
            }
            if node.visible().is_some() {
                regions.extend(node.component.pointer_hand_cursor_regions());
            }
            for child in node.component.children() {
                collect(child, regions);
            }
        }
        let mut regions = Vec::new();
        collect(self.scope(), &mut regions);
        regions
    }
    /// Current actual-layout focus result of the retained original owner.
    pub fn required_focus_result(&self, id: ComponentId) -> Option<RequiredFocusResult> {
        self.scope()
            .find_active(id)?
            .component
            .required_focus_result()
    }
    pub fn focused(&self) -> Option<ComponentId> {
        self.focused
    }
    pub fn tree_generation(&self) -> u64 {
        self.tree_generation
    }
    pub fn has_modal(&self) -> bool {
        self.modal.is_some()
    }
    pub fn has_overlay(&self) -> bool {
        !self.overlay_scopes.is_empty() || !self.popover_order.is_empty()
    }
    pub fn has_marked_text(&self) -> bool {
        self.focused_text().is_some_and(|s| s.marked().is_some())
    }
    pub fn command_parent_index_rebuild_count(&self) -> u64 {
        self.command_parent_index_rebuilds.get()
    }
    fn ensure_command_parent_cache(&self) {
        let scope = self.scope();
        let needs_rebuild =
            self.command_parent_cache.borrow().as_ref().is_none_or(|c| {
                c.tree_generation != self.tree_generation || c.scope_root != scope.id
            });
        if needs_rebuild {
            let built = command::ParentIndexCache::build(self.tree_generation, scope);
            *self.command_parent_cache.borrow_mut() = Some(built);
            self.command_parent_index_rebuilds
                .set(self.command_parent_index_rebuilds.get() + 1);
        }
    }
    pub(super) fn prune_stale_command_responders(&mut self) {
        if self.command_responders.is_empty() {
            return;
        }
        self.ensure_command_parent_cache();
        let cache_ref = self.command_parent_cache.borrow();
        let Some(cache) = cache_ref.as_ref() else {
            return;
        };
        self.command_responders.retain(|id, responder| {
            cache
                .entries
                .get(id)
                .is_some_and(|&(_, node_mount)| node_mount == responder.mount)
        });
    }
    fn active_path_nodes(
        &self,
        target: ComponentId,
        expected_mount: Option<u64>,
    ) -> Option<Vec<(ComponentId, u64)>> {
        self.ensure_command_parent_cache();
        let path = self
            .command_parent_cache
            .borrow()
            .as_ref()?
            .root_to_leaf_path(target)?;
        let scope = self.scope();
        let &(root_id, root_mount) = path.first()?;
        if scope.id != root_id || scope.mount != root_mount || !scope.active() {
            return None;
        }
        let mut node = scope;
        for &(step_id, step_mount) in &path[1..] {
            let next = node
                .component
                .children()
                .iter()
                .find(|child| child.id == step_id)?;
            if !next.active() || next.mount != step_mount {
                return None;
            }
            node = next;
        }
        if let Some(expected) = expected_mount
            && node.mount != expected
        {
            return None;
        }
        Some(path)
    }
    /// Verify whether `(id, mount)` is currently active and mounted in the active scope.
    pub fn is_mounted_in_scope(&self, id: ComponentId, mount: u64) -> bool {
        self.active_path_nodes(id, Some(mount)).is_some()
    }
    /// Register a command responder bound to the current mount identity of `id`.
    /// Query MUST be pure and repeatable; execution runs at most once after re-validation.
    pub fn register_command_responder(
        &mut self,
        id: ComponentId,
        query: impl Fn(&ContentHost, ComponentId, u64) -> CommandStatus + 'static,
        execute: impl FnMut(&mut ContentHost, ComponentId, u64) -> Result<(), String> + 'static,
    ) -> Result<u64, CompositionError> {
        self.prune_stale_command_responders();
        let mount = self
            .scope()
            .find_active(id)
            .ok_or(CompositionError::MissingId(id))?
            .mount;
        let token = self.next_command_responder_token;
        self.next_command_responder_token = self.next_command_responder_token.saturating_add(1);
        self.executing_command_responders
            .retain(|&(exec_id, _)| exec_id != id);
        self.command_responders.insert(
            id,
            command::ComponentCommandResponder {
                token,
                mount,
                query: Box::new(query),
                execute: Box::new(execute),
            },
        );
        Ok(mount)
    }
    pub fn unregister_command_responder(&mut self, id: ComponentId) {
        self.command_responders.remove(&id);
        self.executing_command_responders
            .retain(|&(exec_id, _)| exec_id != id);
    }
    /// Walk the active mounted path leaf-to-root for `command` without side effects.
    ///
    /// Returns `(status, matched_target)`. Each node along the path is visited at most once.
    /// With no explicit target and no registered component responders, returns
    /// `(CommandStatus::Unsupported, None)` in O(1) without scanning the tree.
    pub fn query_command_chain(
        &self,
        command: u64,
        explicit_target: Option<(ComponentId, u64)>,
    ) -> (CommandStatus, Option<(ComponentId, u64)>) {
        if let Some((target_id, expected_mount)) = explicit_target {
            let Some(path) = self.active_path_nodes(target_id, Some(expected_mount)) else {
                return (
                    CommandStatus::disabled_with_reason("Stale component target"),
                    None,
                );
            };
            if self.command_responders.is_empty() {
                return (CommandStatus::Unsupported, None);
            }
            return self.walk_command_path(&path, command);
        }
        if self.command_responders.is_empty() {
            return (CommandStatus::Unsupported, None);
        }
        let path = self
            .focused
            .and_then(|id| self.active_path_nodes(id, None))
            .or_else(|| self.active_path_nodes(self.scope().id, None));
        let Some(path) = path else {
            return (CommandStatus::Unsupported, None);
        };
        self.walk_command_path(&path, command)
    }
    fn walk_command_path(
        &self,
        path: &[(ComponentId, u64)],
        command: u64,
    ) -> (CommandStatus, Option<(ComponentId, u64)>) {
        for &(id, mount) in path.iter().rev() {
            if let Some(responder) = self.command_responders.get(&id)
                && responder.mount == mount
            {
                let status = (responder.query)(self, id, command);
                if !status.is_unsupported() {
                    return (status, Some((id, mount)));
                }
            }
        }
        (CommandStatus::Unsupported, None)
    }
    /// Execute a previously resolved component command once after re-validating
    /// mount identity, active scope, and `CommandStatus::Enabled`.
    pub fn execute_command_at(
        &mut self,
        id: ComponentId,
        mount: u64,
        command: u64,
    ) -> Result<bool, String> {
        self.prune_stale_command_responders();
        if !self.is_mounted_in_scope(id, mount) {
            return Ok(false);
        }
        let Some(mut responder) = self.command_responders.remove(&id) else {
            return Ok(false);
        };
        if responder.mount != mount {
            self.command_responders.insert(id, responder);
            return Ok(false);
        }
        let status = (responder.query)(self, id, command);
        if !status.is_enabled() {
            self.command_responders.insert(id, responder);
            return Ok(false);
        }
        let token = responder.token;
        self.executing_command_responders.push((id, token));
        let result = (responder.execute)(self, id, command);
        if let Some(pos) = self
            .executing_command_responders
            .iter()
            .position(|&entry| entry == (id, token))
        {
            self.executing_command_responders.remove(pos);
            self.command_responders.entry(id).or_insert(responder);
        }
        self.prune_stale_command_responders();
        result.map(|()| true)
    }
    /// Make a passive container's decorative padding focus an existing editable
    /// descendant. Call after mounting (layout may follow); `None` removes the
    /// declaration. The target's current mount is retained, so replacement or
    /// removal/reinsertion requires an explicit new declaration.
    ///
    /// Real interactive descendants always win, including disabled controls.
    /// A primary down in remaining visible padding changes only focus: it does
    /// not synthesize a pointer/caret event, acquire capture, or create an AX node.
    /// An already-focused editor is left untouched, including preedit/selection.
    /// Hidden, disabled, read-only, foreign or stale targets cannot be redirected.
    pub fn set_padding_focus(
        &mut self,
        owner: ComponentId,
        target: Option<ComponentId>,
    ) -> Result<(), CompositionError> {
        self.bind_padding_focus(owner, target, false)
    }
    /// Opt in to decorative padding focus for an original selectable text
    /// descendant, including read-only text. This uses the same mount, subtree,
    /// active/disabled, clipping, real-child, capture and IME/focus barriers as
    /// `set_padding_focus`; that older API remains editable-only.
    ///
    /// Padding changes only focus. It does not forward pointer coordinates,
    /// move the caret, select a whole row, acquire capture or make text editable.
    /// Direct text input/selection stays with the original text component.
    /// Repeated same-owner padding preserves selection, undo and marked text.
    /// `padding_focus_target` exposes this declaration's same-turn host intent.
    pub fn set_padding_text_focus(
        &mut self,
        owner: ComponentId,
        target: Option<ComponentId>,
    ) -> Result<(), CompositionError> {
        self.bind_padding_focus(owner, target, true)
    }
    pub(super) fn bind_padding_focus(
        &mut self,
        owner: ComponentId,
        target: Option<ComponentId>,
        allow_read_only: bool,
    ) -> Result<(), CompositionError> {
        let node = self
            .scope()
            .find_active(owner)
            .ok_or(CompositionError::MissingId(owner))?;
        let binding = if let Some(id) = target {
            let invalid = CompositionError::InvalidPaddingFocus { owner, target: id };
            if id == owner || node.component.interactive() {
                return Err(invalid);
            }
            let editor = node.padding_text(id, allow_read_only).ok_or(invalid)?;
            Some(PaddingFocusBinding {
                target: id,
                mount: editor.mount,
                allow_read_only,
            })
        } else {
            None
        };
        self.root.find_mut(owner).unwrap().padding_focus = binding;
        Ok(())
    }
    /// Read the original text owner selected by registered decorative
    /// padding for this primary pointer-down. This is not a general hit test:
    /// real controls (including unavailable ones), open overlays, capture and
    /// content outside the current modal scope do not report a padding target.
    /// Use the current rendered layout, as for `event`.
    ///
    /// This query does not reconcile, focus, reveal, deliver an event, acquire
    /// capture or advance an editing/key epoch. Use it only as a same-turn host
    /// policy input, for example to preserve the currently composing editor.
    /// The returned ID is not a reservation: `event` checks the current route
    /// again. Pending stale input ownership may conservatively return `None`
    /// until ordinary event/layout reconciliation has run.
    pub fn padding_focus_target(&self, event: &ContentEvent) -> Option<ComponentId> {
        if !event.is_primary_pointer()
            || self.captured.is_some()
            || self.scope().overlay_id().is_some()
            || self.root.ids(&mut BTreeSet::new()).is_err()
        {
            return None;
        }
        let routing = event.routing_event();
        let ContentEvent::PointerDown(position) = routing.as_ref() else {
            return None;
        };
        match self.scope().padding_focus_at(*position) {
            PaddingFocusHit::Focus(id) => Some(id),
            _ => None,
        }
    }
    /// Capture an eligible focused object's current mount identity. This is a
    /// process-local return intent, not a persistent or user-assigned key.
    pub fn capture_focus(&self) -> Option<(ComponentId, u64)> {
        self.focused.and_then(|id| {
            self.scope()
                .find_active(id)
                .filter(|caller| {
                    caller.component.focusable() && !caller.component.semantics().disabled
                })
                .map(|caller| (id, caller.mount))
        })
    }
    pub(super) fn capture_focus_fallbacks_in(
        &self,
        scope: &Content,
        trigger: (ComponentId, u64),
    ) -> Vec<(ComponentId, u64)> {
        fn find_parent(node: &Content, target: ComponentId) -> Option<&Content> {
            if node
                .component
                .children()
                .iter()
                .any(|child| child.id == target)
            {
                return Some(node);
            }
            node.component
                .children()
                .iter()
                .find_map(|child| find_parent(child, target))
        }
        fn outward_neighbors(ids: &[ComponentId], pivot: ComponentId, out: &mut Vec<ComponentId>) {
            let Some(pos) = ids.iter().position(|&id| id == pivot) else {
                return;
            };
            let max_dist = pos.max(ids.len().saturating_sub(pos + 1));
            for dist in 1..=max_dist {
                if let Some(&next) = ids.get(pos + dist)
                    && !out.contains(&next)
                {
                    out.push(next);
                }
                if let Some(prev_idx) = pos.checked_sub(dist)
                    && let Some(&prev) = ids.get(prev_idx)
                    && !out.contains(&prev)
                {
                    out.push(prev);
                }
            }
        }
        let mut ordered = Vec::new();
        if let Some(parent) = find_parent(scope, trigger.0) {
            let mut sibling_ids = Vec::new();
            parent.focus_ids(&mut sibling_ids);
            outward_neighbors(&sibling_ids, trigger.0, &mut ordered);
        }
        let mut scope_ids = Vec::new();
        scope.focus_ids(&mut scope_ids);
        outward_neighbors(&scope_ids, trigger.0, &mut ordered);
        ordered
            .into_iter()
            .filter_map(|id| {
                scope
                    .find_active(id)
                    .filter(|node| {
                        node.component.focusable() && !node.component.semantics().disabled
                    })
                    .map(|node| (id, node.mount))
            })
            .collect()
    }
    /// Explicitly finish a temporary presentation's return-focus intent.
    /// Reorder preserves identity; replacement/remount/unavailability clears
    /// focus instead. Returns whether the focus owner changed, like `focus`.
    pub fn restore_focus(&mut self, captured: Option<(ComponentId, u64)>) -> bool {
        self.restore_focus_with_fallbacks(captured, &[])
    }
    pub(super) fn restore_focus_with_fallbacks(
        &mut self,
        captured: Option<(ComponentId, u64)>,
        fallbacks: &[(ComponentId, u64)],
    ) -> bool {
        let eligible = |id: ComponentId, mount: u64| {
            self.scope().find_active(id).is_some_and(|caller| {
                caller.mount == mount
                    && caller.component.focusable()
                    && !caller.component.semantics().disabled
            })
        };
        let target = captured
            .filter(|&(id, mount)| eligible(id, mount))
            .map(|(id, _)| id)
            .or_else(|| {
                captured.and_then(|_| {
                    fallbacks
                        .iter()
                        .copied()
                        .find(|&(id, mount)| eligible(id, mount))
                        .map(|(id, _)| id)
                })
            });
        self.focus(target, true)
    }
    fn check_text_services(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<(), CompositionError> {
        let paint_icons = self
            .presented_dialog
            .and_then(|id| self.root.find(id))
            .and_then(|node| {
                node.component
                    .children()
                    .iter()
                    .find_map(Content::needs_icons)
            });
        if let Some(id) = self.root.needs_icons().or(paint_icons)
            && text.icon_renderer().is_none()
        {
            self.cancel_pointer_capture();
            return Err(CompositionError::MissingIconServices(id));
        }
        let paint_text = self
            .presented_dialog
            .and_then(|id| self.root.find(id))
            .and_then(|node| {
                node.component
                    .children()
                    .iter()
                    .find_map(Content::needs_text)
            });
        if let Some(id) = self.root.needs_text().or(paint_text)
            && text.text_surface_host().is_none()
        {
            self.cancel();
            if let Some(dialog) = self
                .presented_dialog
                .take()
                .and_then(|id| self.root.find_mut(id))
                .and_then(|node| node.component_mut::<DialogContent>())
            {
                dialog.clear_presentation();
            }
            return Err(CompositionError::MissingTextServices(id));
        }
        Ok(())
    }
    /// Original frame and clip passed to the last successful render. This is
    /// remembered application allocation, not current geometry authorization;
    /// reading it does not refresh layout or validate pending mutations.
    pub fn last_layout_allocation(&self) -> Option<(Rect, Rect)> {
        self.last_layout
    }
    /// Supports activation changes during measure/arrange. Required text
    /// services are checked at entry and after each layout stage, before paint
    /// and modal focus selection. On failure, do not publish native text/AX
    /// layout from that frame. Application layout mutations are retained;
    /// transient input ownership is cancelled as for entry preflight failure.
    /// A valid backend can complete the next frame without replacing editors.
    pub fn render(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        self.render_into(scene, None, text, frame, clip, palette)
    }
    /// Arrange once and paint the original body and overlays into separate layers.
    pub fn render_layers(
        &mut self,
        scene: &mut Scene,
        overlays: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        if self.can_repaint_current()
            && self.last_layout == Some((frame, clip))
            && self
                .repaint_current_into(scene, Some(overlays), text, frame, clip, palette)
                .is_ok()
        {
            return Ok(());
        }
        self.render_into(scene, Some(overlays), text, frame, clip, palette)
    }
    pub(super) fn render_into(
        &mut self,
        scene: &mut Scene,
        overlays: Option<&mut Scene>,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        let mut layout_requested = false;
        let mut paint_requested = false;
        let active = self.window_active;
        let text_reduce_transparency = text.reduce_transparency();
        let effective_direction = if self.layout_direction.is_rtl() {
            crate::layout::LayoutDirection::Rtl
        } else {
            text.layout_direction()
        };
        let mut directed = containers::DirectionTextAdapter(text, self.layout_direction);
        let result = self.render_frame(
            scene,
            overlays,
            &mut directed,
            &mut layout_requested,
            &mut paint_requested,
            active,
            frame,
            clip,
            palette,
        );
        self.layout_animation_frame_requested = result.is_ok() && layout_requested;
        self.animation_frame_requested = result.is_ok() && (layout_requested || paint_requested);
        self.last_layout = result.is_ok().then_some((frame, clip));
        self.last_render_stamp = result
            .is_ok()
            .then(|| self.reveal_clock.stamp().ok())
            .flatten();
        self.last_render_geometry = result
            .is_ok()
            .then(|| self.current_geometry_stamp())
            .flatten();
        self.last_palette = result.is_ok().then_some(palette);
        self.last_surface = result
            .is_ok()
            .then_some((self.inherited_surface, self.inherited_surface_declared));
        self.last_reduce_transparency = result
            .is_ok()
            .then_some(self.reduce_transparency || text_reduce_transparency);
        self.last_layout_direction = result.is_ok().then_some(effective_direction);
        if result.is_ok() {
            self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
        } else if let Err(error) = &result {
            notice::clear_samples(&mut self.root);
            self.fail_item_reveal(ContentRevealError::Layout(*error));
        }
        result
    }
    /// Repaint the exact last-arranged tree for a display-only refresh. This
    /// reuses its frozen curve geometry and painter without layout or a new
    /// geometry generation; stale geometry/input/theme is rejected.
    pub fn repaint_current(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        self.repaint_current_into(scene, None, text, frame, clip, palette)
    }
    pub(super) fn repaint_current_into(
        &mut self,
        scene: &mut Scene,
        mut overlays: Option<&mut Scene>,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        if let Some(error) = scene.composition_error() {
            return Err(CompositionError::SceneFragment(error));
        }
        if let Some(error) = overlays.as_deref().and_then(Scene::composition_error) {
            return Err(CompositionError::SceneFragment(error));
        }
        if self.reading_transaction {
            return Err(CompositionError::ReadingTransactionInProgress);
        }
        let current_geometry =
            self.current_geometry_stamp()
                .ok_or(CompositionError::CurveGeometry(
                    tekes_ui_scene::ClipError::StaleShapeKey,
                ))?;
        let snapshot_current = self
            .geometry_snapshot()
            .is_some_and(|snapshot| snapshot.is_current());
        let text_reduce_transparency = text.reduce_transparency();
        let effective_direction = if self.layout_direction.is_rtl() {
            crate::layout::LayoutDirection::Rtl
        } else {
            text.layout_direction()
        };
        if self.dirty
            || self.reveal_clock.pending
            || self.layout_animation_frame_requested
            || self.last_layout != Some((frame, clip))
            || self.last_render_geometry != Some(current_geometry)
            || self.last_palette != Some(palette)
            || self.last_surface != Some((self.inherited_surface, self.inherited_surface_declared))
            || self.last_reduce_transparency
                != Some(self.reduce_transparency || text_reduce_transparency)
            || self.last_layout_direction != Some(effective_direction)
            || !snapshot_current
            || !self.active_curve_geometry_is_current()
        {
            return Err(CompositionError::CurveGeometry(
                tekes_ui_scene::ClipError::StaleShapeKey,
            ));
        }
        if let Some(table) = &self.curve_shapes {
            scene
                .try_import_clip_shapes(table, Default::default())
                .map_err(CompositionError::SceneFragment)?;
            if let Some(overlays) = overlays.as_deref_mut() {
                overlays
                    .try_import_clip_shapes(table, Default::default())
                    .map_err(CompositionError::SceneFragment)?;
            }
        }
        let mut requested = false;
        let active = self.window_active;
        let mut directed = containers::DirectionTextAdapter(text, self.layout_direction);
        let result = self.paint_current_frame(
            scene,
            overlays,
            &mut FrameTextAdapter(&mut directed, Some(&mut requested), active),
            frame,
            clip,
            palette,
        );
        if result.is_ok() {
            self.animation_frame_requested = requested;
        }
        result
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_frame(
        &mut self,
        scene: &mut Scene,
        mut overlays: Option<&mut Scene>,
        text: &mut dyn ButtonTextRenderer,
        layout_requested: &mut bool,
        paint_requested: &mut bool,
        active: bool,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        if let Some(error) = scene.composition_error() {
            return Err(CompositionError::SceneFragment(error));
        }
        if let Some(error) = overlays.as_deref().and_then(Scene::composition_error) {
            return Err(CompositionError::SceneFragment(error));
        }
        if self.reading_transaction {
            return Err(CompositionError::ReadingTransactionInProgress);
        }
        self.preflight_empty_state_structures()?;
        self.preflight_notice_structures()?;
        self.root.refresh_activity(self.window_active);
        if let Err(e) = self.validate_ids_if_needed() {
            self.cancel();
            return Err(e);
        }
        self.root
            .reconcile_presentation_runnable(self.window_active);
        self.root.validate_curve_tree(false)?;
        // Reject a changed attachment/mount before ticking any old navigation.
        self.observe_item_reveal();
        self.reveal_clock.invalidate_geometry();
        // The Host clock withdraws geometry during layout. Publish the final
        // replacement context after arrange instead of reporting an intermediate
        // removal, which would cancel a remote gesture even on an unchanged
        // parent mask. Lifecycle and actual removal still publish None.
        {
            let mut layout_text = FrameTextAdapter(text, Some(layout_requested), active);
            self.layout_preflighted(&mut layout_text, frame, clip)?;
            self.freeze_curve_geometry()?;
            self.reveal_clock.pending = false;
            if let Some(result) = self.apply_list_navigation_reveal() {
                if result.is_ok_and(|outcome| outcome.changed) {
                    self.reveal_clock.invalidate_geometry();
                    self.layout_preflighted(&mut layout_text, frame, clip)?;
                }
                if result.is_ok() {
                    // Even a stationary accepted commit retires the old geometry
                    // lease; publish the final geometry before importing/painting.
                    self.freeze_curve_geometry()?;
                    self.reveal_clock.pending = false;
                }
                // Planner refusals are recorded on the original List. They do not
                // turn a valid clipped/unsupported presentation into a render error.
            }
            if let Some(table) = &self.curve_shapes {
                scene
                    .try_import_clip_shapes(table, Default::default())
                    .map_err(CompositionError::SceneFragment)?;
                if let Some(overlays) = overlays.as_deref_mut() {
                    overlays
                        .try_import_clip_shapes(table, Default::default())
                        .map_err(CompositionError::SceneFragment)?;
                }
            }
            self.reveal_clock.pending = false;
            self.observe_item_reveal();
            self.advance_notices(&mut layout_text)?;
        }
        self.reconcile_active_inputs();
        if self.modal_focus_pending && self.focused.is_none() {
            self.modal_focus_pending = false;
            let mut ids = Vec::new();
            self.scope().focus_ids(&mut ids);
            let (target, auto_destructive) = self
                .modal
                .and_then(|(dialog_id, _)| self.root.find(dialog_id))
                .and_then(|node| node.component::<DialogContent>())
                .map_or_else(
                    || (ids.first().copied(), None),
                    |dialog| {
                        if let Some(explicit) = dialog.initial_focus().filter(|id| ids.contains(id))
                        {
                            (Some(explicit), None)
                        } else if let Some(safe) = ids
                            .iter()
                            .copied()
                            .find(|&id| !dialog.is_destructive_target(id))
                        {
                            (Some(safe), None)
                        } else {
                            let first = ids.first().copied();
                            let guard = first.filter(|&id| dialog.is_destructive_target(id));
                            (first, guard)
                        }
                    },
                );
            self.focus(target, true);
            if self.focused == auto_destructive {
                self.modal_destructive_guard = auto_destructive;
            }
        }
        let mut paint_text = FrameTextAdapter(text, Some(paint_requested), active);
        self.paint_current_frame(scene, overlays, &mut paint_text, frame, clip, palette)
    }
    pub(super) fn paint_current_frame(
        &mut self,
        scene: &mut Scene,
        overlays: Option<&mut Scene>,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        let paint_id = self.presented_dialog;
        let effective_direction = if self.layout_direction.is_rtl() {
            crate::layout::LayoutDirection::Rtl
        } else {
            text.layout_direction()
        };
        let mut theme = ContentTheme::from(palette)
            .with_reduce_transparency(self.reduce_transparency || text.reduce_transparency())
            .with_layout_direction(effective_direction);
        if self.inherited_surface_declared {
            theme = theme
                .with_surface(self.inherited_surface)
                .expect("validated inherited Surface");
        }
        if self.focus_flags_dirty {
            self.root.refresh_focus_flags();
            self.focus_flags_dirty = false;
        }
        self.root
            .paint_except(scene, text, theme, paint_id, self.focused);
        if overlays.is_some()
            && let Some(error) = scene.composition_error()
        {
            return Err(CompositionError::SceneFragment(error));
        }
        let scene = overlays.unwrap_or(scene);
        if self.modal.is_none() {
            self.root.paint_overlays(scene, text, theme);
        }
        self.paint_registered_popovers(scene, text, theme);
        if let Some(id) = paint_id {
            let dialog_theme = self.root.theme_for(id, theme);
            if let (Some(node), Some(dialog_theme)) = (self.root.find_mut(id), dialog_theme) {
                let presented = node
                    .component::<DialogContent>()
                    .is_some_and(DialogContent::is_presented);
                if presented && node.visible().is_some() {
                    // Rebuild all glyph/image geometry in this host frame, including
                    // exit frames. OverlayPresence must never replay stale atlas slots.
                    let mut current = scene.fragment();
                    scene_dialog_contents(node, &mut current, text, dialog_theme);
                    let (frame, clip) = (node.frame, node.clip);
                    node.component_mut::<DialogContent>()
                        .expect("dialog paint owner")
                        .try_present(scene, text, frame, clip, dialog_theme, Some(current))
                        .map_err(|error| {
                            scene.record_composition_error(error);
                            CompositionError::SceneFragment(error)
                        })?;
                } else if let Some(dialog) = node.component_mut::<DialogContent>() {
                    dialog.clear_presentation();
                }
                if node
                    .component::<DialogContent>()
                    .is_none_or(|d| !d.is_presented())
                {
                    self.presented_dialog = None;
                }
            } else {
                self.presented_dialog = None;
            }
        }
        if let Some((owner, reason)) = self.root.icon_failure().or_else(|| {
            self.presented_dialog
                .and_then(|id| self.root.find(id))
                .and_then(|node| {
                    node.component
                        .children()
                        .iter()
                        .find_map(Content::icon_failure)
                })
        }) {
            self.cancel_pointer_capture();
            return Err(CompositionError::IconResource { owner, reason });
        }
        if let Some(id) = self.root.label_failure() {
            self.cancel();
            return Err(CompositionError::MissingLabelServices(id));
        }
        if !self.help_overlay_deferred {
            self.render_help(scene, text, frame, clip, palette);
        }
        if let Some(error) = scene.composition_error() {
            return Err(CompositionError::SceneFragment(error));
        }
        self.dirty = false;
        self.paint_dirty = false;
        Ok(())
    }
    // render_frame already checked the adapter boundary before legacy ID-error
    // cancellation.
    pub(super) fn layout_preflighted(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
    ) -> Result<Rect, CompositionError> {
        let requested = (frame, clip);
        if self
            .last_layout
            .is_some_and(|previous| previous != requested)
        {
            self.interrupt_item_reveal_layout();
        }
        self.last_layout = None;
        self.check_text_services(text)?;
        let effective_direction = if self.layout_direction.is_rtl() {
            crate::layout::LayoutDirection::Rtl
        } else {
            text.layout_direction()
        };
        let label_metrics = HostLabelMetricsKey::capture(text, effective_direction);
        let should_reset_labels = self.last_label_metrics
            != Some((label_metrics, self.tree_generation))
            || !self.root.verify_cached_label_capabilities(text);
        self.last_label_metrics = None;
        if should_reset_labels {
            self.root.reset_label_layouts();
            self.label_layout_reset_count += 1;
        }
        self.prepare_split_layout(frame, clip);
        let overlay_bounds = requested.0.intersection(&requested.1).unwrap_or_default();
        propagate_overlay_bounds(&mut self.root, Some(overlay_bounds));
        let measured = self.root.measure(text, frame.size);
        self.check_text_services(text)?;
        if let Some(id) = self.root.label_failure() {
            self.cancel();
            return Err(CompositionError::MissingLabelServices(id));
        }
        let frame = clean_rect(Rect::new(
            frame.min_x(),
            frame.min_y(),
            frame.size.width,
            frame.size.height.max(measured.size.height),
        ));
        self.root.arrange(text, frame, clip);
        self.finish_split_layout();
        self.arrange_popovers(text, requested.0, requested.1);
        self.arrange_context_menus(requested.0, requested.1);
        self.arrange_hover_previews(text, requested.0, requested.1);
        self.check_text_services(text)?;
        if let Some(id) = self.root.label_failure() {
            self.cancel();
            return Err(CompositionError::MissingLabelServices(id));
        }
        self.root.refresh_activity(self.window_active);
        self.root.notify_presentation_runnable(self.window_active);
        self.publish_checkbox_exposures()?;
        self.publish_empty_state_exposures()?;
        self.publish_notice_exposures()?;
        self.last_label_metrics = Some((label_metrics, self.tree_generation));
        self.focus_flags_dirty = false;
        self.last_layout = Some(requested);
        Ok(frame)
    }
    pub(super) fn reconcile_active_inputs(&mut self) {
        self.reconcile_popovers();
        self.reconcile_context_menus();
        self.reconcile_hover_previews();
        self.root.refresh_activity(self.window_active);
        self.root
            .reconcile_presentation_runnable(self.window_active);
        if self
            .modal
            .is_some_and(|(id, _)| self.root.find_active(id).is_none())
        {
            self.close_dialog();
            self.clear_dialog_presentation();
        }
        if self
            .presented_dialog
            .is_some_and(|id| self.root.find_in_active_ancestors(id).is_none())
        {
            self.clear_dialog_presentation();
        }
        self.reconcile_overlay_scopes();
        if self.captured.is_some_and(|id| {
            self.root.find_active(id).is_none_or(|c| {
                self.captured_mount != Some(c.mount)
                    || c.visible().is_none()
                    || c.component.semantics().disabled
                    || !c.component.pointer_capture_current()
                    || c.component::<ComboBoxContent>()
                        .is_some_and(|combo| !combo.capture_current(self.captured_overlay))
            })
        }) {
            if let Some(c) = self.captured.take().and_then(|id| self.root.find_mut(id)) {
                if c.component::<ComboBoxContent>().is_some()
                    && self.captured_mount == Some(c.mount)
                {
                    self.retired_combo_release = true;
                    c.component.cancel_pointer();
                    c.component
                        .event(&ContentEvent::PointerMove(Point::new(f32::MIN, f32::MIN)));
                } else {
                    c.component.event(&ContentEvent::Cancel);
                }
            }
            self.captured_mount = None;
            self.captured_overlay = false;
            self.captured_overlay_handler = false;
            self.dirty = true;
        }
        if let Some(id) = self.focused.filter(|id| {
            self.captured != Some(*id)
                && self
                    .scope()
                    .find_active(*id)
                    .is_none_or(|c| !c.component.focusable() || c.component.semantics().disabled)
        }) && matches!(
            self.admit_ordinary_focus(None, false, None, action_preparation::FocusOrigin::Direct),
            action_preparation::FocusAdmission::Accepted { .. }
        ) {
            // Cancel belongs to a committed departure. A refused unmark must
            // preserve the original editor's pointer/scroll interaction too.
            if let Some(c) = self.root.find_mut(id) {
                c.component.event(&ContentEvent::Cancel);
            }
        }
        self.reconcile_deferred_text_key();
        self.reconcile_text_wheel();
        self.reconcile_list_navigation_reveal();
        self.inputs_reconciled = true;
    }
    pub fn focus_modality(&self) -> FocusModality {
        self.focus_modality
    }
    pub fn focus_visible_for_modality(&self) -> bool {
        self.focus_modality == FocusModality::Keyboard
    }
    pub fn focus_preserving_modality(&mut self, id: Option<ComponentId>) -> bool {
        let visible = self.focus_visible_for_modality();
        self.focus(id, visible)
    }
    pub fn focus(&mut self, id: Option<ComponentId>, visible: bool) -> bool {
        self.modal_destructive_guard = None;
        let changed = matches!(
            self.admit_ordinary_focus(id, visible, None, action_preparation::FocusOrigin::Direct),
            action_preparation::FocusAdmission::Accepted { changed: true }
        );
        if changed {
            self.focus_flags_dirty = true;
            self.inputs_reconciled = false;
            self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
        }
        if let Some(focused) = self.focused {
            self.root.sync_enclosing_toolbar_focus(focused);
        }
        self.reconcile_text_wheel();
        self.reconcile_list_navigation_reveal();
        changed
    }
    /// Disable ordinary boundary wrapping for an embedded host. Modal and
    /// interactive overlay scopes still keep traversal inside their owner.
    pub fn set_focus_wrap(&mut self, wrap: bool) {
        self.focus_wrap = wrap;
    }
    /// Enter the first/last eligible original owner in the current input scope.
    /// Composing editors retain their existing Tab/IME boundary; accepted entry
    /// uses the same focus/reveal admission and traversal direction as Tab.
    pub fn enter_focus(&mut self, reverse: bool) -> bool {
        if self.is_composing() {
            return false;
        }
        let mut ids = Vec::new();
        self.scope().focus_ids(&mut ids);
        let target = if reverse { ids.last() } else { ids.first() }.copied();
        let changed = matches!(
            self.admit_ordinary_focus(
                target,
                true,
                Some(reverse),
                action_preparation::FocusOrigin::Traversal
            ),
            action_preparation::FocusAdmission::Accepted { changed: true }
        );
        if changed {
            self.focus_flags_dirty = true;
            self.inputs_reconciled = false;
            self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
        }
        changed
    }
    /// Whether the last event may continue to the enclosing host. A handled
    /// event can bubble, so consumed alone is not a propagation decision.
    /// Modal, IME and system command barriers remain authoritative.
    pub fn event_bubbled(&self) -> bool {
        self.event_bubbled.unwrap_or(false)
    }
    /// Whether the last pointer delivery requested activation focus, including
    /// a click on an already focused owner. Read-only original routing outcome.
    pub fn pointer_focus_requested(&self) -> bool {
        self.pointer_focus_requested
    }
    /// Result of the most recent accepted reading wheel, not a queued callback.
    /// A replaced, inactive, disabled or out-of-scope source is no longer current.
    pub fn reading_scroll_source(&self) -> Option<(ComponentId, u64)> {
        if !self.window_active {
            return None;
        }
        let (id, mount) = self.reading_scroll_source?;
        self.scope()
            .find_active(id)
            .filter(|node| node.mount == mount && !node.component.semantics().disabled)
            .map(|_| (id, mount))
    }
    pub(super) fn record_reading_scroll(
        &mut self,
        event: &ContentEvent,
        id: ComponentId,
        response: &ContentResponse,
    ) {
        let ContentEvent::Scroll { position, .. } = event else {
            return;
        };
        if response.consumed
            && let Some(node) = self.scope().find_active(id)
            && node
                .visible()
                .is_some_and(|frame| frame.contains(*position))
            && node.curve_contains(*position)
            && !node.component.semantics().disabled
            && node.component.reading_scroll_source()
        {
            self.reading_scroll_source = Some((id, node.mount));
        }
    }
    pub fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        if matches!(event, ContentEvent::Scroll { .. }) && self.text_wheel_dispatch.is_none() {
            // Compatibility packets carry no gesture provenance and cannot continue a lease.
            self.retire_text_wheel();
        }
        self.reading_scroll_source = None;
        self.pointer_focus_requested = false;
        if !self.window_active {
            return ContentResponse::default();
        }
        if self.search_pointer_blocked(event) {
            return ContentResponse::default();
        }
        if self.modal.is_none() {
            self.modal_destructive_guard = None;
        } else if let Some(guarded) = self.modal_destructive_guard {
            if self.focused != Some(guarded) {
                self.modal_destructive_guard = None;
            } else {
                let routed_guard = event.routing_event();
                match routed_guard.as_ref() {
                    ContentEvent::Key {
                        key: ControlKey::Enter,
                        down: true,
                    }
                    | ContentEvent::TextCommand(
                        TextEditCommand::InsertNewline | TextEditCommand::InsertLineBreak,
                    ) if !self.is_composing() => {
                        self.modal_destructive_guard = None;
                        self.event_bubbled = Some(false);
                        return ContentResponse::consumed(false);
                    }
                    ContentEvent::Key {
                        key: ControlKey::Tab { .. },
                        down: true,
                    }
                    | ContentEvent::PointerDown(_)
                    | ContentEvent::Cancel => {
                        self.modal_destructive_guard = None;
                    }
                    _ => {}
                }
            }
        }
        let passive_pointer_move = matches!(event, ContentEvent::PointerMove(_))
            || matches!(
                event,
                ContentEvent::Pointer(p)
                    if p.button.is_none()
                        && matches!(
                            p.phase,
                            PointerPhase::Move | PointerPhase::Enter | PointerPhase::Exit
                        )
            );
        let passive_noop_candidate = passive_pointer_move
            || matches!(
                event,
                ContentEvent::Key { .. }
                    | ContentEvent::KeyInput(_)
                    | ContentEvent::TextKeyStart { .. }
                    | ContentEvent::TextKeyEnd { .. }
                    | ContentEvent::Scroll { .. }
            );
        let pre_event_state = passive_noop_candidate.then(|| self.passive_event_snapshot());
        if !passive_noop_candidate {
            self.reveal_clock.invalidate_input();
            self.inputs_reconciled = false;
            self.focus_flags_dirty = true;
            self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
        } else {
            // Advance HostRevealPlan's input stamp so pending reveal plans
            // reject as StalePlan after any PointerMove/passive event, without
            // retiring geometry_lease or forcing full layout/AX rebuild.
            self.reveal_clock.invalidate_input_stamp();
        }
        self.event_bubbled = None;
        let overlay_barrier = self.overlay_scope_id().is_some();
        let reader_lease = self.focused.and_then(|id| {
            let owner = self.scope().find_active(id)?;
            let surface = owner.component.text_surface()?;
            (surface.input.read_only && !surface.input.disabled).then_some((
                id,
                owner.mount,
                self.focus_epoch,
                surface.input.controlled_binding(),
            ))
        });
        let completing_navigation = self.completing_reading_navigation(event);
        let previous_caret = self.focused.and_then(|id| {
            self.focused_text()
                .filter(|surface| {
                    surface.presentation == crate::TextSurfacePresentation::Content
                        && surface.input.read_only
                })
                .map(|surface| (id, surface.input.caret))
        });
        let last_key_delegated = matches!(event, ContentEvent::TextKeyEnd { .. })
            && self.text_keys.last().is_some_and(|f| f.delegated);
        let mut result = self.key_routed_event(event);
        let fast_passive_hover = passive_pointer_move
            && self.captured.is_none()
            && !result.consumed
            && !result.capture_pointer
            && !result.activated
            && !self.pointer_focus_requested
            && pre_event_state
                .as_ref()
                .is_some_and(|before| self.passive_event_snapshot() == *before);
        if !fast_passive_hover {
            self.inputs_reconciled = false;
        }
        self.reconcile_active_inputs_if_needed();
        let routed = event.routing_event();
        let navigation = matches!(
            &*routed,
            ContentEvent::Key {
                key: ControlKey::Left
                    | ControlKey::Right
                    | ControlKey::Up
                    | ControlKey::Down
                    | ControlKey::Home
                    | ControlKey::End,
                down: true,
            }
        ) || matches!(&*routed, ContentEvent::TextCommand(command)
            if command.is_movement() || *command == TextEditCommand::SelectAll);
        // A consumed key is a reading intent only if the original reader
        // accepted navigation, not merely because an IME/host barrier consumed it.
        let delivered_navigation = navigation && self.event_bubbled.is_some()
            || completing_navigation
                && result.text_key.is_some_and(|key| {
                    key.disposition == TextKeyDisposition::EditHandled
                        && key.target == reader_lease.map(|lease| lease.0)
                });
        let reading_source = match &*routed {
            ContentEvent::PointerDown(_)
                if event.is_primary_pointer() && result.capture_pointer =>
            {
                self.captured.and_then(|id| {
                    let mount = self.captured_mount?;
                    self.root
                        .find_active(id)
                        .filter(|owner| owner.mount == mount)
                        .map(|_| (id, mount))
                })
            }
            ContentEvent::PointerMove(_) if event.is_primary_pointer() && result.changed => {
                self.captured.and_then(|id| {
                    let mount = self.captured_mount?;
                    self.root
                        .find_active(id)
                        .filter(|owner| owner.mount == mount)
                        .map(|_| (id, mount))
                })
            }
            _ if delivered_navigation && result.consumed => {
                reader_lease.and_then(|(id, mount, epoch, binding)| {
                    (self.focused == Some(id)
                        && self.focus_epoch == epoch
                        && self
                            .focused_text()
                            .is_some_and(|s| s.input.controlled_binding() == binding))
                    .then_some((id, mount))
                })
            }
            _ => None,
        };
        if let Some((source, mount)) = reading_source {
            result.changed |= self
                .scope_with_actions()
                .0
                .observe_manual_history(source, mount)
                .unwrap_or(false);
        }
        // Document text has no nested scroll owner. Explicit navigation/drag
        // reveals through the same ancestor path as ordinary focus. Pointer
        // down already called focus(), so must not reveal stale geometry twice.
        let pointer_down = matches!(event, ContentEvent::PointerDown(_))
            || matches!(event, ContentEvent::Pointer(p) if p.phase == PointerPhase::Down);
        if !pointer_down
            && let Some((id, caret)) = previous_caret
            && self.focused == Some(id)
            && let Some(surface) = self.focused_text()
            && surface.input.caret != caret
        {
            let frame = surface.caret();
            match self.plan_host_reveal_rect(
                id,
                frame,
                crate::ScrollRevealOptions {
                    animated: false,
                    ..Default::default()
                },
                &[],
                content_reveal_plan::HostRevealBudget::default(),
            ) {
                Ok(plan) => {
                    let _ = self.commit_host_reveal(plan);
                }
                Err(HostRevealError::UnsupportedLayout) if self.original_reveal_admissible(id) => {
                    self.root.reveal(id, frame);
                }
                Err(_) => {}
            }
        }
        // Preserve the existing modal barrier for hosts which only inspect
        // consumed; explicit bubbling cannot expose background input.
        if self.modal.is_some() || overlay_barrier {
            result.consumed = true;
            self.event_bubbled = Some(false);
        }
        if let Some(before) = pre_event_state {
            let delegated_text_key = (last_key_delegated && result.text_key.is_some())
                || (matches!(event, ContentEvent::TextKeyStart { .. })
                    && self.text_keys.last().is_some_and(|f| f.delegated));
            let provenance_only = matches!(
                event,
                ContentEvent::TextKeyStart { .. } | ContentEvent::TextKeyEnd { .. }
            );
            let snapshot_changed = self.passive_event_snapshot() != before;
            let had_effect = (!provenance_only && result.consumed)
                || delegated_text_key
                || result.changed
                || result.capture_pointer
                || result.activated
                || result.text_key.is_some_and(|key| {
                    !matches!(
                        key.disposition,
                        TextKeyDisposition::Unhandled | TextKeyDisposition::InputConsumed
                    )
                })
                || self.pointer_focus_requested
                || snapshot_changed;
            let pure_hover_visual = passive_pointer_move
                && result.changed
                && !result.consumed
                && !result.capture_pointer
                && !result.activated
                && !self.pointer_focus_requested
                && !snapshot_changed
                && !self.dirty
                && !self.requires_curve_geometry()
                && self.captured.is_none()
                && self.overlay_scope_id().is_none()
                && self.popover_order.is_empty()
                && !self.help.needs_frame();
            if pure_hover_visual {
                self.paint_dirty = true;
            } else if had_effect {
                self.dirty |= result.changed;
                self.reveal_clock.invalidate_input();
                self.inputs_reconciled = false;
                self.focus_flags_dirty = true;
                self.ax_dirty_generation = self.ax_dirty_generation.wrapping_add(1);
            }
        } else {
            self.dirty |= result.changed;
        }
        self.event_bubbled =
            Some(self.modal.is_none() && self.event_bubbled.unwrap_or(!result.consumed));
        result
    }
    fn passive_event_snapshot(&self) -> PassiveEventSnapshot {
        PassiveEventSnapshot {
            dirty: self.dirty,
            reveal_pending: self.reveal_clock.pending,
            focused: self.focused,
            focus_epoch: self.focus_epoch,
            captured: self.captured,
            captured_mount: self.captured_mount,
            modal: self.modal,
            overlays: self.overlay_scopes.len(),
            popovers: self.popover_order.len(),
            actions: self.actions.as_ref().map_or(0, Vec::len),
            text_wheel: self.text_wheel.is_some(),
            text_wheel_retired: self.text_wheel_retired,
            item_reveal: self.item_reveal.is_some(),
            list_navigation_reveal: self.list_navigation_reveal.is_some(),
            help: self.help.visible_request(),
        }
    }
    pub(super) fn retire_text_wheel(&mut self) {
        if let Some(lease) = self.text_wheel.take() {
            // End only the original mount's wheel physics, never pointer/IME/focus.
            if let Some(node) = self.root.find_mut(lease.target)
                && lease.path.last() == Some(&(node.id, node.mount))
                && let Some(field) = node.component_mut::<TextFieldContent>()
            {
                field.surface.scroll.end_gesture();
            }
            self.text_wheel_retired = true;
        }
    }
    pub(super) fn reconcile_text_wheel(&mut self) {
        if self.text_wheel.as_ref().is_some_and(|lease| {
            !self.window_active
                || lease.focus_epoch != self.focus_epoch
                || self.scope().text_wheel_path(lease.target).as_ref() != Some(&lease.path)
                || self.scope().find_active(lease.target).is_none_or(|node| {
                    node.visible().is_none()
                        || node.component.semantics().disabled
                        || node.component::<TextFieldContent>().is_none()
                })
        }) {
            self.retire_text_wheel();
        }
    }
    /// Native phased wheel transport for the original TextField owner. Ordinary
    /// ContentEvent::Scroll and non-TextField consumers retain hit routing.
    pub fn wheel_event(&mut self, wheel: &ContentWheelEvent) -> ContentResponse {
        use ContentWheelPhase as P;
        self.reading_scroll_source = None;
        self.event_bubbled = Some(false);
        self.pointer_focus_requested = false;
        self.reconcile_active_inputs();
        let phased = wheel.precise && (wheel.phase != P::None || wheel.momentum_phase != P::None);
        let starts = phased && matches!(wheel.phase, P::MayBegin | P::Began);
        if starts || !phased {
            self.retire_text_wheel();
            self.text_wheel_retired = false;
        } else if self.text_wheel_retired {
            // Tail packets from a retired mount/blur must not acquire a new owner.
            return ContentResponse::consumed(false);
        }
        if self
            .text_wheel
            .as_ref()
            .is_some_and(|lease| lease.awaiting_momentum)
            && wheel.momentum_phase == P::None
            && wheel.phase == P::Changed
        {
            return ContentResponse::consumed(false);
        }
        self.text_wheel_dispatch = phased.then_some(if starts {
            TextWheelDispatch::Start
        } else {
            TextWheelDispatch::Continue
        });
        let result = self.event(&ContentEvent::Scroll {
            position: wheel.position,
            delta: wheel.delta,
            precise: wheel.precise,
            begin: starts,
            end: matches!(wheel.phase, P::Ended | P::Cancelled)
                || matches!(wheel.momentum_phase, P::Ended | P::Cancelled),
            momentum: wheel.momentum_phase != P::None,
            time: wheel.time,
        });
        self.text_wheel_dispatch = None;
        if wheel.phase == P::Cancelled || matches!(wheel.momentum_phase, P::Ended | P::Cancelled) {
            self.retire_text_wheel();
        } else if wheel.phase == P::Ended
            && wheel.momentum_phase == P::None
            && let Some(lease) = &mut self.text_wheel
        {
            // A finger Ended can be followed by native momentum outside the frame.
            lease.awaiting_momentum = true;
        } else if wheel.momentum_phase != P::None
            && let Some(lease) = &mut self.text_wheel
        {
            lease.awaiting_momentum = false;
        }
        result
    }
    pub fn wheel_event_with_text(
        &mut self,
        wheel: &ContentWheelEvent,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<ContentResponse, CompositionError> {
        self.with_text_input(text, |host| host.wheel_event(wheel))
    }
    /// Use the caller's existing font backend before/after an input callback.
    /// This keeps back-to-back commands and native text queries on the current
    /// paragraph without rendering a GPU frame or inventing a text backend.
    /// Render first and after parent geometry changes, as for ordinary event().
    pub fn event_with_text(
        &mut self,
        event: &ContentEvent,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<ContentResponse, CompositionError> {
        self.reading_scroll_source = None;
        if matches!(event, ContentEvent::Cancel) {
            // Preserve original cancellation before any delegated ack reconciliation.
            return Ok(self.event(event));
        }
        let passive_pointer_move = matches!(event, ContentEvent::PointerMove(_))
            || matches!(
                event,
                ContentEvent::Pointer(p)
                    if p.button.is_none()
                        && matches!(
                            p.phase,
                            PointerPhase::Move | PointerPhase::Enter | PointerPhase::Exit
                        )
            );
        if passive_pointer_move && self.captured.is_none() {
            if let Some(id) = self.root.needs_text()
                && text.text_surface_host().is_none()
            {
                return Err(CompositionError::MissingTextServices(id));
            }
            let before_focused = self.focused;
            let before_dirty = self.dirty;
            let response = self.event(event);
            if self.focused != before_focused || self.dirty != before_dirty {
                self.prepare_focused_text(text);
            }
            return Ok(response);
        }
        self.with_text_input(text, |host| host.event(event))
    }
    /// Run a native text-service operation against the current original owner.
    /// Clipboard claims need the same pre/post layout as ordinary text events.
    pub fn with_text_input<R>(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        dispatch: impl FnOnce(&mut Self) -> R,
    ) -> Result<R, CompositionError> {
        self.reading_scroll_source = None;
        if let Some(id) = self.root.needs_text()
            && text.text_surface_host().is_none()
        {
            return Err(CompositionError::MissingTextServices(id));
        }
        self.prepare_focused_text(text);
        let result = dispatch(self);
        self.prepare_focused_text(text);
        Ok(result)
    }
    pub(super) fn prepare_focused_text(&mut self, text: &mut dyn ButtonTextRenderer) {
        self.reconcile_active_inputs_if_needed();
        if let Some(id) = self.focused
            && self.scope().find_active(id).is_some()
            && let Some(owner) = self.root.find_mut(id)
        {
            owner
                .component
                .prepare_text_input(text, owner.frame, owner.clip);
        }
    }
}

#[cfg(test)]
mod perf_527_528_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use tekes_ui_text::{LabelLayout, LabelOptions, LabelOverflow, Line, Paragraph};
    use tekes_ui_tokens::Theme;

    fn mock_paragraph(
        value: &str,
        role: tekes_ui_tokens::proposal::TextRole,
        type_scale: f32,
        width: f32,
    ) -> Paragraph {
        let line_h = f64::from(role.style().line_height * type_scale);
        let utf16_len = value.encode_utf16().count();
        let line_w = (value.chars().count() as f64 * 7.0 * f64::from(type_scale))
            .min(f64::from(width.max(1.0)));
        Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..utf16_len,
                bytes: 0..value.len(),
                ascent: line_h * 0.8,
                descent: line_h * 0.2,
                leading: 0.0,
                height: line_h,
                top: 0.0,
                baseline_y: line_h * 0.8,
                width: line_w,
                width_trimmed: line_w,
                runs: Vec::new(),
                carets: vec![(0, 0.0), (utf16_len, line_w)],
                graphemes: Vec::new(),
                has_newline: false,
            }],
            height: line_h,
            width: line_w,
            default_line_height: line_h,
            fonts: Vec::new(),
            utf16_len,
        }
    }

    struct CountingLabelText {
        now: std::time::Duration,
        type_scale: f32,
        backing_scale: f32,
        labels_enabled: bool,
        label_shapes: usize,
        animation_requested: bool,
    }
    impl CountingLabelText {
        fn new() -> Self {
            Self {
                now: std::time::Duration::ZERO,
                type_scale: 1.0,
                backing_scale: 2.0,
                labels_enabled: true,
                label_shapes: 0,
                animation_requested: false,
            }
        }
    }
    impl crate::TextSurfaceTextRenderer for CountingLabelText {
        fn push_visible(
            &mut self,
            _: &mut Scene,
            _: &Paragraph,
            _: Point,
            _: tekes_ui_tokens::Rgba,
            _: Rect,
        ) {
        }
    }
    impl crate::TextSurfaceHost for CountingLabelText {
        fn type_scale(&self) -> f32 {
            self.type_scale
        }
        fn shape_surface(
            &mut self,
            value: &str,
            role: tekes_ui_tokens::proposal::TextRole,
            width: Option<f32>,
        ) -> Rc<Paragraph> {
            Rc::new(mock_paragraph(
                value,
                role,
                self.type_scale,
                width.unwrap_or(10_000.),
            ))
        }
        fn shape_label(
            &mut self,
            value: &str,
            role: tekes_ui_tokens::proposal::TextRole,
            width: f32,
            _options: LabelOptions,
        ) -> Option<Rc<LabelLayout>> {
            if !self.labels_enabled {
                return None;
            }
            self.label_shapes += 1;
            let p = mock_paragraph(value, role, self.type_scale, width);
            Some(Rc::new(LabelLayout::new(
                value,
                p,
                f64::from(width),
                0.0,
                Vec::new(),
            )))
        }
    }
    impl ButtonTextRenderer for CountingLabelText {
        fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
            Some(self)
        }
        fn resolved_font_size(&mut self, role: tekes_ui_tokens::proposal::TextRole) -> f32 {
            role.style().size * self.type_scale
        }
        fn backing_scale(&self) -> f32 {
            self.backing_scale
        }
        fn motion_context(&self) -> Option<crate::ControlMotionContext> {
            Some(crate::ControlMotionContext {
                now: self.now,
                reduced_motion: false,
            })
        }
        fn request_animation_frame(&mut self) {
            self.animation_requested = true;
        }
        fn measure(
            &mut self,
            text: &str,
            role: tekes_ui_tokens::proposal::TextRole,
            width: f32,
        ) -> tekes_ui_scene::Size {
            let s = role.style().size * self.type_scale;
            let w = (text.chars().count() as f32 * s * 0.6).min(width);
            let lines = ((text.chars().count() as f32 * s * 0.6) / width.max(1.))
                .ceil()
                .max(1.);
            tekes_ui_scene::Size::new(w, lines * s * 1.4)
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: tekes_ui_tokens::proposal::TextRole,
            _: Rect,
            _: crate::ButtonTextAlign,
            _: tekes_ui_tokens::Rgba,
        ) {
        }
    }

    #[derive(Debug)]
    struct LifecycleProbe {
        measures: Rc<Cell<usize>>,
        arranges: Rc<Cell<usize>>,
        paints: Rc<Cell<usize>>,
        moves: Rc<Cell<usize>>,
        widths: Rc<RefCell<Vec<f32>>>,
        frame: Rect,
        height: f32,
        hovered: bool,
        child: Option<Vec<Content>>,
    }
    struct LeafProbeCounters {
        measures: Rc<Cell<usize>>,
        paints: Rc<Cell<usize>>,
        moves: Rc<Cell<usize>>,
        widths: Rc<RefCell<Vec<f32>>>,
    }

    impl LifecycleProbe {
        fn leaf(height: f32) -> (Self, LeafProbeCounters) {
            let measures = Rc::new(Cell::new(0));
            let arranges = Rc::new(Cell::new(0));
            let paints = Rc::new(Cell::new(0));
            let moves = Rc::new(Cell::new(0));
            let widths = Rc::new(RefCell::new(Vec::new()));
            let probe = Self {
                measures: measures.clone(),
                arranges,
                paints: paints.clone(),
                moves: moves.clone(),
                widths: widths.clone(),
                frame: Rect::default(),
                height,
                hovered: false,
                child: None,
            };
            (
                probe,
                LeafProbeCounters {
                    measures,
                    paints,
                    moves,
                    widths,
                },
            )
        }
        fn wrapping(child: Content) -> (Self, Rc<Cell<usize>>, Rc<Cell<usize>>) {
            let measures = Rc::new(Cell::new(0));
            let arranges = Rc::new(Cell::new(0));
            let probe = Self {
                measures: measures.clone(),
                arranges: arranges.clone(),
                paints: Rc::new(Cell::new(0)),
                moves: Rc::new(Cell::new(0)),
                widths: Rc::new(RefCell::new(Vec::new())),
                frame: Rect::default(),
                height: 0.,
                hovered: false,
                child: Some(vec![child]),
            };
            (probe, measures, arranges)
        }
    }
    impl Component for LifecycleProbe {
        fn interactive(&self) -> bool {
            self.child.is_none()
        }
        fn children(&self) -> &[Content] {
            self.child.as_deref().unwrap_or(&[])
        }
        fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
            self.child.as_mut()
        }
        fn measure(
            &mut self,
            text: &mut dyn ButtonTextRenderer,
            available: tekes_ui_scene::Size,
        ) -> MeasuredChild {
            self.measures.set(self.measures.get() + 1);
            self.widths.borrow_mut().push(available.width);
            if let Some(children) = &mut self.child {
                children[0].measure(text, available)
            } else {
                MeasuredChild::new(tekes_ui_scene::Size::new(
                    available.width.min(200.),
                    self.height,
                ))
            }
        }
        fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
            self.arranges.set(self.arranges.get() + 1);
            self.frame = frame;
            if let Some(children) = &mut self.child {
                children[0].arrange(text, frame, clip);
            }
        }
        fn paint(
            &mut self,
            _: &mut Scene,
            _: &mut dyn ButtonTextRenderer,
            _: Rect,
            _: Rect,
            _: ContentTheme,
        ) {
            self.paints.set(self.paints.get() + 1);
        }
        fn event(&mut self, event: &ContentEvent) -> ContentResponse {
            if let ContentEvent::PointerMove(_) = event {
                self.moves.set(self.moves.get() + 1);
            }
            ContentResponse::default()
        }
        fn pointer_event_in_region(
            &mut self,
            event: &ContentEvent,
            inside: bool,
        ) -> ContentResponse {
            if let ContentEvent::PointerMove(point) = event {
                self.moves.set(self.moves.get() + 1);
                let hit = inside && self.frame.contains(*point);
                let changed = self.hovered != hit;
                self.hovered = hit;
                return ContentResponse {
                    changed,
                    ..Default::default()
                };
            }
            ContentResponse::default()
        }
        fn semantics(&self) -> ContentSemantics {
            ContentSemantics::new(ContentRole::Group, "Probe")
        }
    }

    #[test]
    fn passive_pointer_move_hits_repaint_current_with_zero_measure_arrange_and_animates_hover() {
        const ROOT: ComponentId = ComponentId(1);
        const STACK: ComponentId = ComponentId(2);
        const BTN: ComponentId = ComponentId(3);
        const LABEL: ComponentId = ComponentId(4);

        let label = Content::new(LABEL, TextContent::new("Static Label"))
            .with_label_layout(LabelOptions::single_line(LabelOverflow::TailEllipsis))
            .unwrap();
        let stack = Content::new(
            STACK,
            StackContent::vertical(8., vec![Content::new(BTN, Button::new("Run")), label]),
        );
        let (probe, measures, arranges) = LifecycleProbe::wrapping(stack);
        let mut host = ContentHost::new(Content::new(ROOT, probe)).unwrap();
        let mut text = CountingLabelText::new();
        let frame = Rect::new(0., 0., 260., 140.);
        let palette: Palette = Theme::LIGHT.into();

        let mut scene0 = Scene::new();
        host.render(&mut scene0, &mut text, frame, frame, palette)
            .unwrap();
        let m0 = measures.get();
        let a0 = arranges.get();
        let resets0 = host.label_layout_reset_count();
        let shapes0 = text.label_shapes;
        assert_eq!(resets0, 1);

        // Passive move over blank space: no-op, repaint_current works with 0 measure/arrange.
        let blank = Point::new(240., 130.);
        let resp = host.event(&ContentEvent::PointerMove(blank));
        assert!(!resp.changed);
        assert!(!host.needs_render());
        assert!(host.can_repaint_current());
        host.repaint_current(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        assert_eq!(measures.get(), m0);
        assert_eq!(arranges.get(), a0);
        assert_eq!(host.label_layout_reset_count(), resets0);
        assert_eq!(text.label_shapes, shapes0);

        // Passive move onto button: triggers visual hover repaint via repaint_current with 0 measure/arrange!
        let btn_center = host.get(BTN).unwrap().frame().center();
        let enter = host.event(&ContentEvent::PointerMove(btn_center));
        assert!(enter.changed);
        assert!(host.has_visual_changes());
        assert!(host.can_repaint_current());

        let mut hover_scene_1 = Scene::new();
        text.now = std::time::Duration::from_millis(16);
        text.animation_requested = false;
        host.repaint_current(&mut hover_scene_1, &mut text, frame, frame, palette)
            .unwrap();
        assert_eq!(measures.get(), m0, "hover enter must not re-measure");
        assert_eq!(arranges.get(), a0, "hover enter must not re-arrange");
        assert!(
            host.animation_frame_requested() && text.animation_requested,
            "hover enter starts hover transition animation"
        );

        // Mid-animation & completion frames via repaint_current still do 0 measure/arrange
        // and settle cleanly when hover transition finishes.
        text.now = std::time::Duration::from_millis(60);
        text.animation_requested = false;
        let mut hover_scene_mid = Scene::new();
        host.repaint_current(&mut hover_scene_mid, &mut text, frame, frame, palette)
            .unwrap();
        assert_eq!(measures.get(), m0);
        assert_eq!(arranges.get(), a0);

        text.now = std::time::Duration::from_millis(500);
        text.animation_requested = false;
        let mut hover_scene_end = Scene::new();
        host.repaint_current(&mut hover_scene_end, &mut text, frame, frame, palette)
            .unwrap();
        assert_eq!(measures.get(), m0);
        assert_eq!(arranges.get(), a0);
        assert!(!host.animation_frame_requested());
        assert_ne!(scene0, hover_scene_end, "hover visual must have animated");

        // Moving off button clears hover cleanly via repaint_current with 0 measure/arrange.
        let leave = host.event(&ContentEvent::PointerMove(blank));
        assert!(leave.changed);
        assert!(host.can_repaint_current());
        host.repaint_current(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        assert_eq!(measures.get(), m0);
        assert_eq!(arranges.get(), a0);
    }

    #[test]
    fn label_layout_cache_preserved_across_relayout_and_invalidated_on_scale_change() {
        const ROOT: ComponentId = ComponentId(10);
        let labels: Vec<Content> = (0..20u64)
            .map(|i| {
                Content::new(
                    ComponentId(11 + i),
                    TextContent::new(format!("Cached title {i}")),
                )
                .with_label_layout(LabelOptions::single_line(LabelOverflow::TailEllipsis))
                .unwrap()
            })
            .collect();
        let mut host =
            ContentHost::new(Content::new(ROOT, StackContent::vertical(0., labels))).unwrap();
        let mut text = CountingLabelText::new();
        let frame = Rect::new(0., 0., 220., 600.);
        let palette: Palette = Theme::LIGHT.into();

        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        let shapes_first = text.label_shapes;
        assert!(shapes_first >= 20);
        assert_eq!(host.label_layout_reset_count(), 1);

        // Forced full render with unchanged typography/scale must NOT reset_label_layouts
        // and only runs a single O(1) capability probe instead of reshaping all 20 labels.
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        assert_eq!(host.label_layout_reset_count(), 1);
        assert_eq!(text.label_shapes, shapes_first + 1);

        // If label capability becomes unavailable on a subsequent frame, render fails
        // cleanly with MissingLabelServices instead of replaying stale cached layouts.
        text.labels_enabled = false;
        assert_eq!(
            host.render(&mut Scene::new(), &mut text, frame, frame, palette),
            Err(CompositionError::MissingLabelServices(ComponentId(11)))
        );
        text.labels_enabled = true;

        // Changing font scale invalidates label layouts and triggers full reshape.
        let shapes_before_scale = text.label_shapes;
        text.type_scale = 1.25;
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        assert!(host.label_layout_reset_count() >= 2);
        assert!(text.label_shapes >= shapes_before_scale + 20);
    }

    #[test]
    fn leaving_pending_help_preserves_published_geometry_without_redraw() {
        let id = ComponentId(50);
        let label = Content::new(id, TextContent::new("Summary")).with_help("Details");
        let mut host = ContentHost::new(label).unwrap();
        let mut text = CountingLabelText::new();
        let frame = Rect::new(0., 0., 220., 120.);
        let palette: Palette = Theme::LIGHT.into();
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        let center = host.get(id).unwrap().frame().center();
        host.event(&ContentEvent::PointerMove(center));
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        assert!(host.help.needs_frame());
        assert!(host.help_tooltip().is_none());
        let geometry = host.geometry_snapshot().unwrap();
        let stamp = host.ax_publication_stamp();

        let response = host.event(&ContentEvent::PointerMove(Point::new(-1., -1.)));
        assert!(!response.changed);
        assert!(!host.has_visual_changes());
        assert!(geometry.is_current());
        assert_eq!(host.ax_publication_stamp(), stamp);
    }

    #[test]
    fn passive_pointer_move_invalidates_host_reveal_plan_without_breaking_repaint_current() {
        const ROOT: ComponentId = ComponentId(50);
        const BTN: ComponentId = ComponentId(51);
        let mut host = ContentHost::new(Content::new(
            ROOT,
            ScrollContent::document(Content::new(BTN, Button::new("Reveal target"))),
        ))
        .unwrap();
        let mut text = CountingLabelText::new();
        let frame = Rect::new(0., 0., 220., 120.);
        let palette: Palette = Theme::LIGHT.into();
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();

        let plan = host
            .plan_host_reveal(
                BTN,
                crate::ScrollRevealOptions {
                    animated: false,
                    ..Default::default()
                },
                &[],
                HostRevealBudget::default(),
            )
            .unwrap();
        let ax_before = host.ax_publication_stamp();

        let resp = host.event(&ContentEvent::PointerMove(Point::new(-1., -1.)));
        assert!(!resp.changed);
        assert_eq!(
            host.commit_host_reveal(plan),
            Err(HostRevealError::StalePlan),
            "passive PointerMove must still invalidate pending HostRevealPlan"
        );
        assert!(!host.needs_render());
        assert!(host.can_repaint_current());
        assert_eq!(host.ax_publication_stamp(), ax_before);
        host.repaint_current(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
    }

    #[test]
    fn scroll_content_avoids_double_measure_when_steady_state_overflowing_and_reverts_when_shrunk()
    {
        const ROOT: ComponentId = ComponentId(20);
        const ITEM: ComponentId = ComponentId(21);
        let (probe, counters) = LifecycleProbe::leaf(400.);
        let measures = counters.measures;
        let widths = counters.widths;
        let scroll = ScrollContent::new(crate::ScrollArea::default(), Content::new(ITEM, probe))
            .scrollbar(true)
            .content_padding(0.);
        let mut host = ContentHost::new(Content::new(ROOT, scroll)).unwrap();
        let mut text = CountingLabelText::new();
        let frame = Rect::new(0., 0., 240., 160.);
        let palette: Palette = Theme::LIGHT.into();

        // First layout discovers vertical overflow (base_width -> overflow_width).
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        assert_eq!(measures.get(), 2);
        let overflow_w = *widths.borrow().last().unwrap();
        assert!(overflow_w < widths.borrow()[0]);

        // Steady-state overflowing relayouts measure ONCE directly at overflow_width!
        measures.set(0);
        widths.borrow_mut().clear();
        for _ in 0..3 {
            host.render(&mut Scene::new(), &mut text, frame, frame, palette)
                .unwrap();
        }
        assert_eq!(
            measures.get(),
            3,
            "steady-state overflowing scroll must measure 1x per layout"
        );
        assert!(
            widths
                .borrow()
                .iter()
                .all(|&w| (w - overflow_w).abs() < 0.01)
        );

        // Shrinking content below viewport reverts cleanly to full base_width.
        host.get_mut(ITEM)
            .unwrap()
            .component_mut::<LifecycleProbe>()
            .unwrap()
            .height = 40.;
        widths.borrow_mut().clear();
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        let final_w = *widths.borrow().last().unwrap();
        assert!(
            final_w > overflow_w,
            "shrunk non-overflowing scroll must reclaim scrollbar gutter width"
        );
    }

    #[test]
    fn paint_except_culls_offscreen_scroll_children_and_move_pointer_prunes_unhit_subtrees() {
        const ROOT: ComponentId = ComponentId(30);
        const STACK: ComponentId = ComponentId(31);
        let mut children = Vec::new();
        let mut paint_counts = Vec::new();
        let mut move_counts = Vec::new();
        for i in 0..100u64 {
            let (probe, counters) = LifecycleProbe::leaf(30.);
            children.push(Content::new(ComponentId(1000 + i), probe));
            paint_counts.push(counters.paints);
            move_counts.push(counters.moves);
        }
        let scroll =
            ScrollContent::document(Content::new(STACK, StackContent::vertical(4., children)));
        let mut host = ContentHost::new(Content::new(ROOT, scroll)).unwrap();
        let mut text = CountingLabelText::new();
        let frame = Rect::new(0., 0., 260., 160.);
        let palette: Palette = Theme::LIGHT.into();

        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .unwrap();
        let painted_count = paint_counts.iter().filter(|c| c.get() > 0).count();
        assert!(
            painted_count <= 8,
            "offscreen scroll children must be culled during paint_except, painted {painted_count}/100"
        );
        assert!(paint_counts[0].get() > 0);
        assert_eq!(paint_counts[80].get(), 0);

        // Move pointer onto item 1, then onto item 2, then outside.
        let p1 = host.get(ComponentId(1001)).unwrap().frame().center();
        let p2 = host.get(ComponentId(1002)).unwrap().frame().center();
        host.event(&ContentEvent::PointerMove(p1));
        assert_eq!(move_counts[1].get(), 1);
        assert_eq!(
            move_counts[80].get(),
            0,
            "offscreen child must be spatially pruned"
        );
        let visited_after_p1 = move_counts.iter().filter(|c| c.get() > 0).count();
        assert_eq!(visited_after_p1, 1);

        // Move to item 2: item 1 must receive hover leave, item 2 receives enter, others untouched.
        host.event(&ContentEvent::PointerMove(p2));
        assert_eq!(
            move_counts[1].get(),
            2,
            "prior hovered child must receive leave"
        );
        assert_eq!(
            move_counts[2].get(),
            1,
            "newly hovered child must receive enter"
        );
        assert!(
            !host
                .get(ComponentId(1001))
                .unwrap()
                .component::<LifecycleProbe>()
                .unwrap()
                .hovered
        );
        assert!(
            host.get(ComponentId(1002))
                .unwrap()
                .component::<LifecycleProbe>()
                .unwrap()
                .hovered
        );
        let visited_after_p2 = move_counts.iter().filter(|c| c.get() > 0).count();
        assert_eq!(visited_after_p2, 2);

        // Move completely outside: item 2 receives leave; subsequent outside move visits 0 children.
        let outside = Point::new(500., 500.);
        host.event(&ContentEvent::PointerMove(outside));
        assert_eq!(move_counts[2].get(), 2);
        assert!(
            !host
                .get(ComponentId(1002))
                .unwrap()
                .component::<LifecycleProbe>()
                .unwrap()
                .hovered
        );
        let total_before_second_outside: usize = move_counts.iter().map(|c| c.get()).sum();
        host.event(&ContentEvent::PointerMove(Point::new(520., 520.)));
        let total_after_second_outside: usize = move_counts.iter().map(|c| c.get()).sum();
        assert_eq!(total_before_second_outside, total_after_second_outside);
    }

    #[test]
    fn paint_except_preserves_raised_focus_decoration_after_bitflag_culling() {
        const ROOT: ComponentId = ComponentId(40);
        const PANEL: ComponentId = ComponentId(41);
        const BTN_A: ComponentId = ComponentId(42);
        const BTN_B: ComponentId = ComponentId(43);

        let panel = Content::new(
            PANEL,
            crate::composition::PanelContent::new(Content::new(
                ComponentId(44),
                StackContent::vertical(
                    8.,
                    vec![
                        Content::new(
                            BTN_A,
                            Button::new("Alpha").with_frame_policy(crate::ButtonFramePolicy::Exact),
                        ),
                        Content::new(
                            BTN_B,
                            Button::new("Beta").with_frame_policy(crate::ButtonFramePolicy::Exact),
                        ),
                    ],
                ),
            ))
            .unwrap(),
        );
        let mut host =
            ContentHost::new(Content::new(ROOT, StackContent::vertical(0., vec![panel]))).unwrap();
        let mut text = CountingLabelText::new();
        let frame = Rect::new(0., 0., 280., 160.);
        let palette: Palette = Theme::LIGHT.into();

        let mut unfocused_scene = Scene::new();
        host.render(&mut unfocused_scene, &mut text, frame, frame, palette)
            .unwrap();
        assert!(!host.root.has_raised_focus_decoration());

        assert!(host.focus(Some(BTN_A), true));
        let mut focused_scene = Scene::new();
        host.render(&mut focused_scene, &mut text, frame, frame, palette)
            .unwrap();
        assert!(
            host.root.has_raised_focus_decoration(),
            "focused button inside panel must propagate raised-focus bit bottom-up"
        );
        assert_ne!(
            unfocused_scene, focused_scene,
            "focus ring decoration must render cleanly via raised-focus pass"
        );

        // Moving focus to BTN_B refreshes bitflags and updates rendered scene.
        assert!(host.focus(Some(BTN_B), true));
        let mut focused_b_scene = Scene::new();
        host.render(&mut focused_b_scene, &mut text, frame, frame, palette)
            .unwrap();
        assert!(host.root.has_raised_focus_decoration());
        assert_ne!(focused_scene, focused_b_scene);

        // Clearing focus clears raised-focus bit and restores the exact unfocused quads.
        assert!(host.focus(None, false));
        let mut cleared_scene = Scene::new();
        host.render(&mut cleared_scene, &mut text, frame, frame, palette)
            .unwrap();
        assert!(!host.root.has_raised_focus_decoration());
        let quads_of = |s: &Scene| -> Vec<tekes_ui_scene::Quad> {
            s.primitives()
                .iter()
                .filter_map(|p| match p {
                    tekes_ui_scene::Primitive::Quad(q)
                    | tekes_ui_scene::Primitive::KeyedQuad { quad: q, .. } => Some(*q),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(quads_of(&unfocused_scene), quads_of(&cleared_scene));
        assert_ne!(quads_of(&unfocused_scene), quads_of(&focused_scene));
        assert_ne!(quads_of(&focused_scene), quads_of(&focused_b_scene));
    }

    #[test]
    fn command_chain_three_state_and_inactive_retained_subtree() {
        const ROOT: ComponentId = ComponentId(9001);
        const GROUP: ComponentId = ComponentId(9002);
        const LEAF: ComponentId = ComponentId(9003);
        const CMD: u64 = 0x5032_0001;
        const CMD_BLOCKED: u64 = 0x5032_0002;
        const CMD_ERR: u64 = 0x5032_0003;

        let leaf = Content::new(LEAF, TextFieldContent::new("leaf", "hi"));
        let group = Content::new(GROUP, StackContent::vertical(0., vec![leaf]));
        let mut host =
            ContentHost::new(Content::new(ROOT, StackContent::vertical(0., vec![group]))).unwrap();
        let parent_calls = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let leaf_exec = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let parent_calls_q = std::rc::Rc::clone(&parent_calls);
        let parent_calls_e = std::rc::Rc::clone(&parent_calls);
        let leaf_exec_e = std::rc::Rc::clone(&leaf_exec);

        host.register_command_responder(
            GROUP,
            move |_, _, cmd| {
                parent_calls_q.set(parent_calls_q.get() + 1);
                if cmd == CMD {
                    CommandStatus::enabled()
                } else {
                    CommandStatus::Unsupported
                }
            },
            move |_, _, _| {
                parent_calls_e.set(parent_calls_e.get() + 1);
                Ok(())
            },
        )
        .unwrap();
        let leaf_mount = host
            .register_command_responder(
                LEAF,
                |_, _, cmd| match cmd {
                    CMD_BLOCKED => CommandStatus::disabled_with_reason("blocked by leaf"),
                    CMD_ERR => CommandStatus::enabled(),
                    _ => CommandStatus::Unsupported,
                },
                move |_, _, cmd| {
                    leaf_exec_e.set(leaf_exec_e.get() + 1);
                    if cmd == CMD_ERR {
                        Err("real leaf error".into())
                    } else {
                        Ok(())
                    }
                },
            )
            .unwrap();

        host.focused = Some(LEAF);

        // Unsupported on leaf falls through to parent.
        let (status, owner) = host.query_command_chain(CMD, None);
        assert!(status.is_enabled());
        assert_eq!(owner.map(|(id, _)| id), Some(GROUP));
        assert_eq!(parent_calls.get(), 1);

        // Disabled on leaf stops immediately without calling parent.
        let (status, owner) = host.query_command_chain(CMD_BLOCKED, None);
        assert!(status.is_disabled());
        assert_eq!(status.disabled_reason(), Some("blocked by leaf"));
        assert_eq!(owner, Some((LEAF, leaf_mount)));
        assert_eq!(parent_calls.get(), 1);

        // Real error propagates and executes exactly once.
        let err = host
            .execute_command_at(LEAF, leaf_mount, CMD_ERR)
            .unwrap_err();
        assert_eq!(err, "real leaf error");
        assert_eq!(leaf_exec.get(), 1);

        // Flip retained ancestor inactive WITHOUT bumping tree_generation.
        let gen_before = host.tree_generation();
        host.root
            .find_mut(GROUP)
            .unwrap()
            .set_composition_active(false);
        assert_eq!(host.tree_generation(), gen_before);
        assert!(!host.is_mounted_in_scope(LEAF, leaf_mount));
        let (status, _) = host.query_command_chain(CMD_BLOCKED, Some((LEAF, leaf_mount)));
        assert!(status.is_disabled());
        assert_eq!(status.disabled_reason(), Some("Stale component target"));
        assert!(!host.execute_command_at(LEAF, leaf_mount, CMD_ERR).unwrap());
        assert_eq!(leaf_exec.get(), 1);

        // Re-activating the retained subtree restores the responder seamlessly.
        host.root
            .find_mut(GROUP)
            .unwrap()
            .set_composition_active(true);
        assert!(host.is_mounted_in_scope(LEAF, leaf_mount));
        let (status, owner) = host.query_command_chain(CMD_BLOCKED, Some((LEAF, leaf_mount)));
        assert!(status.is_disabled());
        assert_eq!(owner, Some((LEAF, leaf_mount)));
    }

    #[test]
    fn command_responder_remount_self_unregister_and_zero_scan_typing() {
        struct DropFlag(std::rc::Rc<std::cell::Cell<bool>>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }

        const ROOT: ComponentId = ComponentId(9100);
        const TARGET: ComponentId = ComponentId(9101);
        const CMD: u64 = 0x5032_0010;

        let mut children = Vec::with_capacity(500);
        children.push(Content::new(TARGET, TextFieldContent::new("target", "")));
        for i in 0..499u64 {
            children.push(Content::new(ComponentId(9200 + i), TextContent::new("row")));
        }
        let mut host =
            ContentHost::new(Content::new(ROOT, StackContent::vertical(0., children))).unwrap();
        let dropped_old = std::rc::Rc::new(std::cell::Cell::new(false));
        let guard = DropFlag(std::rc::Rc::clone(&dropped_old));
        let old_mount = host
            .register_command_responder(
                TARGET,
                |_, _, _| CommandStatus::enabled(),
                move |h, id, _| {
                    let _keep = &guard;
                    h.unregister_command_responder(id);
                    Ok(())
                },
            )
            .unwrap();

        // Self-unregister inside execute must NOT re-insert and must drop closure.
        assert!(host.execute_command_at(TARGET, old_mount, CMD).unwrap());
        assert!(
            dropped_old.get(),
            "self-unregistered closure must be dropped"
        );
        assert!(
            host.query_command_chain(CMD, Some((TARGET, old_mount)))
                .0
                .is_unsupported()
        );

        // Self-replace inside execute preserves new responder and drops old one.
        let dropped_first = std::rc::Rc::new(std::cell::Cell::new(false));
        let guard_first = DropFlag(std::rc::Rc::clone(&dropped_first));
        let replaced_calls = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let replaced_calls_e = std::rc::Rc::clone(&replaced_calls);
        host.register_command_responder(
            TARGET,
            |_, _, _| CommandStatus::enabled(),
            move |h, id, _| {
                let _keep = &guard_first;
                let calls = std::rc::Rc::clone(&replaced_calls_e);
                h.register_command_responder(
                    id,
                    |_, _, _| CommandStatus::enabled(),
                    move |_, _, _| {
                        calls.set(calls.get() + 1);
                        Ok(())
                    },
                )
                .unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert!(host.execute_command_at(TARGET, old_mount, CMD).unwrap());
        assert!(dropped_first.get(), "replaced closure must be dropped");
        assert!(host.execute_command_at(TARGET, old_mount, CMD).unwrap());
        assert_eq!(replaced_calls.get(), 1);

        // Removing and re-inserting same ComponentId retires old mount and drops closure.
        let dropped_remount = std::rc::Rc::new(std::cell::Cell::new(false));
        let guard_remount = DropFlag(std::rc::Rc::clone(&dropped_remount));
        host.register_command_responder(
            TARGET,
            |_, _, _| CommandStatus::enabled(),
            move |_, _, _| {
                let _keep = &guard_remount;
                Ok(())
            },
        )
        .unwrap();
        let _ = host.remove(TARGET).unwrap();
        assert!(
            dropped_remount.get(),
            "removing node must prune and drop its command responder closure"
        );
        host.insert(
            ROOT,
            Content::new(TARGET, TextFieldContent::new("target", "new")),
        )
        .unwrap();
        let new_mount = host.get(TARGET).unwrap().mount_identity();
        assert_ne!(old_mount, new_mount);
        let (stale_status, _) = host.query_command_chain(CMD, Some((TARGET, old_mount)));
        assert!(stale_status.is_disabled());
        assert_eq!(
            stale_status.disabled_reason(),
            Some("Stale component target")
        );

        // 500-node tree: repeated queries cause 0 incremental parent-index rebuilds.
        host.register_command_responder(
            TARGET,
            |_, _, _| CommandStatus::enabled(),
            |_, _, _| Ok(()),
        )
        .unwrap();
        host.focused = Some(TARGET);
        let _ = host.query_command_chain(CMD, None);
        let rebuilds_after_prime = host.command_parent_index_rebuild_count();
        for _ in 0..50 {
            assert!(host.query_command_chain(CMD, None).0.is_enabled());
        }
        assert_eq!(
            host.command_parent_index_rebuild_count(),
            rebuilds_after_prime
        );
    }
}
