//! Window-level declaration/mount adapter over ONE original ContentHost.
//! No second hover, hint, focus, capture, menu, Button or AX state machine.
use super::*;
use crate::{Insets, ToolbarAction, ToolbarControl};
use std::collections::BTreeMap;
use tekes_ui_scene::ImageId;

/// Window-owned toolbar content is anchored independently of animated containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarWindowEdge {
    Leading,
    Trailing,
}
/// Registration ownership: Container follows its allocation and is removed with
/// it; Window retains a fixed edge allocation independent of panel visibility.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolbarRegionScope {
    #[default]
    Container,
    Window(ToolbarWindowEdge),
}
/// A region is an allocation supplied by window/container composition, not a
/// semantic placement. Navigation/Principal/PrimaryAction stay local to it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarRegion {
    pub id: ComponentId,
    pub available: Rect,
    pub native_safe_area: Insets,
    /// Main-axis orientation inside this allocation. Window regions remain horizontal.
    pub axis: Axis,
    pub scope: ToolbarRegionScope,
}
impl ToolbarRegion {
    pub fn new(id: ComponentId, available: Rect) -> Self {
        Self {
            id,
            available,
            native_safe_area: Insets::ZERO,
            axis: Axis::Horizontal,
            scope: ToolbarRegionScope::Container,
        }
    }
    /// `band` is the window toolbar band, not a moving panel frame. The shared
    /// host measures all original Content and reserves its space from siblings.
    pub fn window(id: ComponentId, band: Rect, edge: ToolbarWindowEdge) -> Self {
        Self {
            scope: ToolbarRegionScope::Window(edge),
            ..Self::new(id, band)
        }
    }
    fn usable(&self) -> Rect {
        let f = self.available;
        let left = self.native_safe_area.left.min(f.size.width);
        let top = self.native_safe_area.top.min(f.size.height);
        Rect::new(
            f.min_x() + left,
            f.min_y() + top,
            (f.size.width - left - self.native_safe_area.right).max(0.),
            (f.size.height - top - self.native_safe_area.bottom).max(0.),
        )
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolbarGroupOverflow {
    /// Always use the original More menu for secondary commands.
    Menu,
    /// All command buttons stay together, or share their original More menu.
    #[default]
    Together,
    /// A prefix stays visible; the remaining commands use that same menu.
    Split,
}
/// Declaration data for the original standard Button presenter in ToolbarControl.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarButtonDeclaration {
    pub id: u64,
    pub icon: Option<ImageId>,
    pub text: String,
    pub hint: Option<String>,
    pub enabled: bool,
}
/// Build an original command control. Bind this control ID + original command
/// IDs below; the host supplies input, overlays, help timing and window viewport.
pub fn toolbar_commands(
    id: ComponentId,
    buttons: Vec<ToolbarButtonDeclaration>,
    overflow: ToolbarGroupOverflow,
) -> Content {
    let mut control = ToolbarControl::window();
    control.set_group_together(overflow == ToolbarGroupOverflow::Together);
    control.set_menu_only(overflow == ToolbarGroupOverflow::Menu);
    control.set_actions(
        buttons
            .iter()
            .map(|b| ToolbarAction {
                id: b.id,
                title: b.text.clone(),
                enabled: b.enabled,
            })
            .collect(),
    );
    for b in buttons {
        control.set_action_icon(b.id, b.icon);
        control.set_action_help(b.id, b.hint);
    }
    Content::new(id, control)
}
/// `source` is the consumer's ORIGINAL module/session/generation binding. It is
/// captured at delivery, never inferred from placement or a navigation index.
#[derive(Clone, Debug)]
pub struct ToolbarCommandBinding<B> {
    pub target: ComponentId,
    /// Some for a ToolbarControl command; None for an original Content action.
    pub action: Option<u64>,
    pub command: u64,
    pub source: B,
}
#[derive(Debug)]
pub struct ToolbarRegistration<B> {
    pub region: ComponentId,
    pub order: i32,
    /// An original ToolbarGroup Content; arbitrary original descendants allowed.
    pub group: Content,
    pub bindings: Vec<ToolbarCommandBinding<B>>,
}
#[derive(Clone, Debug)]
pub struct ToolbarInvocation<B> {
    pub window: u64,
    pub group: ComponentId,
    pub command: u64,
    pub source: B,
    pub input: ContentActionSource,
    /// Original owned action details (including Tabs selection/close identity).
    pub payload: Option<ContentActionPayload>,
}
/// A native adapter retains this exact target, not a naked reusable numeric ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolbarAccessibilityTarget {
    id: ComponentId,
    mount: u64,
    part: Option<usize>,
    revision: u64,
}
#[derive(Clone, Debug)]
pub struct ToolbarSemanticNode {
    pub target: ToolbarAccessibilityTarget,
    pub node: SemanticNode,
    pub parts: Vec<(ToolbarAccessibilityTarget, SemanticPart)>,
}
#[derive(Debug)]
struct Registration<B> {
    region: ComponentId,
    order: i32,
    bindings: Vec<ToolbarCommandBinding<B>>,
}
#[derive(Debug, Default)]
struct Regions {
    allocations: Vec<ToolbarRegion>,
    children: Vec<Content>,
}
impl Component for Regions {
    // This private root is never a scroll descendant. It passes its original
    // clip unchanged to each allocated toolbar; child layout owns clipping.
    fn host_reveal_passthrough(&self) -> bool {
        true
    }

    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, _: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        MeasuredChild::new(available)
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        _: &mut dyn ButtonTextRenderer,
        _: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        // Native exclusion constrains controls, not the window chrome beneath
        // the original traffic lights. Paint each full allocation before children.
        for region in &self.allocations {
            // Container allocations define the real ground, including their
            // split gaps. A fixed window registration must not repaint those
            // gaps merely because its positioning band spans the whole window.
            if matches!(region.scope, ToolbarRegionScope::Window(_))
                && self.allocations.iter().any(|r| {
                    r.scope == ToolbarRegionScope::Container
                        && r.available.min_y() < region.available.max_y()
                        && r.available.max_y() > region.available.min_y()
                })
            {
                continue;
            }
            crate::paint::toolbar_background(
                scene,
                region.available,
                Some(clip),
                region.available.size.height,
                theme.palette,
            );
        }
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, _: Rect, clip: Rect) {
        // Resolve persistent window allocations before any container. Window
        // controls never get reparented to an animated panel just to stay visible.
        let mut measured = Vec::new();
        for region in &self.allocations {
            if let ToolbarRegionScope::Window(edge) = region.scope {
                let usable = region.usable();
                let width = self
                    .children
                    .iter_mut()
                    .find(|c| c.id == region.id)
                    .expect("registered region")
                    .measure(text, usable.size)
                    .size
                    .width;
                measured.push((region.id, region.available, usable, edge, width));
            }
        }
        let mut fixed = Vec::new();
        for (index, &(id, band, usable, edge, natural)) in measured.iter().enumerate() {
            // Same-row edge contributions share one budget, including native
            // exclusions. In a narrow window their original overflow stays owner.
            let same_band = |b: Rect| b == band;
            let left = measured
                .iter()
                .filter(|(_, b, _, _, _)| same_band(*b))
                .map(|(_, _, u, _, _)| u.min_x())
                .fold(usable.min_x(), f32::max);
            let right = measured
                .iter()
                .filter(|(_, b, _, _, _)| same_band(*b))
                .map(|(_, _, u, _, _)| u.max_x())
                .fold(usable.max_x(), f32::min)
                .max(left);
            let total = measured
                .iter()
                .filter(|(_, b, _, _, _)| same_band(*b))
                .map(|(_, _, _, _, w)| w)
                .sum::<f32>();
            let factor = if total > 0. {
                ((right - left) / total).min(1.)
            } else {
                0.
            };
            let preceding = measured[..index]
                .iter()
                .filter(|(_, b, _, e, _)| same_band(*b) && *e == edge)
                .map(|(_, _, _, _, w)| w * factor)
                .sum::<f32>();
            let width = natural * factor;
            let x = match edge {
                ToolbarWindowEdge::Leading => left + preceding,
                ToolbarWindowEdge::Trailing => right - preceding - width,
            };
            fixed.push((
                id,
                edge,
                Rect::new(x, usable.min_y(), width, usable.size.height),
            ));
        }
        for child in &mut self.children {
            let region = self
                .allocations
                .iter()
                .find(|r| r.id == child.id)
                .expect("registered region");
            let usable = if let Some((_, _, frame)) =
                fixed.iter().find(|(id, _, _)| *id == child.id)
            {
                *frame
            } else {
                let base = region.usable();
                let mut left = base.min_x();
                let mut right = base.max_x();
                for (_, edge, frame) in &fixed {
                    if frame.size.width <= 0.
                        || frame.min_y() >= base.max_y()
                        || frame.max_y() <= base.min_y()
                    {
                        continue;
                    }
                    match edge {
                        ToolbarWindowEdge::Leading => left = left.max(frame.max_x()).min(right),
                        ToolbarWindowEdge::Trailing => right = right.min(frame.min_x()).max(left),
                    }
                }
                Rect::new(left, base.min_y(), (right - left).max(0.), base.size.height)
            };
            let row = crate::toolbar::metrics(text, proposal::TextRole::UiBody).row;
            let frame = if region.axis == Axis::Horizontal {
                Rect::new(
                    usable.min_x(),
                    usable.center().y - row * 0.5,
                    usable.size.width,
                    row,
                )
            } else {
                usable
            };
            // The frame constrains normal toolbar layout and hits. Preserve the
            // host clip here: original child overlays such as MenuContent use
            // this ancestor clip as their viewport, outside the toolbar band.
            child.arrange(text, frame, clip);
        }
    }
}
/// Mount all toolbar regions/groups into one original tree. Call event/render
/// once per window event/frame, regardless of how many modules declare groups.
#[derive(Debug)]
pub struct ToolbarHost<B> {
    host: ContentHost,
    root: ComponentId,
    window: u64,
    viewport: Rect,
    registrations: BTreeMap<ComponentId, Registration<B>>,
    invocations: Vec<ToolbarInvocation<B>>,
    ready: bool,
    active: bool,
    revision: u64,
    typography: Option<(f32, f32)>,
}
impl<B: Clone + Debug> ToolbarHost<B> {
    pub fn new(root: ComponentId, window: u64, viewport: Rect) -> Result<Self, CompositionError> {
        let mut host = ContentHost::new(Content::new(root, Regions::default()))?;
        host.set_action_events(true);
        host.set_help_overlay_deferred(true);
        Ok(Self {
            host,
            root,
            window,
            viewport,
            registrations: BTreeMap::new(),
            invocations: Vec::new(),
            ready: false,
            active: true,
            revision: 0,
            typography: None,
        })
    }
    fn invalidate(&mut self) {
        self.ready = false;
        self.revision = self
            .revision
            .checked_add(1)
            .expect("toolbar revision exhausted");
    }
    /// Context updates invalidate old geometry before another input/AX callback.
    /// Native controls are not moved or resized by this mount adapter.
    pub fn set_regions(
        &mut self,
        window: u64,
        viewport: Rect,
        regions: Vec<ToolbarRegion>,
    ) -> Result<(), CompositionError> {
        let mut ids = BTreeSet::new();
        for region in &regions {
            if region.id == self.root || !ids.insert(region.id) {
                return Err(CompositionError::DuplicateId(region.id));
            }
            if matches!(region.scope, ToolbarRegionScope::Window(_))
                && region.axis != Axis::Horizontal
            {
                return Err(CompositionError::InvalidSlotCount);
            }
            if self.registrations.contains_key(&region.id) {
                return Err(CompositionError::DuplicateId(region.id));
            }
            let f = region.available;
            if [
                f.min_x(),
                f.min_y(),
                f.size.width,
                f.size.height,
                region.native_safe_area.top,
                region.native_safe_area.right,
                region.native_safe_area.bottom,
                region.native_safe_area.left,
            ]
            .iter()
            .any(|v| !v.is_finite())
                || f.size.width < 0.
                || f.size.height < 0.
                || [
                    region.native_safe_area.top,
                    region.native_safe_area.right,
                    region.native_safe_area.bottom,
                    region.native_safe_area.left,
                ]
                .iter()
                .any(|v| *v < 0.)
            {
                return Err(CompositionError::InvalidSlotCount);
            }
        }
        let current = &self
            .host
            .get(self.root)
            .unwrap()
            .component::<Regions>()
            .unwrap()
            .allocations;
        if self.window == window && self.viewport == viewport && *current == regions {
            return Ok(());
        }
        let old: Vec<_> = current.iter().map(|r| r.id).collect();
        let changed: Vec<_> = current
            .iter()
            .filter(|old| !regions.contains(old))
            .map(|r| r.id)
            .collect();
        // Validate collisions against original descendants before any mutation.
        for r in &regions {
            if !old.contains(&r.id) && self.host.get(r.id).is_some() {
                return Err(CompositionError::DuplicateId(r.id));
            }
        }
        if self.window != window || self.viewport != viewport {
            self.host.cancel();
        } else {
            // Moving/hiding one container must not blur a fixed window editor
            // or recreate a persistent control in a different region.
            for id in changed {
                self.host.cancel_subtree(id);
            }
        }
        self.invocations.clear();
        self.invalidate();
        for id in old {
            if !ids.contains(&id) {
                self.host.remove(id)?;
                self.registrations.retain(|_, r| r.region != id);
            }
        }
        for region in &regions {
            if self.host.get(region.id).is_none() {
                self.host
                    .insert(self.root, Content::new(region.id, ToolbarContent::hosted()))?;
            }
        }
        self.host
            .reorder(self.root, &regions.iter().map(|r| r.id).collect::<Vec<_>>())?;
        self.host
            .get_mut(self.root)
            .unwrap()
            .component_mut::<Regions>()
            .unwrap()
            .allocations = regions;
        let allocations = self
            .host
            .get(self.root)
            .unwrap()
            .component::<Regions>()
            .unwrap()
            .allocations
            .clone();
        for region in allocations {
            if let Some(content) = self.host.get_mut(region.id)
                && let Some(toolbar) = content.component_mut::<ToolbarContent>()
            {
                toolbar.set_axis(region.axis);
            }
        }
        self.window = window;
        self.viewport = viewport;
        Ok(())
    }
    /// Override a mounted region's horizontal edge spacing in points.
    /// None restores theme spacing. Replacing the region allocation preserves
    /// this setting; removing and recreating the region restores the default.
    pub fn set_region_horizontal_inset(
        &mut self,
        region: ComponentId,
        inset: Option<f32>,
    ) -> Result<(), CompositionError> {
        if !self
            .host
            .get(self.root)
            .unwrap()
            .component::<Regions>()
            .unwrap()
            .allocations
            .iter()
            .any(|allocation| allocation.id == region)
        {
            return Err(CompositionError::MissingId(region));
        }
        let toolbar = self
            .host
            .get(region)
            .and_then(|content| content.component::<ToolbarContent>())
            .ok_or(CompositionError::MissingId(region))?;
        if inset.is_some_and(|value| !value.is_finite() || value < 0.) {
            return Err(CompositionError::InvalidSlotCount);
        }
        if toolbar.horizontal_inset == inset {
            return Ok(());
        }
        self.host.cancel_subtree(region);
        self.host
            .get_mut(region)
            .unwrap()
            .component_mut::<ToolbarContent>()
            .unwrap()
            .horizontal_inset = inset;
        self.invocations.clear();
        self.invalidate();
        Ok(())
    }

