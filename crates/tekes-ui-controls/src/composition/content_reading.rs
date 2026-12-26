//! Opt-in structural reading over the existing Content tree and ScrollArea.
use super::*;
use crate::{ReadingDocumentVersion, ReadingUpdateError};
use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

mod checkpoint;
pub use checkpoint::{
    ContentReadingCheckpoint, ContentReadingCheckpointError, ContentReadingPosition,
    ContentReadingRestoreRequest,
};

impl Content {
    /// Notify only the original mounted source's ancestor path. The input event
    /// has already been consumed by that source and is never replayed here.
    pub(super) fn observe_manual_history(
        &mut self,
        source: ComponentId,
        mount: u64,
    ) -> Option<bool> {
        if !self.active() || self.component.semantics().disabled {
            return None;
        }
        if self.id == source {
            return (self.mount == mount
                && self.visible().is_some()
                && self
                    .component
                    .text_surface()
                    .is_some_and(|surface| surface.input.read_only && !surface.input.disabled))
            .then_some(false);
        }
        let changed = self
            .component
            .children_mut()?
            .iter_mut()
            .find_map(|child| child.observe_manual_history(source, mount))?;
        let observed = self
            .component_mut::<ScrollContent>()
            .and_then(|scroll| scroll.reading.as_mut())
            .is_some_and(ContentReadingState::observe_manual_history);
        Some(changed || observed)
    }

    /// Observe a stopped original child route without delivering its wheel a
    /// second time. This runs synchronously on each original ancestor: there
    /// is no retained callback that can cross mount/document generations.
    pub(super) fn observe_nested_reading(
        &mut self,
        event: &ContentEvent,
        source: ComponentId,
        response: &ContentResponse,
    ) -> bool {
        let ContentEvent::Scroll {
            position,
            delta,
            begin,
            momentum,
            ..
        } = event
        else {
            return false;
        };
        if !response.consumed
            || !delta.y.is_finite()
            || delta.y == 0.
            || !self.active()
            || self.component.semantics().disabled
        {
            return false;
        }
        let original_reader = self.find_active(source).is_some_and(|owner| {
            !owner.component.semantics().disabled
                && owner.visible().is_some_and(|r| r.contains(*position))
                && owner.curve_contains(*position)
                && owner.component.reading_scroll_source()
        });
        if !original_reader {
            return false;
        }
        self.component_mut::<ScrollContent>()
            .and_then(|scroll| scroll.reading.as_mut())
            // A fresh downward gesture also retires an old momentum fence;
            // only upward intent pauses following in this original method.
            // Original user-input and momentum fences apply. This changes
            // reading intent only; never parent ScrollArea geometry/offset.
            .is_some_and(|reading| reading.observe_scroll(*delta, *begin, *momentum))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentReadingAnchorUpdate {
    Preserved(ComponentId),
    /// First surviving successor, then predecessor, then first mounted item.
    /// None means no declared item has nonempty active layout.
    Fallback(Option<ComponentId>),
    FollowingLatest,
}

/// Result of the last completed layout, bound to the accepted document token.
/// Item-local positions use logical points. This does not pretend that an
/// arbitrary custom component exposes word/UTF-16 anchors; TextSurface's
/// semantic text-document transactions remain ReadingController's contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentReadingResult {
    pub version: ReadingDocumentVersion,
    pub anchor: ContentReadingAnchorUpdate,
    pub clamped: bool,
    pub user_input_won: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ContentTextAnchor {
    node: ComponentId,
    mount: u64,
    utf16: usize,
    within_line: f32,
    screen_y: f32,
    utf16_len: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Anchor {
    item: ComponentId,
    within: f32,
    screen_y: f32,
    fallback: Vec<ComponentId>,
    fallback_used: bool,
    text_anchor: Option<ContentTextAnchor>,
}
#[derive(Clone, Debug)]
struct SavedDocument {
    revision: u64,
    pub(super) following: bool,
    anchor: Option<Anchor>,
    offset: Point,
}

/// Read-only viewport and document geometry snapshot for opt-in reading controllers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadingViewportMetrics {
    pub scroll_y: f32,
    pub viewport_top: f32,
    pub viewport_height: f32,
    pub top_inset: f32,
    pub bottom_inset: f32,
    pub content_height: f32,
    pub base_document_height: f32,
    pub trailing_slack: f32,
    pub limit_y: f32,
    pub following: bool,
    pub page_origin: Option<f32>,
}

impl ReadingViewportMetrics {
    /// Tolerance separating real unrevealed content below the readable bottom
    /// edge from fractional-scroll / sub-pixel rounding noise.
    pub const TAIL_EPSILON: f32 = 1.0;

    /// Remaining logical-point height of real laid-out content hidden below
    /// the readable bottom edge (after accounting for floating
    /// `bottom_occlusion`), ignoring `bottom_inset`, `trailing_slack`, and
    /// sub-pixel rounding `<= TAIL_EPSILON`.
    pub fn unrevealed_content_tail(&self, bottom_occlusion: f32) -> f32 {
        if !self.viewport_height.is_finite()
            || self.viewport_height <= 0.0
            || !self.content_height.is_finite()
            || !self.scroll_y.is_finite()
        {
            return 0.0;
        }
        let occlusion = if bottom_occlusion.is_finite() {
            bottom_occlusion.clamp(0.0, self.viewport_height)
        } else {
            0.0
        };
        let real_limit_y = (self.base_document_height - self.viewport_height).max(0.0);
        let remaining_scroll = (real_limit_y - self.scroll_y).max(0.0);
        if remaining_scroll <= Self::TAIL_EPSILON {
            return 0.0;
        }
        let readable_bottom_doc_y = self.scroll_y + (self.viewport_height - occlusion).max(0.0);
        let hidden_tail = (self.content_height - readable_bottom_doc_y).max(0.0);
        if hidden_tail <= Self::TAIL_EPSILON {
            0.0
        } else {
            hidden_tail
        }
    }

    /// Whether real laid-out content extends below the readable bottom edge
    /// (independent of `self.following`).
    pub fn has_unrevealed_tail(&self, bottom_occlusion: f32) -> bool {
        self.unrevealed_content_tail(bottom_occlusion) > 0.0
    }
}

#[derive(Clone, Debug)]
pub(super) struct ContentReadingState {
    version: ReadingDocumentVersion,
    intent: Rc<()>,
    pub(super) items: Vec<ComponentId>,
    pub(super) item_mounts: BTreeMap<ComponentId, u64>,
    pub(super) following: bool,
    pub(super) page_origin: Option<f32>,
    pub(super) explicit_reveal: Option<u64>,
    memories: BTreeMap<String, SavedDocument>,
    frames: Vec<CollectedFrame>,
    viewport: Rect,
    visual_offset: Point,
    pending: Option<Anchor>,
    retained_text_anchor: Option<(ComponentId, ContentTextAnchor)>,
    restore_offset: Option<Point>,
    user_input: bool,
    momentum_fenced: bool,
    result: Option<ContentReadingResult>,
}

// Existing anchor clamp tolerance also bounds round-trip restoration noise.
const ANCHOR_EPSILON: f32 = 0.001;

fn child_reveal_clip(parent: &Content, child: &Content, clip: Option<Rect>) -> Option<Rect> {
    let vertical = parent.component.host_reveal_child_vertical_clip(child.id);
    match (clip, vertical) {
        (clip, None) => clip,
        (Some(clip), Some(vertical)) => {
            let top = clip.min_y().max(vertical.top);
            let bottom = clip.max_y().min(vertical.bottom);
            Some(Rect::new(
                clip.min_x(),
                top,
                clip.size.width,
                (bottom - top).max(0.0),
            ))
        }
        (None, Some(vertical)) => Some(Rect::new(
            child.frame.min_x(),
            vertical.top,
            child.frame.size.width,
            (vertical.bottom - vertical.top).max(0.0),
        )),
    }
}

fn find_active_with_clip(
    node: &Content,
    target: ComponentId,
    parent_clip: Option<Rect>,
    use_arranged_clip: bool,
) -> Option<(&Content, Option<Rect>)> {
    if !node.active() {
        return None;
    }
    if node.id == target {
        return Some((node, parent_clip));
    }
    let node_clip = match (parent_clip, use_arranged_clip) {
        (Some(parent), true) => Some(parent.intersection(&node.clip).unwrap_or_default()),
        (Some(parent), false) => Some(parent),
        (None, true) => Some(node.clip),
        (None, false) => None,
    };
    if node_clip.is_some_and(|clip| clip.is_empty()) {
        return None;
    }
    let child_base_clip = match (node_clip, node.component.host_reveal_local_clip()) {
        (Some(clip), Some(local)) => Some(clip.intersection(&local).unwrap_or_default()),
        (None, Some(local)) => Some(local),
        (clip, None) => clip,
    };
    if child_base_clip.is_some_and(|clip| clip.is_empty()) {
        return None;
    }
    for child in node.component.children() {
        let child_clip = child_reveal_clip(node, child, child_base_clip);
        if child_clip.is_some_and(|clip| clip.is_empty()) {
            continue;
        }
        if let Some(found) = find_active_with_clip(child, target, child_clip, use_arranged_clip) {
            return Some(found);
        }
    }
    None
}

fn find_visible_text_surface(
    node: &Content,
    parent_clip: Option<Rect>,
    use_arranged_clip: bool,
    target: Option<(ComponentId, u64)>,
) -> Option<(&Content, Rect)> {
    if !node.active() {
        return None;
    }
    let node_clip = match (parent_clip, use_arranged_clip) {
        (Some(parent), true) => Some(parent.intersection(&node.clip).unwrap_or_default()),
        (Some(parent), false) => Some(parent),
        (None, true) => Some(node.clip),
        (None, false) => None,
    };
    if node_clip.is_some_and(|clip| clip.is_empty()) {
        return None;
    }
    if target.is_none_or(|(id, mount)| node.id == id && node.mount == mount)
        && let Some(surface) = node.component.text_surface()
        && surface.paragraph.is_some()
        && surface.inner.size.height > 0.0
        && let Some(visible) = match node_clip {
            Some(clip) => surface.inner.intersection(&clip),
            None => Some(surface.inner),
        }
        && !visible.is_empty()
    {
        return Some((node, visible));
    }
    let child_base_clip = match (node_clip, node.component.host_reveal_local_clip()) {
        (Some(clip), Some(local)) => Some(clip.intersection(&local).unwrap_or_default()),
        (None, Some(local)) => Some(local),
        (clip, None) => clip,
    };
    if child_base_clip.is_some_and(|clip| clip.is_empty()) {
        return None;
    }
    for child in node.component.children() {
        let child_clip = child_reveal_clip(node, child, child_base_clip);
        if child_clip.is_some_and(|clip| clip.is_empty()) {
            continue;
        }
        if let Some(found) = find_visible_text_surface(child, child_clip, use_arranged_clip, target)
        {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod reading_telemetry {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(in crate::composition) struct ReadingFallbackTelemetry {
        pub(in crate::composition) original_checks: usize,
        pub(in crate::composition) index_inserts: usize,
        pub(in crate::composition) fallback_probes: usize,
    }

    thread_local! {
        static READING_FALLBACK_TELEMETRY: std::cell::Cell<ReadingFallbackTelemetry> =
            const { std::cell::Cell::new(ReadingFallbackTelemetry {
                original_checks: 0,
                index_inserts: 0,
                fallback_probes: 0,
            }) };
    }

    pub(in crate::composition) fn reset_reading_fallback_telemetry() {
        READING_FALLBACK_TELEMETRY.with(|cell| cell.set(ReadingFallbackTelemetry::default()));
    }

    pub(in crate::composition) fn reading_fallback_telemetry() -> ReadingFallbackTelemetry {
        READING_FALLBACK_TELEMETRY.with(std::cell::Cell::get)
    }

    pub(super) fn record_original_check() {
        READING_FALLBACK_TELEMETRY.with(|cell| {
            let mut t = cell.get();
            t.original_checks += 1;
            cell.set(t);
        });
    }

    pub(super) fn record_index_insert() {
        READING_FALLBACK_TELEMETRY.with(|cell| {
            let mut t = cell.get();
            t.index_inserts += 1;
            cell.set(t);
        });
    }

    pub(super) fn record_fallback_probe() {
        READING_FALLBACK_TELEMETRY.with(|cell| {
            let mut t = cell.get();
            t.fallback_probes += 1;
            cell.set(t);
        });
    }
}

#[cfg(test)]
use reading_telemetry::{
    reading_fallback_telemetry, record_fallback_probe, record_index_insert, record_original_check,
    reset_reading_fallback_telemetry,
};

#[derive(Clone, Copy, Debug)]
pub(super) struct CollectedFrame {
    id: ComponentId,
    frame: Rect,
    visible_frame: Rect,
    arranged_clip: Rect,
}

impl CollectedFrame {
    #[cfg(test)]
    fn unclipped(id: ComponentId, frame: Rect) -> Self {
        Self {
            id,
            frame,
            visible_frame: frame,
            arranged_clip: frame,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct CollectedItems {
    frames: Vec<CollectedFrame>,
    mounts: Vec<(ComponentId, u64)>,
}

fn collect_active_items_node(
    node: &Content,
    ancestor_clip: Option<Rect>,
    wanted: &BTreeSet<ComponentId>,
    found: &mut BTreeMap<ComponentId, (Rect, Rect, Rect, u64)>,
) {
    if !node.active() || found.len() == wanted.len() {
        return;
    }
    if wanted.contains(&node.id) {
        let visible_frame = match ancestor_clip {
            Some(clip) => node.frame.intersection(&clip).unwrap_or_default(),
            None => node.frame,
        };
        found
            .entry(node.id)
            .or_insert((node.frame, visible_frame, node.clip, node.mount));
        if found.len() == wanted.len() {
            return;
        }
    }
    let child_base_clip = match (ancestor_clip, node.component.host_reveal_local_clip()) {
        (Some(clip), Some(local)) => Some(clip.intersection(&local).unwrap_or_default()),
        (None, Some(local)) => Some(local),
        (clip, None) => clip,
    };
    for child in node.component.children() {
        let child_clip = child_reveal_clip(node, child, child_base_clip);
        collect_active_items_node(child, child_clip, wanted, found);
        if found.len() == wanted.len() {
            return;
        }
    }
}

fn valid_items(items: &[ComponentId]) -> bool {
    items.iter().copied().collect::<BTreeSet<_>>().len() == items.len()
}
fn collect_items(children: &[Content], items: &[ComponentId]) -> CollectedItems {
    if items.is_empty() {
        return CollectedItems::default();
    }
    let wanted: BTreeSet<ComponentId> = items.iter().copied().collect();
    let mut found = BTreeMap::new();
    for child in children {
        collect_active_items_node(child, None, &wanted, &mut found);
        if found.len() == wanted.len() {
            break;
        }
    }
    let mut frames = Vec::with_capacity(found.len());
    let mut mounts = Vec::with_capacity(found.len());
    for id in items {
        if let Some((frame, visible_frame, arranged_clip, mount)) = found.get(id)
            && frame.size.height > 0.0
            && frame.size.width > 0.0
        {
            frames.push(CollectedFrame {
                id: *id,
                frame: *frame,
                visible_frame: *visible_frame,
                arranged_clip: *arranged_clip,
            });
            mounts.push((*id, *mount));
        }
    }
    CollectedItems { frames, mounts }
}

impl ContentReadingState {
    pub(super) fn observe_manual_history(&mut self) -> bool {
        self.intent = Rc::new(());
        let changed = self.following
            || self.page_origin.is_some()
            || !self.user_input
            || self.pending.is_some()
            || self.retained_text_anchor.is_some()
            || self.restore_offset.is_some();
        self.following = false;
        self.page_origin = None;
        self.user_input = true;
        self.pending = None;
        self.retained_text_anchor = None;
        self.restore_offset = None;
        // A later continuation of an older wheel is not fresh user intent.
        self.momentum_fenced = true;
        changed
    }

    pub(super) fn capture(&self, scroll: &ScrollArea) -> Option<Anchor> {
        self.capture_with_children(scroll, None)
    }

    pub(super) fn capture_with_children(
        &self,
        scroll: &ScrollArea,
        children: Option<&[Content]>,
    ) -> Option<Anchor> {
        if self.frames.is_empty() {
            return self.pending.clone();
        }
        // Stored frames precede a new layout. Include input received since
        // those frames were arranged, so an arriving update cannot undo it.
        let delta_x = scroll.visual_offset().x - self.visual_offset.x;
        let delta_y = scroll.visual_offset().y - self.visual_offset.y;
        let top = self.viewport.min_y() + delta_y;
        let outer_clip = Rect::new(
            self.viewport.min_x() + delta_x,
            top,
            self.viewport.size.width,
            self.viewport.size.height,
        );
        let use_arranged_clip = delta_x == 0.0 && delta_y == 0.0;
        // An arrival can leave a sliver of a preceding item visible. Without
        // new scrolling, keep the original item instead of re-anchoring to
        // that sliver before a later width/font reflow.
        let keep_retained = !self.user_input && delta_y == 0.0;
        let retained = if keep_retained {
            self.pending.as_ref().map(|a| a.item).or_else(|| {
                self.result.as_ref().and_then(|r| match &r.anchor {
                    ContentReadingAnchorUpdate::Preserved(id)
                    | ContentReadingAnchorUpdate::Fallback(Some(id)) => Some(*id),
                    _ => None,
                })
            })
        } else {
            None
        };
        let effective = |entry: &CollectedFrame| -> Option<Rect> {
            let base = if use_arranged_clip {
                entry.visible_frame.intersection(&entry.arranged_clip)?
            } else {
                entry.visible_frame
            };
            let clipped = base.intersection(&outer_clip)?;
            (!clipped.is_empty()).then_some(clipped)
        };
        let visible = self
            .frames
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| effective(entry).map(|eff| (idx, entry, eff)));
        let chosen = visible
            .clone()
            .find(|(_, entry, _)| retained == Some(entry.id))
            .map(|(idx, entry, _)| (idx, entry))
            .or_else(|| {
                visible
                    .min_by(|(_, a, eff_a), (_, b, eff_b)| {
                        eff_a
                            .min_y()
                            .total_cmp(&eff_b.min_y())
                            .then_with(|| a.frame.min_y().total_cmp(&b.frame.min_y()))
                    })
                    .map(|(idx, entry, _)| (idx, entry))
            })
            .or_else(|| self.frames.iter().enumerate().next_back())?;
        let (index, entry) = chosen;
        let item = &entry.id;
        let frame = &entry.frame;
        let within = (top - frame.min_y()).clamp(0.0, frame.size.height);
        let fallback = self.frames[index + 1..]
            .iter()
            .chain(self.frames[..index].iter().rev())
            .map(|entry| entry.id)
            .collect();
        let text_anchor = children.and_then(|kids| {
            let (item_node, item_parent_clip) = kids.iter().find_map(|c| {
                find_active_with_clip(c, *item, Some(outer_clip), use_arranged_clip)
            })?;
            if keep_retained
                && let Some((ret_item, ret_ta)) = &self.retained_text_anchor
                && *ret_item == *item
                && let Some((desc, _)) = find_visible_text_surface(
                    item_node,
                    item_parent_clip,
                    use_arranged_clip,
                    Some((ret_ta.node, ret_ta.mount)),
                )
                && let Some(surface) = desc.component.text_surface()
                && surface
                    .paragraph
                    .as_ref()
                    .is_some_and(|p| ret_ta.utf16 <= p.utf16_len && ret_ta.utf16_len == p.utf16_len)
            {
                return Some(ret_ta.clone());
            }
            let (desc, vis) =
                find_visible_text_surface(item_node, item_parent_clip, use_arranged_clip, None)?;
            let surface = desc.component.text_surface()?;
            let paragraph = surface.paragraph.as_ref()?;
            let anchor_top = top.max(vis.min_y());
            let local_y =
                (anchor_top - surface.inner.min_y() + surface.scroll.visual_offset().y).max(0.0);
            let line = paragraph
                .lines
                .iter()
                .rev()
                .find(|l| (l.top as f32) <= local_y)
                .or_else(|| paragraph.lines.first())?;
            let within_line = (local_y - line.top as f32).clamp(0.0, line.height as f32);
            let line_screen_y = surface.inner.min_y() - surface.scroll.visual_offset().y
                + line.top as f32
                + within_line
                - top;
            Some(ContentTextAnchor {
                node: desc.id,
                mount: desc.mount,
                utf16: line.utf16.start,
                within_line,
                screen_y: line_screen_y,
                utf16_len: paragraph.utf16_len,
            })
        });
        Some(Anchor {
            item: *item,
            within,
            screen_y: frame.min_y() + within - top,
            fallback,
            fallback_used: false,
            text_anchor,
        })
    }
    pub(super) fn prepare(&mut self, scroll: &mut ScrollArea) {
        if let Some(offset) = self.restore_offset.take() {
            scroll.cancel_page_animation();
            scroll.scroll_by(offset.x - scroll.offset.x, offset.y - scroll.offset.y);
        }
        if self.following {
            if let Some(origin) = self.page_origin {
                let target_y = origin.clamp(0.0, scroll.limit().y);
                if !scroll.is_page_animating_to_y(target_y) {
                    scroll.scroll_by(0.0, target_y - scroll.offset.y);
                }
            } else {
                scroll.scroll_by(0.0, scroll.limit().y - scroll.offset.y);
            }
        }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn restore(
        &mut self,
        scroll: &mut ScrollArea,
        children: &[Content],
        viewport: Rect,
        anchor: Option<Anchor>,
    ) -> bool {
        self.restore_and_collect(scroll, children, viewport, anchor)
            .0
    }
    pub(super) fn restore_and_collect(
        &mut self,
        scroll: &mut ScrollArea,
        children: &[Content],
        viewport: Rect,
        anchor: Option<Anchor>,
    ) -> (bool, Option<CollectedItems>) {
        if viewport.size.height <= 0.0 || viewport.size.width <= 0.0 {
            self.retained_text_anchor = anchor
                .as_ref()
                .and_then(|a| a.text_anchor.clone().map(|ta| (a.item, ta)));
            self.pending = anchor;
            self.result = Some(ContentReadingResult {
                version: self.version.clone(),
                anchor: ContentReadingAnchorUpdate::Fallback(None),
                clamped: false,
                user_input_won: self.user_input,
            });
            return (false, None);
        }
        let collected = collect_items(children, &self.items);
        let items = &collected.frames;
        let mut clamped = false;
        self.retained_text_anchor = None;
        let (target, status) = if self.explicit_reveal == Some(scroll.reveal_identity()) {
            // Explicit navigation already owns this offset; do not compensate
            // its animated nested-child movement as if it were content reflow.
            let anchor = items.iter().find(|entry| {
                entry
                    .visible_frame
                    .intersection(&entry.arranged_clip)
                    .and_then(|rect| rect.intersection(&viewport))
                    .is_some_and(|rect| !rect.is_empty())
            });
            (
                scroll.offset.y,
                anchor.map_or(ContentReadingAnchorUpdate::Fallback(None), |entry| {
                    ContentReadingAnchorUpdate::Preserved(entry.id)
                }),
            )
        } else if self.following {
            let target_y = match self.page_origin {
                Some(origin)
                    if scroll.is_page_animating_to_y(origin.clamp(0.0, scroll.limit().y)) =>
                {
                    scroll.offset.y
                }
                Some(origin) => origin,
                None => scroll.limit().y,
            };
            (target_y, ContentReadingAnchorUpdate::FollowingLatest)
        } else if let Some(anchor) = anchor {
            let original = items.iter().find(|entry| {
                #[cfg(test)]
                record_original_check();
                entry.id == anchor.item
            });
            let candidate = original
                .or_else(|| {
                    if anchor.fallback.is_empty() || items.is_empty() {
                        return None;
                    }
                    let mut by_id = HashMap::with_capacity(items.len());
                    for entry in items {
                        #[cfg(test)]
                        record_index_insert();
                        by_id.insert(entry.id, entry);
                    }
                    anchor.fallback.iter().find_map(|id| {
                        #[cfg(test)]
                        record_fallback_probe();
                        by_id.get(id).copied()
                    })
                })
                .or_else(|| items.first());
            if let Some(entry) = candidate {
                let id = &entry.id;
                let frame = &entry.frame;
                let text_displacement = original.and_then(|_| {
                    let ta = anchor.text_anchor.as_ref()?;
                    let (item_node, item_parent_clip) = children
                        .iter()
                        .find_map(|c| find_active_with_clip(c, *id, None, false))?;
                    let (desc, visible) = find_visible_text_surface(
                        item_node,
                        item_parent_clip,
                        false,
                        Some((ta.node, ta.mount)),
                    )?;
                    let surface = desc.component.text_surface()?;
                    let paragraph = surface.paragraph.as_ref()?;
                    if ta.utf16 > paragraph.utf16_len || ta.utf16_len != paragraph.utf16_len {
                        return None;
                    }
                    let line = paragraph
                        .lines
                        .iter()
                        .rev()
                        .find(|l| l.utf16.start <= ta.utf16)
                        .or_else(|| paragraph.lines.first())?;
                    let line_top =
                        surface.inner.min_y() - surface.scroll.visual_offset().y + line.top as f32;
                    let line_bottom = line_top + line.height as f32;
                    if line_bottom <= visible.min_y() || line_top >= visible.max_y() {
                        return None;
                    }
                    let within_line = ta.within_line.min(line.height as f32);
                    clamped = (within_line - ta.within_line).abs() > ANCHOR_EPSILON;
                    let displacement = f64::from(surface.inner.min_y())
                        - f64::from(surface.scroll.visual_offset().y)
                        + f64::from(line.top as f32)
                        + f64::from(within_line)
                        - f64::from(viewport.min_y())
                        - f64::from(ta.screen_y);
                    self.retained_text_anchor = Some((*id, ta.clone()));
                    Some(displacement)
                });
                let displacement = text_displacement.unwrap_or_else(|| {
                    let local = if original.is_some() {
                        anchor.within.min(frame.size.height)
                    } else {
                        0.0
                    };
                    clamped = original.is_some() && (local - anchor.within).abs() > ANCHOR_EPSILON;
                    // Resolve displacement before adding the retained offset.
                    // f32 intermediate sums can otherwise move an unchanged
                    // fractional user offset by one ULP after navigation stops.
                    f64::from(frame.min_y()) + f64::from(local)
                        - f64::from(viewport.min_y())
                        - f64::from(anchor.screen_y)
                });
                let target = (f64::from(scroll.offset.y) + displacement) as f32;
                (
                    target,
                    if original.is_some() && !anchor.fallback_used {
                        ContentReadingAnchorUpdate::Preserved(*id)
                    } else {
                        ContentReadingAnchorUpdate::Fallback(Some(*id))
                    },
                )
            } else {
                (0.0, ContentReadingAnchorUpdate::Fallback(None))
            }
        } else {
            let initial = items
                .iter()
                .find(|entry| {
                    entry
                        .visible_frame
                        .intersection(&entry.arranged_clip)
                        .and_then(|rect| rect.intersection(&viewport))
                        .is_some_and(|rect| !rect.is_empty())
                })
                .or_else(|| items.first())
                .map(|entry| entry.id);
            (
                if self.user_input {
                    scroll.offset.y
                } else {
                    0.0
                },
                ContentReadingAnchorUpdate::Fallback(initial),
            )
        };
        let applied = target.clamp(0.0, scroll.limit().y);
        clamped |= (target - applied).abs() > ANCHOR_EPSILON;
        let delta = applied - scroll.offset.y;
        // Keep a fractional manual offset bit-identical on unchanged reflow;
        // below the existing anchor tolerance there is no clamped movement.
        let changed = delta.abs() > ANCHOR_EPSILON && scroll.scroll_by(0.0, delta);
        self.result = Some(ContentReadingResult {
            version: self.version.clone(),
            anchor: status,
            clamped,
            user_input_won: self.user_input,
        });
        (changed, (!changed).then_some(collected))
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn record_collected(
        &mut self,
        scroll: &ScrollArea,
        children: &[Content],
        viewport: Rect,
        collected: Option<CollectedItems>,
    ) {
        if viewport.size.height <= 0.0 || viewport.size.width <= 0.0 {
            self.frames.clear();
            return;
        }
        let collected = collected.unwrap_or_else(|| collect_items(children, &self.items));
        self.frames = collected.frames;
        for (id, mount) in collected.mounts {
            self.item_mounts.entry(id).or_insert(mount);
        }
        self.viewport = viewport;
        self.visual_offset = scroll.visual_offset();
        self.pending = None;
        self.user_input = false;
    }
    pub(super) fn observe_scroll(&mut self, delta: Point, begin: bool, momentum: bool) -> bool {
        if momentum && self.momentum_fenced {
            return false;
        }
        if !momentum && (begin || delta != Point::default()) {
            self.momentum_fenced = false;
        }
        if delta.y != 0.0 {
            self.intent = Rc::new(());
            // Before an imported/new attachment has its first layout, any
            // fresh input owns the position, including downward input.
            if delta.y < 0.0 || (self.frames.is_empty() && self.result.is_none()) {
                self.following = false;
                self.page_origin = None;
            }
            self.user_input = true;
            // A document switch's saved position must not override new input.
            self.pending = None;
            self.retained_text_anchor = None;
            self.restore_offset = None;
        }
        true
    }
    pub(super) fn fence_momentum(&mut self) {
        self.momentum_fenced = true;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ReaderUnmountWrites {
    pub(super) key: String,
    pub(super) revision: u64,
    pub(super) original: ReadingDocumentVersion,
    pending: Option<Anchor>,
    offset: Point,
}
pub(super) fn reader_preparation_work(state: &ContentReadingState, calls: usize) -> Option<usize> {
    let fallback = state.pending.as_ref().map_or(0, |a| a.fallback.len());
    let per = state
        .frames
        .len()
        .checked_add(fallback)?
        .checked_mul(std::mem::size_of::<ComponentId>())?
        .checked_add(state.version.key().len().checked_mul(4)?)?
        .checked_add(512)?;
    per.checked_mul(calls)?.checked_mul(4)
}
pub(super) fn prepare_reader_writes(
    state: &ContentReadingState,
    scroll: &ScrollArea,
) -> ReaderUnmountWrites {
    ReaderUnmountWrites {
        key: state.version.key().into(),
        revision: state.version.revision(),
        original: state.version.clone(),
        pending: state.capture(scroll),
        offset: scroll.offset,
    }
}
pub(super) fn apply_reader_writes(
    state: &mut ContentReadingState,
    writes: ReaderUnmountWrites,
    version: ReadingDocumentVersion,
) {
    state.retained_text_anchor = writes
        .pending
        .as_ref()
        .and_then(|a| a.text_anchor.clone().map(|ta| (a.item, ta)));
    state.pending = writes.pending;
    state.restore_offset = Some(writes.offset);
    state.frames.clear();
    state.item_mounts.clear();
    state.explicit_reveal = None;
    state.momentum_fenced = true;
    state.version = version;
    state.result = None;
}
impl ScrollContent {
    /// Initialize an unmounted original reader, including one retained by a public
    /// compliant wrapper. Mounted document changes use the existing Host transaction.
    /// Allocation here is caller preparation, before a checked Content request.
    pub fn initialize_reading_document(
        &mut self,
        key: impl Into<String>,
        revision: u64,
        items: Vec<ComponentId>,
    ) -> Result<ReadingDocumentVersion, ReadingUpdateError> {
        if self.reading_mounted {
            return Err(ReadingUpdateError::InvalidDocument);
        }
        self.attach_reading(key.into(), revision, items)
    }

    fn attach_reading(
        &mut self,
        key: String,
        revision: u64,
        items: Vec<ComponentId>,
    ) -> Result<ReadingDocumentVersion, ReadingUpdateError> {
        if !valid_items(&items) {
            return Err(ReadingUpdateError::InvalidDocument);
        }
        if let Some(state) = &self.reading {
            let known = if state.version.key() == key {
                Some(state.version.revision())
            } else {
                state.memories.get(&key).map(|m| m.revision)
            };
            if known.is_some_and(|known| revision < known) {
                return Err(ReadingUpdateError::StaleRevision);
            }
        }
        let version = ReadingDocumentVersion::attach(key, revision)?;
        let mut memories = BTreeMap::new();
        if let Some(state) = &mut self.reading {
            let saved = SavedDocument {
                revision: state.version.revision(),
                following: state.following,
                anchor: state.capture_with_children(&self.scroll, Some(&self.children)),
                offset: state.restore_offset.unwrap_or(self.scroll.offset),
            };
            memories = std::mem::take(&mut state.memories);
            memories.insert(state.version.key().into(), saved);
        }
        let saved = memories.remove(version.key());
        let following = saved.as_ref().is_some_and(|m| m.following);
        let pending = saved.as_ref().and_then(|m| m.anchor.clone());
        let retained_text_anchor = pending
            .as_ref()
            .and_then(|a| a.text_anchor.clone().map(|ta| (a.item, ta)));
        let restore_offset = Some(saved.map_or(Point::default(), |m| m.offset));
        // Switching documents ends the old document's input ownership, not the
        // sibling composer's focus, selection, text or IME transaction.
        self.trailing_slack = 0.0;
        self.last_real_content_height = 0.0;
        self.last_base_document_height = 0.0;
        self.scroll.cancel();
        self.scroll
            .scroll_by(-self.scroll.offset.x, -self.scroll.offset.y);
        self.reading = Some(ContentReadingState {
            version: version.clone(),
            intent: Rc::new(()),
            items,
            item_mounts: BTreeMap::new(),
            following,
            page_origin: None,
            explicit_reveal: None,
            memories,
            frames: Vec::new(),
            viewport: Rect::default(),
            visual_offset: Point::default(),
            pending,
            retained_text_anchor,
            restore_offset,
            user_input: false,
            momentum_fenced: true,
            result: None,
        });
        Ok(version)
    }
    fn advance_reading(
        &mut self,
        expected: &ReadingDocumentVersion,
        revision: u64,
        items: Vec<ComponentId>,
    ) -> Result<ReadingDocumentVersion, ReadingUpdateError> {
        if !valid_items(&items) {
            return Err(ReadingUpdateError::InvalidDocument);
        }
        let state = self
            .reading
            .as_mut()
            .ok_or(ReadingUpdateError::WrongDocument)?;
        let version = state.version.advanced(expected, revision)?;
        state.pending = state.capture_with_children(&self.scroll, Some(&self.children));
        state.version = version.clone();
        state.items = items;
        state.item_mounts.clear();
        state.explicit_reveal = None;
        state.result = None;
        Ok(version)
    }
    /// Declared stable item IDs from the original current document.
    pub fn reading_items(&self) -> &[ComponentId] {
        self.reading
            .as_ref()
            .map_or(&[], |state| state.items.as_slice())
    }
    pub fn reading_document_version(&self) -> Option<&ReadingDocumentVersion> {
        self.reading.as_ref().map(|s| &s.version)
    }
    pub fn reading_result(&self) -> Option<&ContentReadingResult> {
        self.reading.as_ref().and_then(|s| s.result.as_ref())
    }
    pub fn is_following_latest(&self) -> bool {
        self.reading.as_ref().is_some_and(|s| s.following)
    }
    pub fn stop_following(&mut self) {
        self.scroll.cancel_page_animation();
        if let Some(state) = &mut self.reading {
            state.intent = Rc::new(());
            state.following = false;
            state.page_origin = None;
            state.pending = None;
            state.retained_text_anchor = None;
            state.restore_offset = None;
        }
    }
    /// Explicit user action only. Arrivals and layout never opt into following.
    /// Returns false on an ordinary, non-reading viewport.
    pub fn follow_latest(&mut self) -> bool {
        self.scroll.cancel_page_animation();
        let Some(state) = &mut self.reading else {
            return false;
        };
        state.intent = Rc::new(());
        let changed = !state.following;
        state.following = true;
        state.page_origin = None;
        state.explicit_reveal = None;
        state.momentum_fenced = true;
        state.pending = None;
        state.retained_text_anchor = None;
        state.restore_offset = None;
        self.scroll.cancel();
        self.scroll
            .scroll_by(0.0, self.scroll.limit().y - self.scroll.offset.y)
            || changed
    }
    pub(super) fn reading_unmounted(&mut self) {
        if let Some(state) = &mut self.reading {
            let writes = prepare_reader_writes(state, &self.scroll);
            match ReadingDocumentVersion::attach(writes.key.clone(), writes.revision) {
                Ok(version) => apply_reader_writes(state, writes, version),
                Err(_) => self.reading = None,
            }
        }
    }
}

impl ContentHost {
    /// Attach a document and its caller-owned ordered stable item keys. The
    /// callback uses existing insert/remove/reorder/get_mut APIs; the library
    /// owns geometry compensation. No callback runs for an invalid attachment.
    /// A->B->A gets a fresh token and restores each document's reading intent.
    pub fn set_scroll_reading_document<R>(
        &mut self,
        owner: ComponentId,
        key: impl Into<String>,
        revision: u64,
        items: Vec<ComponentId>,
        update: impl FnOnce(&mut Self) -> R,
    ) -> Result<(ReadingDocumentVersion, R), ReadingUpdateError> {
        if self.reading_transaction {
            return Err(ReadingUpdateError::InvalidDocument);
        }
        let scroll = self
            .root
            .find_mut(owner)
            .and_then(|c| c.component_mut::<ScrollContent>())
            .ok_or(ReadingUpdateError::InvalidDocument)?;
        let version = scroll.attach_reading(key.into(), revision, items)?;
        Ok((version, self.run_reading_transaction(update)))
    }
    /// Keep the request's expected token. Identity/revision is validated before
    /// the synchronous callback can mutate any tree/editor state. The next
    /// ordinary render measures and restores inside layout before painting.
    /// This is not rollback for arbitrary application callbacks/panics; do not
    /// replace the reading owner within its own callback. Missing/unmounted
    /// declared items produce the documented deterministic layout fallback.
    pub fn update_scroll_reading_document<R>(
        &mut self,
        owner: ComponentId,
        expected: &ReadingDocumentVersion,
        revision: u64,
        items: Vec<ComponentId>,
        update: impl FnOnce(&mut Self) -> R,
    ) -> Result<(ReadingDocumentVersion, R), ReadingUpdateError> {
        if self.reading_transaction {
            return Err(ReadingUpdateError::InvalidDocument);
        }
        let scroll = self
            .root
            .find_mut(owner)
            .and_then(|c| c.component_mut::<ScrollContent>())
            .ok_or(ReadingUpdateError::InvalidDocument)?;
        let version = scroll.advance_reading(expected, revision, items)?;
        Ok((version, self.run_reading_transaction(update)))
    }
    fn run_reading_transaction<R>(&mut self, update: impl FnOnce(&mut Self) -> R) -> R {
        self.reading_transaction = true;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| update(self)));
        self.reading_transaction = false;
        self.dirty = true;
        match result {
            Ok(result) => result,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }
}

// Synchronous typed update only: no callback, second controller or history copy.
#[derive(Debug)]
pub(super) struct PreparedContentReadingAdvance {
    version: ReadingDocumentVersion,
    returned: ReadingDocumentVersion,
    items: Vec<ComponentId>,
    pending: Option<Anchor>,
}
/// Account before allocating the plan. Old frame/pending fallback storage is
/// independent of how small the incoming document becomes.
pub(super) fn reading_plan_cost(
    state: &ContentReadingState,
    expected: &ReadingDocumentVersion,
    count: usize,
) -> Option<(usize, usize)> {
    let anchor = !state.frames.is_empty() || state.pending.is_some();
    let fallback = if state.frames.is_empty() {
        state.pending.as_ref().map_or(0, |a| a.fallback.len())
    } else {
        state.frames.len() - 1
    };
    let units = count
        .checked_mul(3)?
        .checked_add(2)?
        .checked_add(usize::from(anchor))?
        .checked_add(fallback)?;
    let bytes = count
        .checked_mul(std::mem::size_of::<ComponentId>())?
        .checked_mul(3)?
        .checked_add(expected.key().len().checked_mul(2)?)?
        .checked_add(usize::from(anchor).checked_mul(std::mem::size_of::<Anchor>())?)?
        .checked_add(fallback.checked_mul(std::mem::size_of::<ComponentId>())?)?;
    Some((units, bytes))
}
pub(super) fn validate_reading_current(
    state: &ContentReadingState,
    expected: &ReadingDocumentVersion,
) -> Result<(), ReadingUpdateError> {
    state.version.validate_current(expected)
}
pub(super) fn prepare_reading_advance(
    state: &ContentReadingState,
    scroll: &ScrollArea,
    expected: &ReadingDocumentVersion,
    revision: u64,
    items: Vec<ComponentId>,
) -> Result<PreparedContentReadingAdvance, ReadingUpdateError> {
    if !valid_items(&items) {
        return Err(ReadingUpdateError::InvalidDocument);
    }
    let version = state.version.advanced(expected, revision)?;
    let returned = version.clone();
    // Capture while the original result still identifies the retained item;
    // clearing result first would re-anchor to a preceding visible sliver.
    let pending = state.capture(scroll);
    Ok(PreparedContentReadingAdvance {
        version,
        returned,
        items,
        pending,
    })
}
impl PreparedContentReadingAdvance {
    /// Call after final current-owner/token validation, in the same typed update.
    /// No search, allocation, callback, refusal or Result after tree commit.
    pub(super) fn commit(self, state: &mut ContentReadingState) -> ReadingDocumentVersion {
        state.pending = self.pending;
        state.version = self.version;
        state.items = self.items;
        state.item_mounts.clear();
        state.explicit_reveal = None;
        state.result = None;
        self.returned
    }
}

#[cfg(test)]
mod prepared_reading_advance_tests {
    use super::*;
    fn reader() -> ScrollContent {
        let mut reader = ScrollContent::new(
            ScrollArea::default(),
            Content::new(ComponentId(1), TextContent::new("fixture")),
        );
        reader
            .initialize_reading_document(
                "prepared-reader",
                1,
                vec![ComponentId(1), ComponentId(2), ComponentId(3)],
            )
            .unwrap();
        reader
            .scroll
            .layout(Size::new(100., 60.), Size::new(100., 300.));
        let state = reader.reading.as_mut().unwrap();
        state.restore_offset = None;
        state.viewport = Rect::new(0., 0., 100., 60.);
        state.frames = vec![
            CollectedFrame::unclipped(ComponentId(1), Rect::new(0., 0., 100., 5.)),
            CollectedFrame::unclipped(ComponentId(2), Rect::new(0., 5., 100., 30.)),
            CollectedFrame::unclipped(ComponentId(3), Rect::new(0., 35., 100., 30.)),
        ];
        state.result = Some(ContentReadingResult {
            version: state.version.clone(),
            anchor: ContentReadingAnchorUpdate::Preserved(ComponentId(2)),
            clamped: false,
            user_input_won: false,
        });
        reader
    }
    #[test]
    fn prepared_reading_advance_preserves_retained_anchor_before_clearing_result() {
        let mut reader = reader();
        let state = reader.reading.as_ref().unwrap();
        let original = format!("{:?}", state);
        let expected = state.version.clone();
        let plan =
            prepare_reading_advance(state, &reader.scroll, &expected, 2, state.items.clone())
                .unwrap();
        assert_eq!(format!("{:?}", reader.reading.as_ref().unwrap()), original);
        let state = reader.reading.as_mut().unwrap();
        let intent = state.intent.clone();
        let version = plan.commit(state);
        assert!(Rc::ptr_eq(&intent, &state.intent));
        assert_eq!(state.pending.as_ref().unwrap().item, ComponentId(2));
        assert_eq!(
            state.pending.as_ref().unwrap().fallback,
            [ComponentId(3), ComponentId(1)]
        );
        assert!(state.result.is_none());
        let next = prepare_reading_advance(state, &reader.scroll, &version, 3, state.items.clone())
            .unwrap();
        next.commit(state);
        assert_eq!(state.capture(&reader.scroll).unwrap().item, ComponentId(2));
    }
    #[test]
    fn prepared_reading_advance_retains_successor_fallback_and_rejects_stale_or_duplicate_input() {
        let mut reader = reader();
        let state = reader.reading.as_ref().unwrap();
        let expected = state.version.clone();
        let before = format!("{:?}", state);
        assert!(
            prepare_reading_advance(
                state,
                &reader.scroll,
                &expected,
                2,
                vec![ComponentId(1), ComponentId(1)]
            )
            .is_err()
        );
        assert_eq!(format!("{:?}", state), before);
        let plan = prepare_reading_advance(
            state,
            &reader.scroll,
            &expected,
            2,
            vec![ComponentId(1), ComponentId(3)],
        )
        .unwrap();
        let state = reader.reading.as_mut().unwrap();
        let returned = plan.commit(state);
        assert!(validate_reading_current(state, &expected).is_err());
        assert!(validate_reading_current(state, &returned).is_ok());
        let mut children = vec![
            Content::new(ComponentId(1), TextContent::new("a")),
            Content::new(ComponentId(3), TextContent::new("c")),
        ];
        children[0].frame = Rect::new(0., 0., 100., 10.);
        children[1].frame = Rect::new(0., 10., 100., 30.);
        let anchor = state.pending.take();
        state.restore(
            &mut reader.scroll,
            &children,
            Rect::new(0., 0., 100., 60.),
            anchor,
        );
        assert_eq!(
            state.result.as_ref().unwrap().anchor,
            ContentReadingAnchorUpdate::Fallback(Some(ComponentId(3)))
        );
    }
    #[test]
    fn prepared_reading_cost_charges_old_anchor_even_when_new_items_shrink() {
        let mut reader = reader();
        let state = reader.reading.as_mut().unwrap();
        let expected = state.version.clone();
        let empty_cost = reading_plan_cost(state, &expected, 0).unwrap();
        assert!(
            empty_cost.0 >= 5,
            "old frames still require anchor and fallback storage"
        );
        state.frames.clear();
        state.pending = Some(Anchor {
            item: ComponentId(1),
            within: 0.,
            screen_y: 0.,
            fallback: (2..1002).map(ComponentId).collect(),
            fallback_used: false,
            text_anchor: None,
        });
        let cost = reading_plan_cost(state, &expected, 0).unwrap();
        assert!(cost.0 >= 1001);
        assert!(cost.1 >= 1000 * std::mem::size_of::<ComponentId>());
        let before = format!("{:?}", state);
        assert!(reading_plan_cost(state, &expected, usize::MAX).is_none());
        assert_eq!(format!("{:?}", state), before);
    }

    struct WrapHost;
    impl ButtonTextRenderer for WrapHost {
        fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
            Some(self)
        }
        fn measure(&mut self, s: &str, r: proposal::TextRole, w: f32) -> Size {
            Size::new(
                (s.chars().count() as f32 * 8.0).min(w),
                r.style().line_height,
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
    impl crate::TextSurfaceTextRenderer for WrapHost {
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
    impl crate::TextSurfaceHost for WrapHost {
        fn shape_surface(
            &mut self,
            text: &str,
            role: proposal::TextRole,
            width: Option<f32>,
        ) -> Rc<tekes_ui_text::Paragraph> {
            use tekes_ui_text::{FontInfo, Line, Paragraph, ShapedGlyph, ShapedRun};
            let char_w = 8.0_f64;
            let max_cols = width
                .map(|w| ((f64::from(w) / char_w).floor() as usize).max(1))
                .unwrap_or(usize::MAX);
            let line_height = f64::from(role.style().line_height);
            let ascent = line_height * 0.8;
            let descent = line_height - ascent;
            let font_key = tekes_ui_scene::FontKey(1);
            let mut lines = Vec::new();
            let mut y = 0.0_f64;
            let mut utf16 = 0usize;
            let mut byte = 0usize;
            let mut max_w = 0.0_f64;

            for para in text.split_inclusive('\n') {
                let chars: Vec<char> = para.chars().collect();
                let mut idx = 0usize;
                while idx < chars.len() || chars.is_empty() {
                    let end = (idx + max_cols).min(chars.len());
                    let chunk: String = chars[idx..end].iter().collect();
                    let len_u16 = chunk.encode_utf16().count();
                    let end_u16 = utf16 + len_u16;
                    let end_byte = byte + chunk.len();
                    let mut glyphs = Vec::new();
                    let mut carets = Vec::new();
                    let mut x = 0.0;
                    let mut cur_u16 = utf16;
                    for ch in chunk.chars() {
                        carets.push((cur_u16, x));
                        if ch != '\n' {
                            glyphs.push(ShapedGlyph {
                                id: ch as u16,
                                x,
                                y: 0.0,
                                utf16_index: cur_u16,
                                cluster_utf16: cur_u16..cur_u16 + ch.len_utf16(),
                            });
                            x += char_w;
                        }
                        cur_u16 += ch.len_utf16();
                    }
                    carets.push((end_u16, x));
                    max_w = max_w.max(x);
                    let line_idx = lines.len();
                    lines.push(Line {
                        index: line_idx,
                        utf16: utf16..end_u16,
                        bytes: byte..end_byte,
                        ascent,
                        descent,
                        leading: 0.0,
                        height: line_height,
                        top: y,
                        baseline_y: y + ascent,
                        width: x,
                        width_trimmed: x,
                        runs: if glyphs.is_empty() {
                            Vec::new()
                        } else {
                            vec![ShapedRun {
                                font: font_key,
                                utf16: utf16..end_u16,
                                glyphs,
                            }]
                        },
                        carets,
                        graphemes: Vec::new(),
                        has_newline: end == chars.len() && chunk.ends_with('\n'),
                    });
                    y += line_height;
                    utf16 = end_u16;
                    byte = end_byte;
                    if end == chars.len() {
                        break;
                    }
                    idx = end;
                }
                if chars.is_empty() {
                    break;
                }
            }

            Rc::new(Paragraph {
                lines,
                height: y.max(line_height),
                width: max_w,
                default_line_height: line_height,
                fonts: vec![FontInfo {
                    key: font_key,
                    post_script_name: "TestFont".into(),
                    size: f64::from(role.style().size),
                    is_color: false,
                }],
                utf16_len: text.encode_utf16().count(),
            })
        }
    }

    fn run_rich_text_reflow_case(with_clipped_text: bool) -> (usize, usize, usize) {
        #[derive(Debug)]
        struct Blank;
        impl Component for Blank {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(a.width, 120.))
            }
        }

        let body: String = (1..=650)
            .map(|n| format!("Transcript overflow verification line {n:03} "))
            .collect();
        let doc = RichDocument::from_markdown(&body);
        let rich = RichContent::new("turn-1", 1, doc).unwrap();
        let scroll_id = ComponentId(10);
        let item_id = ComponentId(20);
        let rich_id = ComponentId(30);
        let mut turn = Vec::new();
        if with_clipped_text {
            let clipped_doc = RichDocument::from_markdown(&"hidden line\n\n".repeat(650));
            let clipped_rich = RichContent::new("clipped", 1, clipped_doc).unwrap();
            let spacer = Content::new(ComponentId(80), Blank);
            let nested_stack = Content::new(
                ComponentId(81),
                StackContent::vertical(
                    0.0,
                    vec![spacer, Content::new(ComponentId(82), clipped_rich)],
                ),
            );
            let nested_scroll = ScrollContent::new(ScrollArea::default(), nested_stack)
                .with_viewport_height(Some(60.));
            turn.push(Content::new(ComponentId(83), nested_scroll));
        }
        turn.push(Content::new(rich_id, rich));
        let turn_content = Content::new(item_id, StackContent::vertical(0.0, turn));
        let scroll = ScrollContent::new(ScrollArea::default(), turn_content)
            .scrollbar(true)
            .content_insets(crate::Insets::new(16.0, 20.0, 16.0, 20.0));
        let mut host = ContentHost::new(Content::new(scroll_id, scroll)).unwrap();
        let _ = host
            .set_scroll_reading_document(scroll_id, "thread:main", 1, vec![item_id], |_| {})
            .unwrap();

        let mut text = WrapHost;
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let wide_area = Rect::new(0.0, 0.0, 645.0, 778.0);
        host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
            .unwrap();

        let resp = host.event(&ContentEvent::Scroll {
            position: Point::new(300.0, 300.0),
            delta: Point::new(0.0, 3360.0),
            precise: true,
            begin: true,
            end: true,
            momentum: false,
            time: 1.0,
        });
        assert!(resp.consumed);
        host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
            .unwrap();

        if with_clipped_text {
            let parent = host.get(ComponentId(83)).unwrap().frame();
            let hidden = host
                .get(ComponentId(82))
                .unwrap()
                .component::<RichContent>()
                .unwrap()
                .text_surface()
                .unwrap()
                .inner();
            assert!(parent.intersection(&hidden).is_none());
            assert!(wide_area.intersection(&hidden).is_some());
        }

        let top_fragment_at = |h: &ContentHost| -> Option<usize> {
            let sc = h.get(scroll_id)?.component::<ScrollContent>()?;
            let view_top = sc.viewport.min_y();
            let rich = h.get(rich_id)?.component::<RichContent>()?;
            let surface = rich.text_surface()?;
            let p = surface.paragraph.as_ref()?;
            let local_y =
                (view_top - surface.inner.min_y() + surface.scroll.visual_offset().y).max(0.0);
            let line = p
                .lines
                .iter()
                .rev()
                .find(|l| l.top as f32 <= local_y)
                .or_else(|| p.lines.first())?;
            let snippet = &surface.input.text[line.bytes.clone()];
            snippet
                .split("line ")
                .nth(1)
                .and_then(|rest| rest.get(0..3))
                .and_then(|digits| digits.parse::<usize>().ok())
        };

        let before_ref = top_fragment_at(&host).expect("wide focus fragment");
        let narrow_area = Rect::new(0.0, 0.0, 396.0, 778.0);
        host.render(
            &mut Scene::new(),
            &mut text,
            narrow_area,
            narrow_area,
            palette,
        )
        .unwrap();
        let narrow_ref = top_fragment_at(&host).expect("narrow others fragment");
        host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
            .unwrap();
        let returned_ref = top_fragment_at(&host).expect("returned wide fragment");
        (before_ref, narrow_ref, returned_ref)
    }

    #[test]
    fn scroll_reading_preserves_mid_document_rich_text_anchor_across_narrow_reflow() {
        let (before_ref, narrow_ref, returned_ref) = run_rich_text_reflow_case(false);
        assert!(
            before_ref.abs_diff(narrow_ref) <= 2,
            "narrowing jumped away from reading paragraph: before={before_ref} narrow={narrow_ref} returned={returned_ref}"
        );
        assert_eq!(returned_ref, before_ref);
    }

    #[test]
    fn scroll_reading_ignores_clipped_nested_rich_text_and_anchors_visible_body() {
        let (before_ref, narrow_ref, returned_ref) = run_rich_text_reflow_case(true);
        assert!(
            before_ref.abs_diff(narrow_ref) <= 2,
            "clipped nested rich text stole reading anchor: before={before_ref} narrow={narrow_ref} returned={returned_ref}"
        );
        assert_eq!(returned_ref, before_ref);
    }

    #[test]
    fn scroll_reading_falls_back_to_item_anchor_when_only_nested_text_is_clipped() {
        #[derive(Debug)]
        struct Spacer(f32);
        impl Component for Spacer {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(a.width, self.0))
            }
        }
        let clipped_doc = RichDocument::from_markdown(&"hidden\n\n".repeat(40));
        let clipped_rich = RichContent::new("clipped-only", 1, clipped_doc).unwrap();
        let nested_stack = Content::new(
            ComponentId(91),
            StackContent::vertical(
                0.0,
                vec![
                    Content::new(ComponentId(92), Spacer(120.)),
                    Content::new(ComponentId(93), clipped_rich),
                ],
            ),
        );
        let nested_scroll =
            ScrollContent::new(ScrollArea::default(), nested_stack).with_viewport_height(Some(60.));
        let item = Content::new(
            ComponentId(94),
            StackContent::vertical(
                0.0,
                vec![
                    Content::new(ComponentId(95), nested_scroll),
                    Content::new(ComponentId(96), Spacer(200.)),
                ],
            ),
        );
        let scroll = ScrollContent::new(ScrollArea::default(), item);
        let mut host = ContentHost::new(Content::new(ComponentId(90), scroll)).unwrap();
        let _ = host
            .set_scroll_reading_document(
                ComponentId(90),
                "fallback-only",
                1,
                vec![ComponentId(94)],
                |_| {},
            )
            .unwrap();
        let area = Rect::new(0., 0., 300., 180.);
        let mut text = WrapHost;
        host.render(
            &mut Scene::new(),
            &mut text,
            area,
            area,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        let sc = host
            .get(ComponentId(90))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        let reading = sc.reading.as_ref().unwrap();
        let anchor = reading
            .capture_with_children(&sc.scroll, Some(&sc.children))
            .expect("item fallback anchor");
        assert_eq!(anchor.item, ComponentId(94));
        assert!(
            anchor.text_anchor.is_none(),
            "completely clipped nested TextSurface must not become text_anchor"
        );
    }

    #[test]
    fn reading_layout_collect_items_scales_linearly_across_flat_tree() {
        use std::cell::Cell;
        #[derive(Debug)]
        struct LeafCounter(std::rc::Rc<Cell<usize>>);
        impl Component for LeafCounter {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn children(&self) -> &[Content] {
                self.0.set(self.0.get() + 1);
                &[]
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(a.width, 24.0))
            }
        }
        struct PlainText;
        impl ButtonTextRenderer for PlainText {
            fn measure(&mut self, _: &str, _: proposal::TextRole, _: f32) -> Size {
                Size::new(8.0, 20.0)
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
        let measure_count = |n: usize| -> usize {
            let calls = std::rc::Rc::new(Cell::new(0));
            let ids: Vec<ComponentId> = (10..10 + n as u64).map(ComponentId).collect();
            let items = ids
                .iter()
                .map(|&id| Content::new(id, LeafCounter(calls.clone())))
                .collect();
            let body = Content::new(ComponentId(2), StackContent::vertical(0., items));
            let mut scroll = ScrollContent::new(ScrollArea::default(), body);
            scroll
                .initialize_reading_document("linear", 1, ids)
                .unwrap();
            let mut host = ContentHost::new(Content::new(ComponentId(1), scroll)).unwrap();
            let area = Rect::new(0., 0., 240., 160.);
            let theme: tekes_ui_tokens::Palette = tekes_ui_tokens::Theme::LIGHT.into();
            host.render(&mut Scene::new(), &mut PlainText, area, area, theme)
                .unwrap();
            let before = calls.get();
            host.event(&ContentEvent::Scroll {
                position: Point::new(100., 70.),
                delta: Point::new(0., 42.),
                precise: true,
                begin: true,
                end: true,
                momentum: false,
                time: 1.0,
            });
            host.render(&mut Scene::new(), &mut PlainText, area, area, theme)
                .unwrap();
            calls.get() - before
        };
        let c200 = measure_count(200);
        let c400 = measure_count(400);
        assert!(
            c400 <= c200 * 2 + 200,
            "expected near-linear scaling across 2x items: N=200 -> {c200}, N=400 -> {c400}"
        );
    }

    #[test]
    fn reflow_does_not_follow_text_anchor_clipped_by_narrow_nested_viewport() {
        let body: String = (1..=650)
            .map(|n| format!("Transcript overflow verification line {n:03} "))
            .collect();
        let doc = RichDocument::from_markdown(&body);
        let rich = RichContent::new("turn-1", 1, doc).unwrap();
        let clipped_doc = RichDocument::from_markdown(&"hidden line\n\n".repeat(650));
        let clipped_rich = RichContent::new("clipped", 1, clipped_doc).unwrap();

        #[derive(Debug)]
        struct ReflowSpacer;
        impl Component for ReflowSpacer {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(
                    a.width,
                    if a.width > 500. { 120. } else { 360. },
                ))
            }
        }

        let scroll_id = ComponentId(10);
        let item_id = ComponentId(20);
        let nested_stack = Content::new(
            ComponentId(81),
            StackContent::vertical(
                0.0,
                vec![
                    Content::new(ComponentId(80), ReflowSpacer),
                    Content::new(ComponentId(82), clipped_rich),
                ],
            ),
        );
        let nested_scroll = ScrollContent::new(ScrollArea::default(), nested_stack)
            .with_viewport_height(Some(200.));
        let turn_content = Content::new(
            item_id,
            StackContent::vertical(
                0.0,
                vec![
                    Content::new(ComponentId(83), nested_scroll),
                    Content::new(ComponentId(30), rich),
                ],
            ),
        );
        let scroll = ScrollContent::new(ScrollArea::default(), turn_content)
            .scrollbar(true)
            .content_insets(crate::Insets::new(16.0, 20.0, 16.0, 20.0));
        let mut host = ContentHost::new(Content::new(scroll_id, scroll)).unwrap();
        let _ = host
            .set_scroll_reading_document(scroll_id, "thread:main", 1, vec![item_id], |_| {})
            .unwrap();

        let mut text = WrapHost;
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let wide_area = Rect::new(0.0, 0.0, 645.0, 778.0);
        host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
            .unwrap();
        assert_eq!(
            host.get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .offset()
                .y,
            0.0
        );

        host.get_mut(ComponentId(83))
            .unwrap()
            .component_mut::<ScrollContent>()
            .unwrap()
            .set_viewport_height(Some(60.));
        let narrow_area = Rect::new(0.0, 0.0, 396.0, 778.0);
        host.render(
            &mut Scene::new(),
            &mut text,
            narrow_area,
            narrow_area,
            palette,
        )
        .unwrap();
        assert_eq!(
            host.get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .offset()
                .y,
            0.0,
            "first narrow render must not chase newly-clipped nested text"
        );
        host.render(
            &mut Scene::new(),
            &mut text,
            narrow_area,
            narrow_area,
            palette,
        )
        .unwrap();
        assert_eq!(
            host.get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .offset()
                .y,
            0.0
        );
    }

    #[test]
    fn reflow_does_not_follow_nested_registered_item_clipped_by_ancestor_viewport() {
        #[derive(Debug)]
        struct ReflowSpacer;
        impl Component for ReflowSpacer {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(
                    a.width,
                    if a.width > 500. { 120. } else { 360. },
                ))
            }
        }

        let body: String = (1..=650)
            .map(|n| format!("Transcript overflow verification line {n:03} "))
            .collect();
        let clipped_raw = "hidden line\n\n".repeat(650);
        let wide_area = Rect::new(0.0, 0.0, 645.0, 778.0);
        let narrow_area = Rect::new(0.0, 0.0, 396.0, 778.0);
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);

        let build_host = |registered: ComponentId| {
            let doc = RichDocument::from_markdown(&body);
            let rich = RichContent::new("turn-1", 1, doc).unwrap();
            let clipped_doc = RichDocument::from_markdown(&clipped_raw);
            let clipped_rich = RichContent::new("clipped", 1, clipped_doc).unwrap();
            let scroll_id = ComponentId(10);
            let item_id = ComponentId(20);
            let nested_stack = Content::new(
                ComponentId(81),
                StackContent::vertical(
                    0.0,
                    vec![
                        Content::new(ComponentId(80), ReflowSpacer),
                        Content::new(ComponentId(82), clipped_rich),
                    ],
                ),
            );
            let nested_scroll = ScrollContent::new(ScrollArea::default(), nested_stack)
                .with_viewport_height(Some(200.));
            let turn_content = Content::new(
                item_id,
                StackContent::vertical(
                    0.0,
                    vec![
                        Content::new(ComponentId(83), nested_scroll),
                        Content::new(ComponentId(30), rich),
                    ],
                ),
            );
            let scroll = ScrollContent::new(ScrollArea::default(), turn_content)
                .scrollbar(true)
                .content_insets(crate::Insets::new(16.0, 20.0, 16.0, 20.0));
            let mut host = ContentHost::new(Content::new(scroll_id, scroll)).unwrap();
            let _ = host
                .set_scroll_reading_document(scroll_id, "thread:main", 1, vec![registered], |_| {})
                .unwrap();
            (host, scroll_id)
        };

        for registered in [ComponentId(20), ComponentId(81)] {
            let (mut host, scroll_id) = build_host(registered);
            let mut text = WrapHost;
            host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
                .unwrap();
            let nested = host.get(ComponentId(83)).unwrap().frame();
            let inner = host
                .get(ComponentId(82))
                .unwrap()
                .component::<RichContent>()
                .unwrap()
                .text_surface()
                .unwrap()
                .inner();
            assert!(nested.intersection(&inner).is_some());
            assert_eq!(
                host.get(scroll_id)
                    .unwrap()
                    .component::<ScrollContent>()
                    .unwrap()
                    .offset()
                    .y,
                0.0
            );

            host.get_mut(ComponentId(83))
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap()
                .set_viewport_height(Some(60.));
            host.render(
                &mut Scene::new(),
                &mut text,
                narrow_area,
                narrow_area,
                palette,
            )
            .unwrap();
            let nested = host.get(ComponentId(83)).unwrap().frame();
            let inner = host
                .get(ComponentId(82))
                .unwrap()
                .component::<RichContent>()
                .unwrap()
                .text_surface()
                .unwrap()
                .inner();
            assert!(nested.intersection(&inner).is_none());
            assert_eq!(
                host.get(scroll_id)
                    .unwrap()
                    .component::<ScrollContent>()
                    .unwrap()
                    .offset()
                    .y,
                0.0,
                "first narrow layout must stay 0 when registered={registered:?}"
            );
            host.render(
                &mut Scene::new(),
                &mut text,
                narrow_area,
                narrow_area,
                palette,
            )
            .unwrap();
            assert_eq!(
                host.get(scroll_id)
                    .unwrap()
                    .component::<ScrollContent>()
                    .unwrap()
                    .offset()
                    .y,
                0.0,
                "second narrow layout must stay 0 when registered={registered:?}"
            );
        }

        // Same-turn wheel input coalesced with narrow reflow preserves user scroll.
        for wheel_delta in [50.0_f32, 250.0_f32] {
            let (mut host, scroll_id) = build_host(ComponentId(81));
            let mut text = WrapHost;
            host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
                .unwrap();
            let resp = host.event(&ContentEvent::Scroll {
                position: Point::new(50.0, 400.0),
                delta: Point::new(0.0, wheel_delta),
                precise: true,
                begin: true,
                end: true,
                momentum: false,
                time: 1.0,
            });
            assert!(resp.consumed);
            host.get_mut(ComponentId(83))
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap()
                .set_viewport_height(Some(60.));
            host.render(
                &mut Scene::new(),
                &mut text,
                narrow_area,
                narrow_area,
                palette,
            )
            .unwrap();
            let sc = host
                .get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap();
            assert_eq!(sc.offset().y, wheel_delta);
            assert!(sc.reading_result().unwrap().user_input_won);
            host.render(
                &mut Scene::new(),
                &mut text,
                narrow_area,
                narrow_area,
                palette,
            )
            .unwrap();
            assert_eq!(
                host.get(scroll_id)
                    .unwrap()
                    .component::<ScrollContent>()
                    .unwrap()
                    .offset()
                    .y,
                wheel_delta
            );
        }
    }

    #[test]
    fn scroll_reading_narrow_top_line_keeps_utf16_anchor_15375_and_coalesced_wheel() {
        #[derive(Debug)]
        struct FixedSpacer(f32);
        impl Component for FixedSpacer {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(a.width, self.0))
            }
        }

        let body: String = (1..=650)
            .map(|n| format!("Transcript overflow verification line {n:03} "))
            .collect();
        let clipped_raw = "hidden line\n\n".repeat(650);
        let wide_area = Rect::new(0.0, 0.0, 645.0, 778.0);
        let narrow_area = Rect::new(0.0, 0.0, 396.0, 778.0);
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let scroll_id = ComponentId(10);
        let item_id = ComponentId(20);
        let rich_id = ComponentId(30);

        let build_host = || {
            let doc = RichDocument::from_markdown(&body);
            let rich = RichContent::new("turn-1", 1, doc).unwrap();
            let clipped_doc = RichDocument::from_markdown(&clipped_raw);
            let clipped_rich = RichContent::new("clipped", 1, clipped_doc).unwrap();
            let nested_stack = Content::new(
                ComponentId(81),
                StackContent::vertical(
                    0.0,
                    vec![
                        Content::new(ComponentId(80), FixedSpacer(120.)),
                        Content::new(ComponentId(82), clipped_rich),
                    ],
                ),
            );
            let nested_scroll = ScrollContent::new(ScrollArea::default(), nested_stack)
                .with_viewport_height(Some(60.));
            let turn_content = Content::new(
                item_id,
                StackContent::vertical(
                    0.0,
                    vec![
                        Content::new(ComponentId(83), nested_scroll),
                        Content::new(rich_id, rich),
                    ],
                ),
            );
            let scroll = ScrollContent::new(ScrollArea::default(), turn_content)
                .scrollbar(true)
                .content_insets(crate::Insets::new(16.0, 20.0, 16.0, 20.0));
            let mut host = ContentHost::new(Content::new(scroll_id, scroll)).unwrap();
            let _ = host
                .set_scroll_reading_document(scroll_id, "thread:main", 1, vec![item_id], |_| {})
                .unwrap();
            host
        };

        let top_utf16_range = |h: &ContentHost| -> std::ops::Range<usize> {
            let sc = h
                .get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap();
            let view_top = sc.viewport.min_y();
            let surface = h
                .get(rich_id)
                .unwrap()
                .component::<RichContent>()
                .unwrap()
                .text_surface()
                .unwrap();
            let p = surface.paragraph.as_ref().unwrap();
            let local_y =
                (view_top - surface.inner.min_y() + surface.scroll.visual_offset().y).max(0.0);
            p.lines
                .iter()
                .rev()
                .find(|l| l.top as f32 <= local_y)
                .or_else(|| p.lines.first())
                .unwrap()
                .utf16
                .clone()
        };

        for coalesced in [false, true] {
            let mut host = build_host();
            let mut text = WrapHost;
            host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
                .unwrap();
            let resp = host.event(&ContentEvent::Scroll {
                position: Point::new(300.0, 300.0),
                delta: Point::new(0.0, 3360.0),
                precise: true,
                begin: true,
                end: true,
                momentum: false,
                time: 1.0,
            });
            assert!(resp.consumed);
            if !coalesced {
                host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
                    .unwrap();
                let before_range = top_utf16_range(&host);
                assert_eq!(before_range.start, 15375);
            }
            host.render(
                &mut Scene::new(),
                &mut text,
                narrow_area,
                narrow_area,
                palette,
            )
            .unwrap();
            let narrow_range = top_utf16_range(&host);
            assert!(
                narrow_range.contains(&15375),
                "narrow top line {narrow_range:?} must contain UTF-16 anchor 15375 (coalesced={coalesced})"
            );
            let sc = host
                .get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap();
            assert_eq!(sc.reading_result().unwrap().user_input_won, coalesced);
            host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
                .unwrap();
            let returned_range = top_utf16_range(&host);
            assert_eq!(returned_range.start, 15375);
        }
    }

    #[test]
    fn reading_disjoint_fallback_lookup_scales_linearly_and_preserves_order_and_mount() {
        #[derive(Debug)]
        struct BoxItem;
        impl Component for BoxItem {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(a.width, 24.0))
            }
        }
        struct PlainText;
        impl ButtonTextRenderer for PlainText {
            fn measure(&mut self, _: &str, _: proposal::TextRole, _: f32) -> Size {
                Size::new(8.0, 20.0)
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

        let theme: tekes_ui_tokens::Palette = tekes_ui_tokens::Theme::LIGHT.into();
        let viewport = Rect::new(0., 0., 240., 160.);

        for count in [500_usize, 1000, 2000, 4000] {
            for disjoint in [false, true] {
                let old: Vec<_> = (10..10 + count as u64).map(ComponentId).collect();
                let new: Vec<_> = (10 + count as u64..10 + count as u64 * 2)
                    .map(ComponentId)
                    .collect();
                let items = old
                    .iter()
                    .chain(&new)
                    .map(|&id| Content::new(id, BoxItem))
                    .collect();
                let id = ComponentId(1);
                let body = Content::new(ComponentId(2), StackContent::vertical(0., items));
                let mut host = ContentHost::new(Content::new(
                    id,
                    ScrollContent::new(ScrollArea::default(), body),
                ))
                .unwrap();
                let (v, ()) = host
                    .set_scroll_reading_document(id, "audit", 1, old.clone(), |_| {})
                    .unwrap();
                host.render(&mut Scene::new(), &mut PlainText, viewport, viewport, theme)
                    .unwrap();
                let ids = if disjoint { new.clone() } else { old.clone() };
                host.update_scroll_reading_document(id, &v, 2, ids, |_| {})
                    .unwrap();
                reset_reading_fallback_telemetry();
                host.render(&mut Scene::new(), &mut PlainText, viewport, viewport, theme)
                    .unwrap();
                let stats = reading_fallback_telemetry();
                println!(
                    "PROBE451_COUNTS N={count} disjoint={disjoint} original_checks={} index_inserts={} fallback_probes={} total={}",
                    stats.original_checks,
                    stats.index_inserts,
                    stats.fallback_probes,
                    stats.original_checks + stats.index_inserts + stats.fallback_probes,
                );
                if disjoint {
                    assert_eq!(stats.original_checks, count);
                    assert_eq!(stats.index_inserts, count);
                    assert_eq!(stats.fallback_probes, count - 1);
                    assert_eq!(
                        host.get(id)
                            .unwrap()
                            .component::<ScrollContent>()
                            .unwrap()
                            .reading_result()
                            .unwrap()
                            .anchor,
                        ContentReadingAnchorUpdate::Fallback(Some(new[0]))
                    );
                } else {
                    assert_eq!(stats.original_checks, 1);
                    assert_eq!(stats.index_inserts, 0);
                    assert_eq!(stats.fallback_probes, 0);
                    assert_eq!(
                        host.get(id)
                            .unwrap()
                            .component::<ScrollContent>()
                            .unwrap()
                            .reading_result()
                            .unwrap()
                            .anchor,
                        ContentReadingAnchorUpdate::Preserved(old[0])
                    );
                }
            }
        }

        // Verify successor priority -> predecessor fallback -> empty -> mount identity.
        let tiny_vp = Rect::new(0., 0., 240., 24.);
        let ids: Vec<_> = (10..15).map(ComponentId).collect();
        let make_tree = || {
            Content::new(
                ComponentId(2),
                StackContent::vertical(0., ids.iter().map(|&i| Content::new(i, BoxItem)).collect()),
            )
        };
        let mut host = ContentHost::new(Content::new(
            ComponentId(1),
            ScrollContent::new(ScrollArea::default(), make_tree()),
        ))
        .unwrap();
        let (v, ()) = host
            .set_scroll_reading_document(ComponentId(1), "order", 1, ids.clone(), |_| {})
            .unwrap();
        host.render(&mut Scene::new(), &mut PlainText, tiny_vp, tiny_vp, theme)
            .unwrap();
        // Scroll so item 11 (y=24..48) is visible anchor, then remove 11 to test
        // successor (12) winning over predecessor (10), then predecessor (10).
        host.event(&ContentEvent::Scroll {
            position: Point::new(100., 12.),
            delta: Point::new(0., 30.),
            precise: true,
            begin: true,
            end: true,
            momentum: false,
            time: 1.0,
        });
        host.render(&mut Scene::new(), &mut PlainText, tiny_vp, tiny_vp, theme)
            .unwrap();
        let (v, ()) = host
            .update_scroll_reading_document(
                ComponentId(1),
                &v,
                2,
                vec![
                    ComponentId(10),
                    ComponentId(12),
                    ComponentId(13),
                    ComponentId(14),
                ],
                |_| {},
            )
            .unwrap();
        host.render(&mut Scene::new(), &mut PlainText, tiny_vp, tiny_vp, theme)
            .unwrap();
        assert_eq!(
            host.get(ComponentId(1))
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .reading_result()
                .unwrap()
                .anchor,
            ContentReadingAnchorUpdate::Fallback(Some(ComponentId(12)))
        );
        // Remove 12, 13, 14 as well: predecessor 10 wins.
        let (v, ()) = host
            .update_scroll_reading_document(ComponentId(1), &v, 3, vec![ComponentId(10)], |_| {})
            .unwrap();
        host.render(&mut Scene::new(), &mut PlainText, tiny_vp, tiny_vp, theme)
            .unwrap();
        assert_eq!(
            host.get(ComponentId(1))
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .reading_result()
                .unwrap()
                .anchor,
            ContentReadingAnchorUpdate::Fallback(Some(ComponentId(10)))
        );
        // Empty collection -> Fallback(None).
        let _ = host
            .update_scroll_reading_document(ComponentId(1), &v, 4, vec![], |_| {})
            .unwrap();
        host.render(&mut Scene::new(), &mut PlainText, tiny_vp, tiny_vp, theme)
            .unwrap();
        assert_eq!(
            host.get(ComponentId(1))
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .reading_result()
                .unwrap()
                .anchor,
            ContentReadingAnchorUpdate::Fallback(None)
        );
    }

    #[test]
    fn capture_skips_ancestor_clipped_reading_item_and_anchors_visible_body_in_both_orders() {
        #[derive(Debug)]
        struct ReflowSpacer(bool);
        impl Component for ReflowSpacer {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(
                    a.width,
                    if !self.0 {
                        100.
                    } else if a.width > 500. {
                        120.
                    } else {
                        360.
                    },
                ))
            }
        }

        let body: String = (1..=650)
            .map(|n| format!("Transcript overflow verification line {n:03} "))
            .collect();
        let clipped_raw = "hidden line\n\n".repeat(650);
        let wide_area = Rect::new(0.0, 0.0, 645.0, 778.0);
        let narrow_area = Rect::new(0.0, 0.0, 396.0, 778.0);
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let scroll_id = ComponentId(10);
        let item_id = ComponentId(20);
        let rich_id = ComponentId(30);
        let hidden_id = ComponentId(82);

        for (declared, expected_anchor) in [
            (
                vec![item_id],
                ContentReadingAnchorUpdate::Preserved(item_id),
            ),
            (
                vec![hidden_id, rich_id],
                ContentReadingAnchorUpdate::Preserved(rich_id),
            ),
            (
                vec![rich_id, hidden_id],
                ContentReadingAnchorUpdate::Preserved(rich_id),
            ),
        ] {
            let doc = RichDocument::from_markdown(&body);
            let rich = RichContent::new("turn-1", 1, doc).unwrap();
            let clipped_doc = RichDocument::from_markdown(&clipped_raw);
            let clipped_rich = RichContent::new("clipped", 1, clipped_doc).unwrap();
            let nested_stack = Content::new(
                ComponentId(81),
                StackContent::vertical(
                    0.0,
                    vec![
                        Content::new(ComponentId(80), ReflowSpacer(true)),
                        Content::new(hidden_id, clipped_rich),
                    ],
                ),
            );
            let nested_scroll = ScrollContent::new(ScrollArea::default(), nested_stack)
                .with_viewport_height(Some(60.));
            let turn_content = Content::new(
                item_id,
                StackContent::vertical(
                    0.0,
                    vec![
                        Content::new(ComponentId(83), nested_scroll),
                        Content::new(ComponentId(90), ReflowSpacer(false)),
                        Content::new(rich_id, rich),
                    ],
                ),
            );
            let scroll = ScrollContent::new(ScrollArea::default(), turn_content)
                .scrollbar(true)
                .content_insets(crate::Insets::new(16.0, 20.0, 16.0, 20.0));
            let mut host = ContentHost::new(Content::new(scroll_id, scroll)).unwrap();
            let _ = host
                .set_scroll_reading_document(scroll_id, "thread:main", 1, declared.clone(), |_| {})
                .unwrap();
            let mut text = WrapHost;
            host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
                .unwrap();

            let resp = host.event(&ContentEvent::Scroll {
                position: Point::new(300.0, 300.0),
                delta: Point::new(0.0, 3360.0),
                precise: true,
                begin: true,
                end: true,
                momentum: false,
                time: 1.0,
            });
            assert!(resp.consumed);
            host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
                .unwrap();

            let top_utf16_and_line = |h: &ContentHost| {
                let sc = h
                    .get(scroll_id)
                    .unwrap()
                    .component::<ScrollContent>()
                    .unwrap();
                let view_top = sc.viewport.min_y();
                let rich = h.get(rich_id).unwrap().component::<RichContent>().unwrap();
                let surface = rich.text_surface().unwrap();
                let p = surface.paragraph.as_ref().unwrap();
                let local_y =
                    (view_top - surface.inner.min_y() + surface.scroll.visual_offset().y).max(0.0);
                let line = p
                    .lines
                    .iter()
                    .rev()
                    .find(|l| l.top as f32 <= local_y)
                    .or_else(|| p.lines.first())
                    .unwrap();
                let tag: usize = surface.input.text[line.bytes.clone()]
                    .split("line ")
                    .nth(1)
                    .and_then(|s| s.get(0..3))
                    .and_then(|s| s.parse().ok())
                    .unwrap();
                (tag, line.utf16.clone())
            };

            let (before_tag, before_u16) = top_utf16_and_line(&host);
            assert_eq!(before_tag, 356);
            assert_eq!(before_u16.start, 14925);

            host.render(
                &mut Scene::new(),
                &mut text,
                narrow_area,
                narrow_area,
                palette,
            )
            .unwrap();
            let sc_narrow = host
                .get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap();
            assert_eq!(
                sc_narrow.reading_result().unwrap().anchor,
                expected_anchor,
                "wrong anchor chosen for declared={declared:?}"
            );
            let (narrow_tag, narrow_u16) = top_utf16_and_line(&host);
            assert_eq!(
                narrow_tag, 356,
                "narrow line jumped for declared={declared:?}"
            );
            assert!(
                narrow_u16.contains(&14925),
                "narrow range {narrow_u16:?} lost UTF-16 anchor 14925 for declared={declared:?}"
            );

            host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
                .unwrap();
            let (ret_tag, ret_u16) = top_utf16_and_line(&host);
            assert_eq!(ret_tag, 356);
            assert_eq!(ret_u16.start, 14925);
        }
    }

    #[test]
    fn capture_keeps_pixel_offset_fallback_for_visible_item_without_eligible_text() {
        #[derive(Debug)]
        struct BoxHeader(f32, f32);
        impl Component for BoxHeader {
            fn has_stable_hooks(&self) -> bool {
                true
            }
            fn supports_prepared_lifecycle(&self) -> bool {
                true
            }
            fn measure(
                &mut self,
                _: &mut dyn ButtonTextRenderer,
                a: Size,
            ) -> crate::layout::MeasuredChild {
                crate::layout::MeasuredChild::new(Size::new(
                    a.width,
                    if a.width > 500. { self.0 } else { self.1 },
                ))
            }
        }

        let wide_area = Rect::new(0.0, 0.0, 645.0, 200.0);
        let narrow_area = Rect::new(0.0, 0.0, 396.0, 200.0);
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);

        let top_box_id = ComponentId(201);
        let lower_text_id = ComponentId(202);
        let doc = RichDocument::from_markdown(&"Visible lower line.\n\n".repeat(40));
        let rich = RichContent::new("lower", 1, doc).unwrap();
        let stack = Content::new(
            ComponentId(200),
            StackContent::vertical(
                0.0,
                vec![
                    Content::new(top_box_id, BoxHeader(120., 300.)),
                    Content::new(lower_text_id, rich),
                ],
            ),
        );
        let mut host = ContentHost::new(Content::new(
            ComponentId(10),
            ScrollContent::new(ScrollArea::default(), stack),
        ))
        .unwrap();
        let _ = host
            .set_scroll_reading_document(
                ComponentId(10),
                "fallback-visible-non-text",
                1,
                vec![lower_text_id, top_box_id],
                |_| {},
            )
            .unwrap();
        let mut text = WrapHost;
        host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
            .unwrap();
        let resp = host.event(&ContentEvent::Scroll {
            position: Point::new(100., 100.),
            delta: Point::new(0., 40.),
            precise: true,
            begin: true,
            end: true,
            momentum: false,
            time: 1.0,
        });
        assert!(resp.consumed);
        host.render(&mut Scene::new(), &mut text, wide_area, wide_area, palette)
            .unwrap();
        // Narrowing keeps top_box_id pinned at 40 pt offset without jumping to lower_text_id.
        host.render(
            &mut Scene::new(),
            &mut text,
            narrow_area,
            narrow_area,
            palette,
        )
        .unwrap();
        let sc = host
            .get(ComponentId(10))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        assert_eq!(
            sc.reading_result().unwrap().anchor,
            ContentReadingAnchorUpdate::Preserved(top_box_id)
        );
        assert_eq!(sc.offset().y, 40.0);
    }

    #[test]
    fn p13_paged_output_primitives_hold_origin_slack_align_line_and_yield_to_manual_scroll() {
        let area = Rect::new(0.0, 0.0, 420.0, 300.0);
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let rich_id = ComponentId(301);
        let body = (0..40)
            .map(|i| format!("Line {i} content"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let doc = RichDocument::from_markdown(&body);
        let rich = RichContent::new("paged-doc", 1, doc).unwrap();
        let mut host = ContentHost::new(Content::new(
            ComponentId(300),
            ScrollContent::new(ScrollArea::default(), Content::new(rich_id, rich))
                .content_insets(crate::layout::Insets::new(12.0, 12.0, 40.0, 12.0)),
        ))
        .unwrap();
        let _ = host
            .set_scroll_reading_document(ComponentId(300), "paged-1", 1, vec![rich_id], |_| {})
            .unwrap();
        let mut text = WrapHost;
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();

        let scroll = host
            .get_mut(ComponentId(300))
            .unwrap()
            .component_mut::<ScrollContent>()
            .unwrap();
        assert!(scroll.follow_latest());
        assert!(scroll.set_dynamic_bottom_inset(116.0));
        assert!(scroll.set_trailing_slack(200.0));
        assert!((scroll.trailing_slack() - 200.0).abs() < 0.01);
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();

        let m = host
            .get(ComponentId(300))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        assert!((m.top_inset - 12.0).abs() < 0.01);
        assert!((m.bottom_inset - 116.0).abs() < 0.01);
        assert!((m.trailing_slack - 200.0).abs() < 0.01);
        assert!(m.following);

        let pinned = (m.limit_y - 120.0).max(0.0);
        assert!(
            host.get_mut(ComponentId(300))
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap()
                .set_reading_page_origin(Some(pinned))
        );
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let m2 = host
            .get(ComponentId(300))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        assert!(
            (m2.scroll_y - pinned).abs() < 0.5,
            "scroll_y {} must hold pinned {pinned}",
            m2.scroll_y
        );

        let aligned = host
            .get(ComponentId(300))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .aligned_line_top_for_doc_y(107.0, 20.0);
        assert!(
            aligned.is_some(),
            "expected line-aligned top for doc y 107.0"
        );

        let _ = host.event(&ContentEvent::Scroll {
            position: Point::new(100.0, 100.0),
            delta: Point::new(0.0, -30.0),
            precise: true,
            begin: true,
            end: true,
            momentum: false,
            time: 2.0,
        });
        let scroll = host
            .get(ComponentId(300))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        assert!(!scroll.is_following_latest());
        assert_eq!(scroll.reading_page_origin(), None);
        assert_eq!(scroll.trailing_slack(), 0.0);

        let scroll_mut = host
            .get_mut(ComponentId(300))
            .unwrap()
            .component_mut::<ScrollContent>()
            .unwrap();
        let _ = scroll_mut.scroll_to(0.0, m.limit_y);
        assert!(!scroll_mut.set_trailing_slack(0.0));
        let m3 = scroll_mut.reading_viewport_metrics().unwrap();
        assert_eq!(m3.trailing_slack, 0.0);
        assert!(m3.scroll_y <= (m3.base_document_height - m3.viewport_height).max(0.0) + 0.5);
    }

    #[test]
    fn paged_origin_holds_steady_when_dynamic_bottom_inset_changes() {
        // Reproduces P15 queued-message strip appear/disappear (+/-36pt bottom_inset)
        // while `following == true` and `page_origin` is pinned with trailing slack.
        // Painted child frame Y and `scroll_y` must not bounce by 36pt even for a single render.
        let area = Rect::new(0.0, 0.0, 320.0, 300.0);
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let text_id = ComponentId(401);
        let scroll_id = ComponentId(400);
        let body = (1..=40)
            .map(|i| format!("Line {i} verifying stable paged origin across bottom inset change."))
            .collect::<Vec<_>>()
            .join("\n");
        let doc = RichDocument::from_markdown(&body);
        let rich = RichContent::new("paged-inset-doc", 1, doc).unwrap();
        let mut host = ContentHost::new(Content::new(
            scroll_id,
            ScrollContent::new(ScrollArea::default(), Content::new(text_id, rich))
                .content_insets(crate::layout::Insets::new(12.0, 16.0, 92.0, 16.0)),
        ))
        .unwrap();
        let _ = host
            .set_scroll_reading_document(scroll_id, "paged-inset", 1, vec![text_id], |_| {})
            .unwrap();
        let mut text = WrapHost;
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();

        let m0 = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        let pinned = m0.limit_y + 180.0;
        let initial_slack = pinned + m0.viewport_height - m0.base_document_height + 0.01;
        {
            let scroll = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(scroll.follow_latest());
            assert!(scroll.set_trailing_slack(initial_slack));
            assert!(scroll.set_reading_page_origin(Some(pinned)));
        }
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let y_base = host.get(text_id).unwrap().frame().min_y();
        let m_base = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        assert!((m_base.scroll_y - pinned).abs() < 0.05);

        // 1. Queued-message strip appears: bottom_inset +36pt (92 -> 128).
        {
            let scroll = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(scroll.set_dynamic_bottom_inset(128.0));
        }
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let y_with_queue = host.get(text_id).unwrap().frame().min_y();
        let m_with_queue = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        assert!(
            (m_with_queue.scroll_y - pinned).abs() < 0.05,
            "appear changed scroll_y: {} vs {pinned}",
            m_with_queue.scroll_y
        );
        assert!(
            (y_with_queue - y_base).abs() < 0.05,
            "appear shifted painted child y: {y_with_queue} vs {y_base}"
        );
        assert!(
            (m_with_queue.trailing_slack - (initial_slack - 36.0)).abs() < 0.05,
            "appear slack did not adjust -36pt: {} vs {}",
            m_with_queue.trailing_slack,
            initial_slack - 36.0
        );

        // 2. Queued-message strip disappears: bottom_inset -36pt (128 -> 92).
        // Previously, `arrange()` clamped `scroll_y` down by 36pt using stale slack,
        // shifting the painted frame down by +36pt for ~0.32s until the next pass.
        {
            let scroll = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(scroll.set_dynamic_bottom_inset(92.0));
        }
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let y_after_queue = host.get(text_id).unwrap().frame().min_y();
        let m_after_queue = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        assert!(
            (m_after_queue.scroll_y - pinned).abs() < 0.05,
            "disappear clamped scroll_y: {} vs {pinned} (limit={})",
            m_after_queue.scroll_y,
            m_after_queue.limit_y
        );
        assert!(
            (y_after_queue - y_base).abs() < 0.05,
            "disappear shifted painted child y: {y_after_queue} vs {y_base}"
        );
        assert!(
            (m_after_queue.trailing_slack - initial_slack).abs() < 0.05,
            "disappear slack did not restore: {} vs {initial_slack}",
            m_after_queue.trailing_slack
        );

        // 3. Non-paged mode (page_origin cleared) must NOT synthesize trailing slack.
        {
            let scroll = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(scroll.set_reading_page_origin(None));
            assert!(scroll.set_trailing_slack(0.0));
            assert!(scroll.set_dynamic_bottom_inset(128.0));
        }
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let m_non_paged = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        assert_eq!(m_non_paged.trailing_slack, 0.0);
        assert!(
            (m_non_paged.scroll_y
                - (m_non_paged.base_document_height - m_non_paged.viewport_height).max(0.0))
            .abs()
                < 0.5
        );
    }

    #[test]
    fn p17_animated_page_origin_drives_smooth_ease_out_and_respects_all_invariants() {
        struct MotionHost {
            inner: WrapHost,
            now: std::time::Duration,
            reduced_motion: bool,
            requested_frames: usize,
        }
        impl ButtonTextRenderer for MotionHost {
            fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
                Some(&mut self.inner)
            }
            fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
                self.inner.measure(text, role, max_width)
            }
            fn draw(
                &mut self,
                scene: &mut Scene,
                text: &str,
                role: proposal::TextRole,
                bounds: Rect,
                align: ButtonTextAlign,
                color: tekes_ui_tokens::Rgba,
            ) {
                self.inner.draw(scene, text, role, bounds, align, color);
            }
            fn motion_context(&self) -> Option<crate::ControlMotionContext> {
                Some(crate::ControlMotionContext {
                    now: self.now,
                    reduced_motion: self.reduced_motion,
                })
            }
            fn request_animation_frame(&mut self) {
                self.requested_frames += 1;
            }
        }

        let area = Rect::new(0.0, 0.0, 320.0, 300.0);
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let scroll_id = ComponentId(500);
        let text_id = ComponentId(501);
        let body = (1..=60)
            .map(|i| format!("Line {i} testing P17 smooth ease-out paged scrolling."))
            .collect::<Vec<_>>()
            .join("\n");
        let doc = RichDocument::from_markdown(&body);
        let rich = RichContent::new("p17-doc", 1, doc).unwrap();
        let mut host = ContentHost::new(Content::new(
            scroll_id,
            ScrollContent::new(ScrollArea::default(), Content::new(text_id, rich))
                .content_insets(crate::layout::Insets::new(12.0, 16.0, 92.0, 16.0)),
        ))
        .unwrap();
        let _ = host
            .set_scroll_reading_document(scroll_id, "p17-1", 1, vec![text_id], |_| {})
            .unwrap();

        let mut text = MotionHost {
            inner: WrapHost,
            now: std::time::Duration::from_secs(0),
            reduced_motion: false,
            requested_frames: 0,
        };
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();

        {
            let scroll = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(scroll.follow_latest());
        }
        // Simulate a 10s idle pause at the bottom before sending a follow-up that pushes 583pt.
        text.now = std::time::Duration::from_secs(10);
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();

        let m0 = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        let start_y = m0.scroll_y;
        let target_y = m0.limit_y + 583.0;
        let slack = target_y + m0.viewport_height - m0.base_document_height + 0.01;
        {
            let scroll = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(scroll.set_trailing_slack(slack));
            assert!(
                scroll.set_reading_page_origin_animated(Some(target_y)),
                "must start ease-out page animation"
            );
            assert!(scroll.is_page_animating());
            // Same-target call must NOT restart animation.
            assert!(!scroll.set_reading_page_origin_animated(Some(target_y)));
        }

        // Advance with a large initial gap (20s idle) — first tick caps dt so it never snaps.
        text.now = std::time::Duration::from_secs(20);
        text.requested_frames = 0;
        let mut samples = Vec::new();
        for step_ms in [0u64, 33, 66, 100, 150, 220, 300, 360] {
            text.now =
                std::time::Duration::from_secs(20) + std::time::Duration::from_millis(step_ms);
            host.render(&mut Scene::new(), &mut text, area, area, palette)
                .unwrap();
            let s = host
                .get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap();
            let y = s.reading_viewport_metrics().unwrap().scroll_y;
            samples.push((step_ms, y, s.is_page_animating()));
            // Re-issuing same target + streaming trailing slack update mid-flight must not restart/kill.
            if step_ms == 66 {
                let s_mut = host
                    .get_mut(scroll_id)
                    .unwrap()
                    .component_mut::<ScrollContent>()
                    .unwrap();
                assert!(!s_mut.set_reading_page_origin_animated(Some(target_y)));
                let _ = s_mut.set_dynamic_bottom_inset(128.0);
                assert!(s_mut.is_page_animating());
            }
        }
        // Clear intermediate frames, strictly monotonic, zero overshoot, converged cleanly.
        assert!(
            samples[0].1 > start_y && samples[0].1 < target_y - 100.0,
            "first tick must move smoothly without snapping after idle gap: {samples:?}"
        );
        assert!(
            samples[1].1 > samples[0].1 && samples[1].1 < target_y,
            "intermediate frames must advance smoothly: {samples:?}"
        );
        for pair in samples.windows(2) {
            assert!(
                pair[1].1 >= pair[0].1 - 0.01 && pair[1].1 <= target_y + 0.05,
                "animation must be monotonic with zero overshoot: {samples:?}"
            );
        }
        assert!(
            (samples.last().unwrap().1 - target_y).abs() < 0.5,
            "animation must converge cleanly to {target_y}: {samples:?}"
        );
        assert!(
            !samples.last().unwrap().2,
            "animation must finish and clear"
        );
        assert!(
            text.requested_frames > 0,
            "must drive frames via request_animation_frame"
        );

        // Zero / tiny displacement does not start an animation.
        {
            let s_mut = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(!s_mut.set_reading_page_origin_animated(Some(target_y + 0.2)));
            assert!(!s_mut.is_page_animating());
        }

        // Manual wheel mid-flight immediately cancels animation & clears page origin/slack.
        let target_2 = target_y + 400.0;
        let slack_2 = target_2 + m0.viewport_height - m0.base_document_height + 0.01;
        {
            let s_mut = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(s_mut.set_trailing_slack(slack_2));
            assert!(s_mut.set_reading_page_origin_animated(Some(target_2)));
            assert!(s_mut.is_page_animating());
        }
        text.now += std::time::Duration::from_millis(33);
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let _ = host.event(&ContentEvent::Scroll {
            position: Point::new(100.0, 100.0),
            delta: Point::new(0.0, -24.0),
            precise: true,
            begin: true,
            end: true,
            momentum: false,
            time: 21.0,
        });
        let after_manual = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        assert!(!after_manual.is_page_animating());
        assert!(!after_manual.is_following_latest());
        assert_eq!(after_manual.reading_page_origin(), None);
        assert_eq!(after_manual.trailing_slack(), 0.0);
        let manual_y = after_manual.reading_viewport_metrics().unwrap().scroll_y;
        text.now += std::time::Duration::from_millis(200);
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let after_manual_later = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap()
            .scroll_y;
        assert!(
            (after_manual_later - manual_y).abs() < 0.5,
            "manual scroll must never be pulled back: {manual_y} -> {after_manual_later}"
        );

        // Reduced motion with default Standard policy jumps immediately (does NOT
        // globally ignore system Reduce Motion).
        text.reduced_motion = true;
        text.now += std::time::Duration::from_millis(16);
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let target_rm = target_y + 200.0;
        let slack_rm = target_rm + m0.viewport_height - m0.base_document_height + 0.01;
        {
            let s_mut = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(s_mut.follow_latest());
            assert!(s_mut.set_trailing_slack(slack_rm));
            assert!(!s_mut.set_reading_page_origin_animated(Some(target_rm)));
            assert!(!s_mut.is_page_animating());
            assert!((s_mut.reading_viewport_metrics().unwrap().scroll_y - target_rm).abs() < 0.5);
        }

        // Reduced motion with explicit SimplifiedWhenReduced policy still uses a
        // short (~180ms) ease-out transition, survives per-frame set_reduced_motion(true),
        // converges cleanly without overshoot, and yields immediately to manual scroll.
        let target_rm_anim = target_rm + 420.0;
        let slack_rm_anim = target_rm_anim + m0.viewport_height - m0.base_document_height + 0.01;
        {
            let s_mut = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(s_mut.set_trailing_slack(slack_rm_anim));
            assert!(s_mut.set_reading_page_origin_with_motion(
                Some(target_rm_anim),
                crate::scroll_view::ReadingPageMotion::SimplifiedWhenReduced,
            ));
            assert!(s_mut.is_page_animating());
        }
        text.requested_frames = 0;
        let mut rm_samples = Vec::new();
        let rm_base = text.now;
        for step_ms in [16u64, 50, 90, 140, 210] {
            text.now = rm_base + std::time::Duration::from_millis(step_ms);
            host.render(&mut Scene::new(), &mut text, area, area, palette)
                .unwrap();
            let s = host
                .get(scroll_id)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap();
            rm_samples.push((
                step_ms,
                s.reading_viewport_metrics().unwrap().scroll_y,
                s.is_page_animating(),
            ));
        }
        assert!(
            rm_samples[0].1 > target_rm && rm_samples[0].1 < target_rm_anim - 40.0,
            "reduced simplified transition must show intermediate frame: {rm_samples:?}"
        );
        for pair in rm_samples.windows(2) {
            assert!(
                pair[1].1 >= pair[0].1 - 0.01 && pair[1].1 <= target_rm_anim + 0.05,
                "reduced simplified transition must be monotonic with zero overshoot: {rm_samples:?}"
            );
        }
        assert!(
            (rm_samples.last().unwrap().1 - target_rm_anim).abs() < 0.5,
            "reduced simplified transition must converge to {target_rm_anim}: {rm_samples:?}"
        );
        assert!(
            !rm_samples.last().unwrap().2,
            "reduced simplified transition must finish within ~180ms: {rm_samples:?}"
        );
        assert!(text.requested_frames > 0);

        // Manual scroll cancels SimplifiedWhenReduced mid-flight too.
        let target_rm_cancel = target_rm_anim + 300.0;
        let slack_rm_cancel =
            target_rm_cancel + m0.viewport_height - m0.base_document_height + 0.01;
        {
            let s_mut = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(s_mut.set_trailing_slack(slack_rm_cancel));
            assert!(s_mut.set_reading_page_origin_with_motion(
                Some(target_rm_cancel),
                crate::scroll_view::ReadingPageMotion::SimplifiedWhenReduced,
            ));
            assert!(s_mut.is_page_animating());
        }
        text.now += std::time::Duration::from_millis(33);
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let _ = host.event(&ContentEvent::Scroll {
            position: Point::new(100.0, 100.0),
            delta: Point::new(0.0, -20.0),
            precise: true,
            begin: true,
            end: true,
            momentum: false,
            time: 22.0,
        });
        let rm_after_manual = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        assert!(!rm_after_manual.is_page_animating());
        assert!(!rm_after_manual.is_following_latest());
        assert_eq!(rm_after_manual.reading_page_origin(), None);
        assert_eq!(rm_after_manual.trailing_slack(), 0.0);

        // Clearing / completion / document switch leave no stale animation.
        text.reduced_motion = false;
        text.now += std::time::Duration::from_millis(16);
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        {
            let s_mut = host
                .get_mut(scroll_id)
                .unwrap()
                .component_mut::<ScrollContent>()
                .unwrap();
            assert!(s_mut.follow_latest());
            assert!(s_mut.set_trailing_slack(slack_2));
            assert!(s_mut.set_reading_page_origin_animated(Some(target_2)));
            assert!(s_mut.is_page_animating());
            assert!(!s_mut.set_reading_page_origin_animated(None));
            assert!(!s_mut.is_page_animating());
        }
    }

    #[test]
    fn p18_reading_viewport_metrics_unrevealed_tail_excludes_inset_slack_and_subpixel_noise() {
        let base = ReadingViewportMetrics {
            scroll_y: 500.0,
            viewport_top: 0.0,
            viewport_height: 500.0,
            top_inset: 12.0,
            bottom_inset: 92.0, // 76pt composer + 16pt clearance
            content_height: 908.0,
            base_document_height: 1000.0, // real_limit_y = 500.0
            trailing_slack: 0.0,
            limit_y: 500.0,
            following: false,
            page_origin: None,
        };
        // 0, 8, 16pt above real bottom: action bar remains fully visible above composer.
        for from_bottom in [0.0_f32, 8.0, 16.0] {
            let mut m = base;
            m.scroll_y = 500.0 - from_bottom;
            assert_eq!(m.unrevealed_content_tail(76.0), 0.0, "offset={from_bottom}");
            assert!(!m.has_unrevealed_tail(76.0), "offset={from_bottom}");
        }
        // 32pt & 64pt above real bottom: entering fade zone / behind composer.
        let mut m32 = base;
        m32.scroll_y = 500.0 - 32.0;
        assert!((m32.unrevealed_content_tail(76.0) - 16.0).abs() < 0.01);
        assert!(m32.has_unrevealed_tail(76.0));
        let mut m64 = base;
        m64.scroll_y = 500.0 - 64.0;
        assert!((m64.unrevealed_content_tail(76.0) - 48.0).abs() < 0.01);
        assert!(m64.has_unrevealed_tail(76.0));

        // Sub-pixel rounding (<= 1.0pt) and trailing_slack never count as unrevealed content.
        let mut m_subpx = base;
        m_subpx.scroll_y = 499.3;
        assert_eq!(m_subpx.unrevealed_content_tail(76.0), 0.0);
        let mut m_slack = base;
        m_slack.trailing_slack = 450.0;
        m_slack.limit_y = 950.0;
        assert_eq!(m_slack.unrevealed_content_tail(76.0), 0.0);

        // Short non-overflowing document.
        let short = ReadingViewportMetrics {
            scroll_y: 0.0,
            viewport_top: 0.0,
            viewport_height: 500.0,
            top_inset: 12.0,
            bottom_inset: 92.0,
            content_height: 180.0,
            base_document_height: 272.0,
            trailing_slack: 0.0,
            limit_y: 0.0,
            following: false,
            page_origin: None,
        };
        assert_eq!(short.unrevealed_content_tail(76.0), 0.0);
        assert!(!short.has_unrevealed_tail(76.0));

        // Switching reading document clears stale measured heights before the next arrange().
        let item_a = ComponentId(901);
        let item_b = ComponentId(902);
        let scroll_id = ComponentId(900);
        let body = (1..=60)
            .map(|i| format!("Line {i} testing P18 document switch height reset."))
            .collect::<Vec<_>>()
            .join("\n");
        let rich = RichContent::new("p18-doc", 1, RichDocument::from_markdown(&body)).unwrap();
        let scroll = Content::new(
            scroll_id,
            ScrollContent::new(ScrollArea::default(), Content::new(item_a, rich))
                .content_insets(crate::layout::Insets::new(12.0, 16.0, 92.0, 16.0)),
        );
        let mut host = ContentHost::new(scroll).unwrap();
        let mut text = WrapHost;
        let area = Rect::new(0.0, 0.0, 400.0, 300.0);
        let palette = tekes_ui_tokens::Palette::from(tekes_ui_tokens::Theme::LIGHT);
        host.set_scroll_reading_document(scroll_id, "doc-a", 1, vec![item_a], |_| {})
            .unwrap();
        host.render(&mut Scene::new(), &mut text, area, area, palette)
            .unwrap();
        let m_a = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        assert!(m_a.content_height > 500.0);
        host.set_scroll_reading_document(scroll_id, "doc-b", 1, vec![item_b], |_| {})
            .unwrap();
        let m_b = host
            .get(scroll_id)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .reading_viewport_metrics()
            .unwrap();
        assert_eq!(m_b.content_height, 0.0);
        assert_eq!(m_b.base_document_height, 0.0);
        assert_eq!(m_b.unrevealed_content_tail(0.0), 0.0);
    }
}