    /// New or replacement declaration. Replacing one group unmounts only that
    /// original subtree; unrelated groups retain their controls and mount IDs.
    pub fn register(
        &mut self,
        declaration: ToolbarRegistration<B>,
    ) -> Result<(), CompositionError> {
        let ToolbarRegistration {
            region,
            order,
            mut group,
            bindings,
        } = declaration;
        if self
            .host
            .get(region)
            .and_then(|n| n.component::<ToolbarContent>())
            .is_none()
        {
            return Err(CompositionError::MissingId(region));
        }
        if group.component::<ToolbarGroup>().is_none() {
            return Err(CompositionError::NotContainer(group.id));
        }
        let id = group.id;
        let old = self.registrations.get(&id).and_then(|_| self.host.get(id));
        let mut ids = BTreeSet::new();
        group.ids(&mut ids)?;
        for child in ids {
            if self.host.get(child).is_some() && old.is_none_or(|old| old.find(child).is_none()) {
                return Err(CompositionError::DuplicateId(child));
            }
        }
        let mut keys = BTreeSet::new();
        for b in &bindings {
            if group.find(b.target).is_none() {
                return Err(CompositionError::MissingId(b.target));
            }
            if !keys.insert((b.target, b.action)) {
                return Err(CompositionError::DuplicateId(b.target));
            }
        }
        let replacing = old.is_some();
        let old_region = self.registrations.get(&id).map(|r| r.region);
        let axis = self
            .host
            .get(self.root)
            .unwrap()
            .component::<Regions>()
            .unwrap()
            .allocations
            .iter()
            .find(|allocation| allocation.id == region)
            .map_or(Axis::Horizontal, |allocation| allocation.axis);
        group
            .component_mut::<ToolbarGroup>()
            .unwrap()
            .set_axis(axis);
        self.host.cancel_subtree(region);
        if let Some(old_region) = old_region.filter(|r| *r != region) {
            self.host.cancel_subtree(old_region);
        }
        if replacing {
            self.host.remove(id)?;
        }
        self.host.insert(region, group)?;
        self.registrations.insert(
            id,
            Registration {
                region,
                order,
                bindings,
            },
        );
        self.order_region(region)?;
        self.invocations.retain(|i| i.group != id);
        self.invalidate();
        Ok(())
    }
    fn order_region(&mut self, region: ComponentId) -> Result<(), CompositionError> {
        let mut order: Vec<_> = self
            .registrations
            .iter()
            .filter(|(_, r)| r.region == region)
            .map(|(id, r)| (r.order, *id))
            .collect();
        order.sort();
        self.host.reorder(
            region,
            &order.into_iter().map(|(_, id)| id).collect::<Vec<_>>(),
        )
    }
    /// Update values on an original descendant, retaining its mounted identity.
    /// Structural child changes use `register`, `update_group_children`, or `remove`.
    pub fn update_component<C: Component>(
        &mut self,
        group: ComponentId,
        target: ComponentId,
        update: impl FnOnce(&mut C),
    ) -> Result<(), CompositionError> {
        if !self.registrations.contains_key(&group) {
            return Err(CompositionError::MissingId(group));
        }
        if self
            .host
            .get(group)
            .and_then(|n| n.find(target))
            .and_then(|n| n.component::<C>())
            .is_none()
        {
            return Err(CompositionError::MissingId(target));
        }
        // Retire stale hits only inside the updated subtree; unrelated pressed
        // controls keep capture across sibling refreshes (release hit-tests the
        // updated frame), and unrelated editors keep focus/IME sessions.
        if target != group {
            self.host.cancel_subtree(target);
        } else if self.host.captured.is_some_and(|id| {
            self.host
                .get(group)
                .is_some_and(|node| node.find(id).is_some())
        }) {
            self.host.cancel_pointer_capture();
        }
        update(
            self.host
                .get_mut(target)
                .unwrap()
                .component_mut::<C>()
                .unwrap(),
        );
        self.invocations.retain(|i| i.group != group);
        self.invalidate();
        Ok(())
    }
    /// Add, remove, or reorder direct children of a registered `ToolbarGroup` in
    /// place, keeping mount identity and active interactions of unchanged siblings.
    pub fn update_group_children(
        &mut self,
        group: ComponentId,
        new_children: Vec<Content>,
        child_order: Vec<ComponentId>,
        bindings: Vec<ToolbarCommandBinding<B>>,
    ) -> Result<(), CompositionError> {
        let Some(region) = self.registrations.get(&group).map(|r| r.region) else {
            return Err(CompositionError::MissingId(group));
        };
        let Some(group_node) = self.host.get(group) else {
            return Err(CompositionError::MissingId(group));
        };
        if group_node.component::<ToolbarGroup>().is_none() {
            return Err(CompositionError::NotContainer(group));
        }
        let old_direct: Vec<ComponentId> = group_node
            .component
            .children()
            .iter()
            .map(|c| c.id)
            .collect();
        let mut seen_order = BTreeSet::new();
        for &id in &child_order {
            if !seen_order.insert(id) {
                return Err(CompositionError::DuplicateId(id));
            }
        }
        let mut new_roots = BTreeSet::new();
        for child in &new_children {
            if !new_roots.insert(child.id) {
                return Err(CompositionError::DuplicateId(child.id));
            }
            if !seen_order.contains(&child.id) {
                return Err(CompositionError::InvalidOrder);
            }
        }
        for &id in &child_order {
            if !old_direct.contains(&id) && !new_roots.contains(&id) {
                return Err(CompositionError::MissingId(id));
            }
        }
        let removed: Vec<ComponentId> = old_direct
            .iter()
            .copied()
            .filter(|id| !seen_order.contains(id))
            .collect();
        let mut all_new_ids = BTreeSet::new();
        for child in &new_children {
            let mut sub_ids = BTreeSet::new();
            child.ids(&mut sub_ids)?;
            for id in sub_ids {
                if !all_new_ids.insert(id) {
                    return Err(CompositionError::DuplicateId(id));
                }
                if self.host.get(id).is_some()
                    && !removed
                        .iter()
                        .any(|rem| self.host.get(*rem).is_some_and(|n| n.find(id).is_some()))
                {
                    return Err(CompositionError::DuplicateId(id));
                }
            }
        }
        let retained: Vec<ComponentId> = old_direct
            .iter()
            .copied()
            .filter(|id| seen_order.contains(id))
            .collect();
        let mut keys = BTreeSet::new();
        for b in &bindings {
            let found_in_retained = retained.iter().any(|child_id| {
                self.host
                    .get(*child_id)
                    .is_some_and(|node| node.find(b.target).is_some())
            });
            let found_in_new = new_children
                .iter()
                .any(|node| node.find(b.target).is_some());
            if !found_in_retained && !found_in_new {
                return Err(CompositionError::MissingId(b.target));
            }
            if !keys.insert((b.target, b.action)) {
                return Err(CompositionError::DuplicateId(b.target));
            }
        }
        for id in &removed {
            self.host.cancel_subtree(*id);
            self.host.remove(*id)?;
        }
        for child in new_children {
            self.host.insert(group, child)?;
        }
        self.host.reorder(group, &child_order)?;
        let axis = self
            .host
            .get(self.root)
            .unwrap()
            .component::<Regions>()
            .unwrap()
            .allocations
            .iter()
            .find(|allocation| allocation.id == region)
            .map_or(Axis::Horizontal, |allocation| allocation.axis);
        if let Some(group_comp) = self
            .host
            .get_mut(group)
            .and_then(|n| n.component_mut::<ToolbarGroup>())
        {
            group_comp.set_axis(axis);
        }
        self.registrations.get_mut(&group).unwrap().bindings = bindings;
        self.invocations.retain(|i| {
            i.group != group
                || self.registrations[&group]
                    .bindings
                    .iter()
                    .any(|b| b.command == i.command)
        });
        self.invalidate();
        Ok(())
    }
    pub fn set_visible(
        &mut self,
        group: ComponentId,
        visible: bool,
    ) -> Result<(), CompositionError> {
        let Some(record) = self.registrations.get(&group) else {
            return Err(CompositionError::MissingId(group));
        };
        if self
            .host
            .get(group)
            .unwrap()
            .component::<ToolbarGroup>()
            .unwrap()
            .visible
            == visible
        {
            return Ok(());
        }
        self.host.cancel_subtree(record.region);
        self.host
            .get_mut(group)
            .unwrap()
            .component_mut::<ToolbarGroup>()
            .unwrap()
            .visible = visible;
        self.invocations.retain(|i| i.group != group);
        self.invalidate();
        Ok(())
    }
    pub fn move_group(
        &mut self,
        group: ComponentId,
        region: ComponentId,
        placement: ToolbarPlacement,
        order: i32,
    ) -> Result<(), CompositionError> {
        if !self.registrations.contains_key(&group) {
            return Err(CompositionError::MissingId(group));
        }
        if self
            .host
            .get(region)
            .and_then(|c| c.component::<ToolbarContent>())
            .is_none()
        {
            return Err(CompositionError::MissingId(region));
        }
        self.host.cancel_subtree(self.registrations[&group].region);
        self.host.cancel_subtree(region);
        self.host.reparent(group, region)?;
        let axis = self
            .host
            .get(self.root)
            .unwrap()
            .component::<Regions>()
            .unwrap()
            .allocations
            .iter()
            .find(|allocation| allocation.id == region)
            .map_or(Axis::Horizontal, |allocation| allocation.axis);
        self.host
            .get_mut(group)
            .unwrap()
            .component_mut::<ToolbarGroup>()
            .unwrap()
            .set_axis(axis);
        self.host
            .get_mut(group)
            .unwrap()
            .component_mut::<ToolbarGroup>()
            .unwrap()
            .placement = placement;
        let record = self.registrations.get_mut(&group).unwrap();
        let old = record.region;
        record.region = region;
        record.order = order;
        self.order_region(old)?;
        if old != region {
            self.order_region(region)?;
        }
        self.invocations.retain(|i| i.group != group);
        self.invalidate();
        Ok(())
    }
    pub fn remove(&mut self, group: ComponentId) -> Result<Content, CompositionError> {
        if !self.registrations.contains_key(&group) {
            return Err(CompositionError::MissingId(group));
        }
        self.host.cancel_subtree(self.registrations[&group].region);
        let node = self.host.remove(group)?;
        self.registrations.remove(&group);
        self.invocations.retain(|i| i.group != group);
        self.invalidate();
        Ok(node)
    }
    /// Leave this toolbar for another container without simulating window deactivation.
    /// Revoke transient presses and queued commands before relinquishing focus.
    pub fn blur(&mut self) {
        self.host.cancel();
        self.host.focus(None, false);
        self.invocations.clear();
    }
    pub fn set_window_active(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        self.host.set_window_active(active);
        self.invalidate();
        if !active {
            self.invocations.clear();
        }
    }
    pub fn needs_render(&self) -> bool {
        !self.ready || self.host.needs_render()
    }
    /// One call paints every original group AND its menus and help overlays.
    /// The viewport is the window clip, so hints are not cut to one group row.
    pub fn render(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        self.render_into(scene, None, text, palette)
    }
    /// Preserve the original one-pass host while allowing window composition to
    /// place independent chrome between its normal content and window overlays.
    pub fn render_layers(
        &mut self,
        scene: &mut Scene,
        overlays: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        self.render_into(scene, Some(overlays), text, palette)
    }
    fn render_into(
        &mut self,
        scene: &mut Scene,
        mut overlays: Option<&mut Scene>,
        text: &mut dyn ButtonTextRenderer,
        palette: Palette,
    ) -> Result<(), CompositionError> {
        let typography = (
            text.resolved_font_size(proposal::TextRole::UiBody),
            text.backing_scale(),
        );
        if self.typography.is_some_and(|old| old != typography) {
            self.host.cancel();
            self.invalidate();
        }
        self.typography = Some(typography);
        fn viewports(node: &mut Content, viewport: Rect) {
            if let Some(c) = node.component_mut::<ToolbarControl>() {
                c.set_viewport(viewport);
            }
            if let Some(children) = node.component.children_mut() {
                for child in children {
                    viewports(child, viewport);
                }
            }
        }
        viewports(&mut self.host.root, self.viewport);
        self.ready = false;
        if let Some(overlays) = overlays.as_deref_mut() {
            self.host.render_layers(
                scene,
                overlays,
                text,
                self.viewport,
                self.viewport,
                palette,
            )?;
        } else {
            self.host
                .render(scene, text, self.viewport, self.viewport, palette)?;
        }
        self.host
            .paint_help_overlay(overlays.unwrap_or(scene), text, self.viewport, palette);
        self.ready = true;
        Ok(())
    }
    pub fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        if !self.ready || !self.active {
            return ContentResponse::consumed(false);
        }
        let result = self.host.event(event);
        self.collect();
        result
    }
    /// Text/IME-capable descendants keep the existing ContentHost key ordering.
    pub fn event_with_text(
        &mut self,
        event: &ContentEvent,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<ContentResponse, CompositionError> {
        if !self.ready || !self.active {
            return Ok(ContentResponse::consumed(false));
        }
        let response = self.host.event_with_text(event, text)?;
        self.collect();
        Ok(response)
    }
    /// Read-only window adaptation queries (focused text/native IME geometry,
    /// semantic part hierarchy). Input and overlays still go through this host.
    pub fn content_host(&self) -> &ContentHost {
        &self.host
    }
    /// Allow an enclosing host to continue traversal at this toolbar's boundary.
    pub fn set_focus_wrap(&mut self, wrap: bool) {
        self.host.set_focus_wrap(wrap);
    }
    pub fn event_bubbled(&self) -> bool {
        self.ready && self.active && self.host.event_bubbled()
    }
    fn collect(&mut self) {
        for record in self.host.drain_action_records() {
            if record.action.kind != ContentActionKind::Activate {
                continue;
            }
            let target = record.action.target;
            let action = match &record.payload {
                Some(ContentActionPayload::ToolbarCommand(command)) => Some(*command),
                _ => None,
            };
            // Consume the legacy delivery latch too; routing uses the owned
            // journal payload, not mutable state after scope/focus cleanup.
            if let Some(control) = self
                .host
                .get_mut(target)
                .and_then(|n| n.component_mut::<ToolbarControl>())
            {
                control.take_action();
            }
            for (group, r) in &self.registrations {
                if let Some(binding) = r
                    .bindings
                    .iter()
                    .find(|b| b.target == target && b.action == action)
                {
                    self.invocations.push(ToolbarInvocation {
                        window: self.window,
                        group: *group,
                        command: binding.command,
                        source: binding.source.clone(),
                        input: record.action.source,
                        payload: record.payload,
                    });
                    break;
                }
            }
        }
    }
    pub fn drain_commands(&mut self) -> Vec<ToolbarInvocation<B>> {
        std::mem::take(&mut self.invocations)
    }
    pub fn semantics(&self) -> Vec<ToolbarSemanticNode> {
        if !self.ready || !self.active {
            return Vec::new();
        }
        self.host
            .semantics()
            .into_iter()
            .map(|node| ToolbarSemanticNode {
                target: ToolbarAccessibilityTarget {
                    id: node.id,
                    mount: self.host.semantic_mount(node.id).unwrap(),
                    part: None,
                    revision: self.revision,
                },
                parts: node
                    .parts
                    .iter()
                    .cloned()
                    .map(|part| {
                        (
                            ToolbarAccessibilityTarget {
                                id: node.id,
                                mount: self.host.semantic_mount(node.id).unwrap(),
                                part: Some(part.index),
                                revision: self.revision,
                            },
                            part,
                        )
                    })
                    .collect(),
                node,
            })
            .collect()
    }
    pub fn accessibility_action(
        &mut self,
        target: ToolbarAccessibilityTarget,
        action: AccessibilityAction,
    ) -> ContentResponse {
        if !self.ready
            || !self.active
            || target.revision != self.revision
            || self.host.semantic_mount(target.id) != Some(target.mount)
        {
            return ContentResponse::default();
        }
        let result = self
            .host
            .accessibility_action(target.id, target.part, action);
        self.collect();
        result
    }
    /// Restore a window adapter's already authenticated original owner without
    /// synthesizing input. Callers re-resolve the current opaque owner target;
    /// stale window/revision/mounts and semantic parts are rejected unchanged.
    /// The original Host still decides focus/reveal/IME admission. `true` means
    /// accepted, including an unchanged focused owner, never a refused transfer.
    pub fn restore_focus(&mut self, target: ToolbarAccessibilityTarget, visible: bool) -> bool {
        if !self.ready
            || !self.active
            || target.part.is_some()
            || target.revision != self.revision
            || self.host.semantic_mount(target.id) != Some(target.mount)
            || !self.registrations.keys().any(|group| {
                self.host
                    .get(*group)
                    .is_some_and(|node| node.find(target.id).is_some())
            })
        {
            return false;
        }
        matches!(
            self.host.admit_ordinary_focus(
                Some(target.id),
                visible,
                None,
                action_preparation::FocusOrigin::Direct
            ),
            action_preparation::FocusAdmission::Accepted { .. }
        )
    }
    pub fn help_tooltip(&self) -> Option<(ComponentId, &str, crate::feedback_view::OverlayLayout)> {
        if self.ready && self.active {
            self.host.help_tooltip()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod inset_tests {
    use super::*;
    struct Text;
    impl ButtonTextRenderer for Text {
        fn measure(&mut self, label: &str, role: proposal::TextRole, width: f32) -> Size {
            Size::new(
                (label.len() as f32 * 7.).min(width),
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
            _: tekes_ui_tokens::Rgba,
        ) {
        }
    }
    #[test]
    fn region_inset_preserves_legacy_literal_live_input_and_region_lifecycle() {
        let viewport = Rect::new(0., 0., 300., 100.);
        // Existing consumers can continue constructing the complete old literal.
        let mut region = ToolbarRegion {
            id: ComponentId(2),
            available: Rect::new(0., 0., 300., 42.),
            native_safe_area: Insets::ZERO,
            axis: Axis::Horizontal,
            scope: ToolbarRegionScope::Container,
        };
        let mut host: ToolbarHost<()> = ToolbarHost::new(ComponentId(1), 1, viewport).unwrap();
        host.set_regions(1, viewport, vec![region.clone()]).unwrap();
        host.register(ToolbarRegistration {
            region: region.id,
            order: 0,
            group: Content::new(
                ComponentId(3),
                ToolbarGroup::new(
                    ToolbarPlacement::Navigation,
                    vec![Content::new(ComponentId(4), Button::new("Action"))],
                ),
            ),
            bindings: vec![ToolbarCommandBinding {
                target: ComponentId(4),
                action: None,
                command: 0,
                source: (),
            }],
        })
        .unwrap();
        host.set_region_horizontal_inset(region.id, Some(0.))
            .unwrap();
        host.render(
            &mut Scene::new(),
            &mut Text,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        let point = host
            .content_host()
            .get(ComponentId(4))
            .unwrap()
            .frame()
            .center();
        assert!(host.event(&ContentEvent::PointerDown(point)).consumed);
        let revision = host.revision;
        host.set_region_horizontal_inset(region.id, Some(0.))
            .unwrap();
        assert!(host.ready);
        assert_eq!(host.revision, revision);
        host.event(&ContentEvent::PointerUp(point));
        assert_eq!(
            host.invocations.len(),
            1,
            "same value preserves the live press"
        );
        host.event(&ContentEvent::PointerDown(point));
        host.set_region_horizontal_inset(region.id, Some(3.))
            .unwrap();
        assert!(!host.ready);
        assert!(
            host.invocations.is_empty(),
            "changed geometry retires queued invocations"
        );
        host.render(
            &mut Scene::new(),
            &mut Text,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        host.event(&ContentEvent::PointerUp(point));
        assert!(
            host.drain_commands().is_empty(),
            "changed inset cancels the old press"
        );
        region.available.size.width = 280.;
        host.set_regions(1, viewport, vec![region.clone()]).unwrap();
        assert_eq!(
            host.content_host()
                .get(region.id)
                .unwrap()
                .component::<ToolbarContent>()
                .unwrap()
                .horizontal_inset,
            Some(3.)
        );
        assert!(matches!(
            host.set_region_horizontal_inset(region.id, Some(-1.)),
            Err(CompositionError::InvalidSlotCount)
        ));
        assert!(matches!(
            host.set_region_horizontal_inset(ComponentId(4), Some(0.)),
            Err(CompositionError::MissingId(_))
        ));
        host.set_regions(1, viewport, vec![]).unwrap();
        host.set_regions(1, viewport, vec![region.clone()]).unwrap();
        assert_eq!(
            host.content_host()
                .get(region.id)
                .unwrap()
                .component::<ToolbarContent>()
                .unwrap()
                .horizontal_inset,
            None
        );
    }

    #[test]
    fn update_group_children_preserves_unchanged_segments_and_validates_atomically() {
        let viewport = Rect::new(0., 0., 600., 120.);
        let region = ToolbarRegion::new(ComponentId(10), Rect::new(0., 0., 600., 44.));
        let mut host: ToolbarHost<u64> = ToolbarHost::new(ComponentId(1), 1, viewport).unwrap();
        host.set_regions(1, viewport, vec![region.clone()]).unwrap();

        let make_menu = |label: &str| {
            let mut m = MenuContent::new(label, Vec::new());
            m.set_entries(vec![MenuEntry::item("a", "Alpha")]).unwrap();
            m.set_trigger_variant(crate::paint::ButtonVariant::Toolbar);
            m
        };
        let make_btn =
            |label: &str| Button::new(label).with_variant(crate::paint::ButtonVariant::Toolbar);

        host.register(ToolbarRegistration {
            region: region.id,
            order: 0,
            group: Content::new(
                ComponentId(20),
                ToolbarGroup::new(
                    ToolbarPlacement::PrimaryAction,
                    vec![
                        Content::new(ComponentId(101), make_menu("Mode")),
                        Content::new(ComponentId(102), make_menu("Model")),
                        Content::new(ComponentId(103), make_btn("Effort")),
                    ],
                )
                .with_chrome(ToolbarGroupChrome::Capsule { divided: true }),
            ),
            bindings: vec![
                ToolbarCommandBinding {
                    target: ComponentId(101),
                    action: None,
                    command: 101,
                    source: 101,
                },
                ToolbarCommandBinding {
                    target: ComponentId(102),
                    action: None,
                    command: 102,
                    source: 102,
                },
                ToolbarCommandBinding {
                    target: ComponentId(103),
                    action: None,
                    command: 103,
                    source: 103,
                },
            ],
        })
        .unwrap();
        host.register(ToolbarRegistration {
            region: region.id,
            order: 1,
            group: Content::new(
                ComponentId(30),
                ToolbarGroup::new(
                    ToolbarPlacement::PrimaryAction,
                    vec![
                        Content::new(ComponentId(201), make_btn("Prev")),
                        Content::new(ComponentId(202), make_btn("Next")),
                    ],
                )
                .with_chrome(ToolbarGroupChrome::Capsule { divided: false }),
            ),
            bindings: vec![
                ToolbarCommandBinding {
                    target: ComponentId(201),
                    action: None,
                    command: 201,
                    source: 201,
                },
                ToolbarCommandBinding {
                    target: ComponentId(202),
                    action: None,
                    command: 202,
                    source: 202,
                },
            ],
        })
        .unwrap();

        let mut text = Text;
        host.render(
            &mut Scene::new(),
            &mut text,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();

        let m101 = host
            .content_host()
            .get(ComponentId(101))
            .unwrap()
            .mount_identity();
        let m102 = host
            .content_host()
            .get(ComponentId(102))
            .unwrap()
            .mount_identity();
        let m103 = host
            .content_host()
            .get(ComponentId(103))
            .unwrap()
            .mount_identity();
        let m201 = host
            .content_host()
            .get(ComponentId(201))
            .unwrap()
            .mount_identity();
        let m202 = host
            .content_host()
            .get(ComponentId(202))
            .unwrap()
            .mount_identity();

        // Open segment 101 menu and verify popup remains open across 3 -> 4 structural update.
        let p101 = host
            .content_host()
            .get(ComponentId(101))
            .unwrap()
            .frame()
            .center();
        assert!(host.event(&ContentEvent::PointerDown(p101)).consumed);
        assert!(host.event(&ContentEvent::PointerUp(p101)).consumed);
        assert!(
            host.content_host()
                .get(ComponentId(101))
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        // Atomic validation errors leave state and open menu untouched.
        assert!(matches!(
            host.update_group_children(ComponentId(999), vec![], vec![], vec![],),
            Err(CompositionError::MissingId(ComponentId(999)))
        ));
        assert!(matches!(
            host.update_group_children(
                ComponentId(20),
                vec![],
                vec![ComponentId(101), ComponentId(101)],
                vec![],
            ),
            Err(CompositionError::DuplicateId(ComponentId(101)))
        ));
        assert!(matches!(
            host.update_group_children(
                ComponentId(20),
                vec![],
                vec![ComponentId(101), ComponentId(102), ComponentId(888)],
                vec![],
            ),
            Err(CompositionError::MissingId(ComponentId(888)))
        ));
        assert!(matches!(
            host.update_group_children(
                ComponentId(20),
                vec![Content::new(ComponentId(201), make_btn("Dup"))],
                vec![ComponentId(101), ComponentId(201)],
                vec![],
            ),
            Err(CompositionError::DuplicateId(ComponentId(201)))
        ));
        assert!(
            host.content_host()
                .get(ComponentId(101))
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );

        // Expand 3 -> 4 segments: insert 104 between 102 and 103.
        host.update_group_children(
            ComponentId(20),
            vec![Content::new(ComponentId(104), make_btn("Fast"))],
            vec![
                ComponentId(101),
                ComponentId(102),
                ComponentId(104),
                ComponentId(103),
            ],
            vec![
                ToolbarCommandBinding {
                    target: ComponentId(101),
                    action: None,
                    command: 101,
                    source: 101,
                },
                ToolbarCommandBinding {
                    target: ComponentId(102),
                    action: None,
                    command: 102,
                    source: 102,
                },
                ToolbarCommandBinding {
                    target: ComponentId(104),
                    action: None,
                    command: 104,
                    source: 104,
                },
                ToolbarCommandBinding {
                    target: ComponentId(103),
                    action: None,
                    command: 103,
                    source: 103,
                },
            ],
        )
        .unwrap();

        host.render(
            &mut Scene::new(),
            &mut text,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(
            host.content_host()
                .get(ComponentId(101))
                .unwrap()
                .mount_identity(),
            m101
        );
        assert_eq!(
            host.content_host()
                .get(ComponentId(102))
                .unwrap()
                .mount_identity(),
            m102
        );
        assert_eq!(
            host.content_host()
                .get(ComponentId(103))
                .unwrap()
                .mount_identity(),
            m103
        );
        assert_eq!(
            host.content_host()
                .get(ComponentId(201))
                .unwrap()
                .mount_identity(),
            m201
        );
        assert_eq!(
            host.content_host()
                .get(ComponentId(202))
                .unwrap()
                .mount_identity(),
            m202
        );
        assert!(
            host.content_host()
                .get(ComponentId(101))
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open(),
            "unaffected open menu must stay open across group child insertion"
        );
        let f102 = host.content_host().get(ComponentId(102)).unwrap().frame();
        let f104 = host.content_host().get(ComponentId(104)).unwrap().frame();
        let f103 = host.content_host().get(ComponentId(103)).unwrap().frame();
        assert!((f102.max_x() - f104.min_x()).abs() < 0.001);
        assert!((f104.max_x() - f103.min_x()).abs() < 0.001);

        // Dismiss open menu 101 by clicking outside, then click new segment 104 -> fires binding 104.
        assert!(
            host.event(&ContentEvent::PointerDown(f104.center()))
                .consumed
        );
        assert!(host.event(&ContentEvent::PointerUp(f104.center())).consumed);
        assert!(
            !host
                .content_host()
                .get(ComponentId(101))
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );
        assert!(host.drain_commands().is_empty());
        assert!(
            host.event(&ContentEvent::PointerDown(f104.center()))
                .consumed
        );
        assert!(host.event(&ContentEvent::PointerUp(f104.center())).consumed);
        let cmds = host.drain_commands();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].command, 104);

        // Shrink 4 -> 3 segments removing 102 while keeping 101 open again.
        let p101_4 = host
            .content_host()
            .get(ComponentId(101))
            .unwrap()
            .frame()
            .center();
        assert!(host.event(&ContentEvent::PointerDown(p101_4)).consumed);
        assert!(host.event(&ContentEvent::PointerUp(p101_4)).consumed);
        assert!(
            host.content_host()
                .get(ComponentId(101))
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );
        host.update_group_children(
            ComponentId(20),
            vec![],
            vec![ComponentId(101), ComponentId(104), ComponentId(103)],
            vec![
                ToolbarCommandBinding {
                    target: ComponentId(101),
                    action: None,
                    command: 101,
                    source: 101,
                },
                ToolbarCommandBinding {
                    target: ComponentId(104),
                    action: None,
                    command: 104,
                    source: 104,
                },
                ToolbarCommandBinding {
                    target: ComponentId(103),
                    action: None,
                    command: 103,
                    source: 103,
                },
            ],
        )
        .unwrap();
        host.render(
            &mut Scene::new(),
            &mut text,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(host.content_host().get(ComponentId(102)).is_none());
        assert_eq!(
            host.content_host()
                .get(ComponentId(101))
                .unwrap()
                .mount_identity(),
            m101
        );
        assert_eq!(
            host.content_host()
                .get(ComponentId(103))
                .unwrap()
                .mount_identity(),
            m103
        );
        assert!(
            host.content_host()
                .get(ComponentId(101))
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        );
    }

    #[test]
    fn pressed_menu_survives_unrelated_refresh_and_cancels_on_disable_remove_or_reflow() {
        let viewport = Rect::new(0., 0., 600., 340.);
        let region = ToolbarRegion::new(ComponentId(27201), Rect::new(0., 0., 600., 44.));
        let group = ComponentId(27202);
        let control = ComponentId(27203);
        let ring = ComponentId(27204);
        let sibling_btn = ComponentId(27205);
        let other_group = ComponentId(27210);
        let other_btn = ComponentId(27211);

        let make_menu = || {
            let mut m = MenuContent::new("Models", Vec::new());
            m.set_entries(vec![MenuEntry::Submenu {
                value: "more".into(),
                label: "Custom".into(),
                disabled: false,
                entries: vec![MenuEntry::Item {
                    value: "local".into(),
                    label: "Local Runner".into(),
                    checked: None,
                    disabled: false,
                }],
            }])
            .unwrap();
            m.set_trigger_variant(crate::paint::ButtonVariant::Toolbar);
            m
        };
        let make_btn =
            |label: &str| Button::new(label).with_variant(crate::paint::ButtonVariant::Toolbar);

        let mut host: ToolbarHost<&str> =
            ToolbarHost::new(ComponentId(27200), 272, viewport).unwrap();
        host.set_regions(272, viewport, vec![region.clone()])
            .unwrap();
        host.register(ToolbarRegistration {
            region: region.id,
            order: 0,
            group: Content::new(
                other_group,
                ToolbarGroup::new(
                    ToolbarPlacement::Navigation,
                    vec![Content::new(other_btn, make_btn("Back"))],
                ),
            ),
            bindings: vec![ToolbarCommandBinding {
                target: other_btn,
                action: None,
                command: 1,
                source: "Nav",
            }],
        })
        .unwrap();
        host.register(ToolbarRegistration {
            region: region.id,
            order: 1,
            group: Content::new(
                group,
                ToolbarGroup::new(
                    ToolbarPlacement::SecondaryAction,
                    vec![
                        Content::new(control, make_menu()),
                        Content::new(ring, ProgressRingContent::new(0.25, "Usage")),
                        Content::new(sibling_btn, make_btn("S")),
                    ],
                )
                .with_chrome(ToolbarGroupChrome::Capsule { divided: true }),
            ),
            bindings: vec![
                ToolbarCommandBinding {
                    target: control,
                    action: None,
                    command: 2,
                    source: "Focus",
                },
                ToolbarCommandBinding {
                    target: sibling_btn,
                    action: None,
                    command: 3,
                    source: "Focus",
                },
            ],
        })
        .unwrap();

        let mut text = Text;
        let paint = |h: &mut ToolbarHost<&str>, t: &mut Text| {
            h.render_layers(
                &mut Scene::new(),
                &mut Scene::new(),
                t,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
        };
        let is_open = |h: &ToolbarHost<&str>| {
            h.content_host()
                .get(control)
                .unwrap()
                .component::<MenuContent>()
                .unwrap()
                .is_open()
        };
        let part_target = |h: &ToolbarHost<&str>, label: &str| {
            h.semantics()
                .into_iter()
                .find(|n| n.node.id == control)
                .and_then(|n| n.parts.into_iter().find(|(_, p)| p.semantics.name == label))
                .expect(label)
                .0
        };
        paint(&mut host, &mut text);

        // 1. Sibling ProgressRing refresh (25% -> 26%) + unrelated group refresh +
        //    unrelated group-level update (target == other_group) preserve press & open menu.
        let pos = host.content_host().get(control).unwrap().frame().center();
        assert!(host.event(&ContentEvent::PointerDown(pos)).consumed);
        host.update_component::<ProgressRingContent>(group, ring, |r| {
            assert!(r.set_fraction(0.26));
        })
        .unwrap();
        host.update_component::<Button>(other_group, other_btn, |b| {
            b.set_label("Back now");
        })
        .unwrap();
        host.update_component::<ToolbarGroup>(other_group, other_group, |g| {
            g.set_help(Some("Navigation".into()));
        })
        .unwrap();
        paint(&mut host, &mut text);
        assert_eq!(
            host.content_host().get(control).unwrap().frame().center(),
            pos
        );
        assert!(host.event(&ContentEvent::PointerUp(pos)).consumed);
        paint(&mut host, &mut text);
        assert!(
            is_open(&host),
            "pressed MenuContent must open after unrelated sibling/group refreshes"
        );

        // Verify submenu path selection delivers the expected MenuSelection payload.
        let sub_target = part_target(&host, "Custom");
        assert!(
            host.accessibility_action(sub_target, AccessibilityAction::Press)
                .consumed
        );
        paint(&mut host, &mut text);
        let leaf_target = part_target(&host, "Local Runner");
        assert!(
            host.accessibility_action(leaf_target, AccessibilityAction::Press)
                .consumed
        );
        paint(&mut host, &mut text);
        assert!(!is_open(&host));
        let cmds = host.drain_commands();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].command, 2);
        match cmds[0].payload.as_ref() {
            Some(ContentActionPayload::MenuSelection(selection)) => {
                assert_eq!(
                    selection.value_path(),
                    Some(["more".into(), "local".into()].as_slice())
                );
            }
            other => panic!("expected MenuSelection payload, got {other:?}"),
        }

        // 2. Sibling reflow moving pressed MenuContent out from under release point cancels safely.
        let before_reflow = host.content_host().get(control).unwrap().frame().center();
        assert!(
            host.event(&ContentEvent::PointerDown(before_reflow))
                .consumed
        );
        host.update_component::<Button>(group, sibling_btn, |b| {
            b.set_label("Much wider sibling label");
        })
        .unwrap();
        paint(&mut host, &mut text);
        let after_reflow = host.content_host().get(control).unwrap().frame();
        assert!(
            !after_reflow.contains(before_reflow),
            "widening trailing sibling must shift control away from old pointer position"
        );
        host.event(&ContentEvent::PointerUp(before_reflow));
        paint(&mut host, &mut text);
        assert!(
            !is_open(&host),
            "release outside reflowed MenuContent frame must not open"
        );

        // 3. Updating/disabling the pressed MenuContent itself cancels capture safely.
        let p_disable = host.content_host().get(control).unwrap().frame().center();
        assert!(host.event(&ContentEvent::PointerDown(p_disable)).consumed);
        host.update_component::<MenuContent>(group, control, |m| m.set_disabled(true))
            .unwrap();
        paint(&mut host, &mut text);
        host.event(&ContentEvent::PointerUp(p_disable));
        paint(&mut host, &mut text);
        assert!(!is_open(&host));
        host.update_component::<MenuContent>(group, control, |m| m.set_disabled(false))
            .unwrap();
        paint(&mut host, &mut text);

        // 4. Updating target == owning group cancels capture inside that group.
        let p_group = host.content_host().get(control).unwrap().frame().center();
        assert!(host.event(&ContentEvent::PointerDown(p_group)).consumed);
        host.update_component::<ToolbarGroup>(group, group, |g| {
            g.set_help(Some("Session".into()));
        })
        .unwrap();
        paint(&mut host, &mut text);
        host.event(&ContentEvent::PointerUp(p_group));
        paint(&mut host, &mut text);
        assert!(!is_open(&host));

        // 5. Removing the pressed MenuContent via update_group_children cancels cleanly.
        let p_remove = host.content_host().get(control).unwrap().frame().center();
        assert!(host.event(&ContentEvent::PointerDown(p_remove)).consumed);
        host.update_group_children(
            group,
            vec![],
            vec![ring, sibling_btn],
            vec![ToolbarCommandBinding {
                target: sibling_btn,
                action: None,
                command: 3,
                source: "Focus",
            }],
        )
        .unwrap();
        paint(&mut host, &mut text);
        assert!(host.content_host().get(control).is_none());
        host.event(&ContentEvent::PointerUp(p_remove));
        assert!(host.drain_commands().is_empty());
    }
}
