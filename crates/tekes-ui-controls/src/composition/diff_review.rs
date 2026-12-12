//! Per-hunk diff review composition component backed by `DiffView` and `DiffViewRuntime`.
use super::*;
use crate::collections_view::DiffViewRuntime;
use crate::extended::{DiffHunk, DiffHunkDecision, DiffView};
use tekes_ui_scene::Quad;

#[derive(Debug)]
pub struct DiffReviewContent {
    model: DiffView,
    runtime: DiffViewRuntime,
    hunks: Vec<DiffHunk>,
    focused_hunk: Option<usize>,
    focused: bool,
    focus_visible: bool,
    pressed_action: Option<(usize, bool)>,
    hunk_accept_rects: Vec<Rect>,
    hunk_reject_rects: Vec<Rect>,
    last_frame: Rect,
}

impl DiffReviewContent {
    pub fn new(model: DiffView) -> Self {
        let hunks = model.hunks();
        Self {
            model,
            runtime: DiffViewRuntime::new(),
            hunks,
            focused_hunk: None,
            focused: false,
            focus_visible: false,
            pressed_action: None,
            hunk_accept_rects: Vec::new(),
            hunk_reject_rects: Vec::new(),
            last_frame: Rect::default(),
        }
    }

    pub fn with_max_width(mut self, max_width: Option<f32>) -> Self {
        self.runtime.set_max_width(max_width);
        self
    }

    pub fn set_max_width(&mut self, max_width: Option<f32>) {
        self.runtime.set_max_width(max_width);
    }

    pub fn diff(&self) -> &DiffView {
        &self.model
    }

    pub fn hunks(&self) -> &[DiffHunk] {
        &self.hunks
    }

    pub fn focused_hunk(&self) -> Option<usize> {
        self.focused_hunk
    }

    pub fn set_hunk_decision(&mut self, hunk_id: usize, decision: DiffHunkDecision) -> bool {
        let Some(hunk) = self.hunks.get_mut(hunk_id) else {
            return false;
        };
        let changed = hunk.decision != decision;
        hunk.decision = decision;
        self.runtime.set_hunk_decision(hunk_id, decision);
        changed
    }

    pub fn accept_hunk(&mut self, hunk_id: usize) -> bool {
        self.set_hunk_decision(hunk_id, DiffHunkDecision::Accepted)
    }

    pub fn reject_hunk(&mut self, hunk_id: usize) -> bool {
        self.set_hunk_decision(hunk_id, DiffHunkDecision::Rejected)
    }

    pub fn reset_hunk(&mut self, hunk_id: usize) -> bool {
        self.set_hunk_decision(hunk_id, DiffHunkDecision::Pending)
    }

    pub fn accept_all(&mut self) -> bool {
        let mut changed = false;
        for hunk in &mut self.hunks {
            if hunk.decision != DiffHunkDecision::Accepted {
                hunk.decision = DiffHunkDecision::Accepted;
                changed = true;
            }
        }
        self.runtime.accept_all(&self.model);
        changed
    }

    pub fn reject_all(&mut self) -> bool {
        let mut changed = false;
        for hunk in &mut self.hunks {
            if hunk.decision != DiffHunkDecision::Rejected {
                hunk.decision = DiffHunkDecision::Rejected;
                changed = true;
            }
        }
        self.runtime.reject_all(&self.model);
        changed
    }

    pub fn reset_all(&mut self) -> bool {
        let changed = self
            .hunks
            .iter()
            .any(|h| h.decision != DiffHunkDecision::Pending);
        for hunk in &mut self.hunks {
            hunk.decision = DiffHunkDecision::Pending;
        }
        self.runtime.reset_decisions();
        changed
    }

    pub fn resolved_text(&self) -> String {
        let decisions: Vec<DiffHunkDecision> = self.hunks.iter().map(|h| h.decision).collect();
        self.model.resolve_with_decisions(&decisions)
    }

    fn badge_metrics(text: &mut dyn ButtonTextRenderer) -> (f32, f32, f32, f32, f32) {
        let gap = tekes_ui_tokens::Spacing::Micro.value();
        let inset = tekes_ui_tokens::Spacing::Regular.value();
        let badge_h = proposal::metric("size", "size-compact-row").unwrap_or(24.0);
        let accept_w = (text
            .measure("Accept", proposal::TextRole::UiCaption, 200.)
            .width
            + inset * 2.)
            .max(48.);
        let reject_w = (text
            .measure("Reject", proposal::TextRole::UiCaption, 200.)
            .width
            + inset * 2.)
            .max(48.);
        (accept_w, reject_w, badge_h, gap, inset)
    }

    fn diff_frame(&self, text: &mut dyn ButtonTextRenderer, frame: Rect) -> Rect {
        if self.hunks.is_empty() {
            return frame;
        }
        let (accept_w, reject_w, _, gap, inset) = Self::badge_metrics(text);
        let cluster_w = accept_w + gap + reject_w + inset;
        if frame.size.width > cluster_w + 40. {
            Rect::new(
                frame.min_x(),
                frame.min_y(),
                (frame.size.width - cluster_w).max(0.),
                frame.size.height,
            )
        } else {
            frame
        }
    }

    fn sync_action_rects(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect) {
        self.hunk_accept_rects.clear();
        self.hunk_reject_rects.clear();
        if self.hunks.is_empty() {
            return;
        }
        let (accept_w, reject_w, badge_h, gap, inset) = Self::badge_metrics(text);
        let reject_x = (frame.max_x() - inset - reject_w).max(frame.min_x());
        let accept_x = (reject_x - gap - accept_w).max(frame.min_x());
        for hunk in &self.hunks {
            let bounds = self
                .runtime
                .hunk_bounds()
                .iter()
                .find(|(id, _)| *id == hunk.id)
                .map(|(_, rect)| *rect)
                .unwrap_or_default();
            if bounds.is_empty() {
                self.hunk_accept_rects.push(Rect::default());
                self.hunk_reject_rects.push(Rect::default());
            } else {
                let y = bounds.min_y();
                let h = badge_h.min(bounds.size.height.max(badge_h));
                self.hunk_accept_rects
                    .push(Rect::new(accept_x, y, accept_w, h));
                self.hunk_reject_rects
                    .push(Rect::new(reject_x, y, reject_w, h));
            }
        }
    }

    fn hit_action(&self, point: Point) -> Option<(usize, bool)> {
        for (hunk_id, rect) in self.hunk_accept_rects.iter().enumerate() {
            if !rect.is_empty() && rect.contains(point) {
                return Some((hunk_id, true));
            }
        }
        for (hunk_id, rect) in self.hunk_reject_rects.iter().enumerate() {
            if !rect.is_empty() && rect.contains(point) {
                return Some((hunk_id, false));
            }
        }
        None
    }

    fn hit_hunk_row(&self, point: Point) -> Option<usize> {
        for (hunk_id, bounds) in self.runtime.hunk_bounds() {
            let row = Rect::new(
                self.last_frame.min_x(),
                bounds.min_y(),
                self.last_frame.size.width.max(bounds.size.width),
                bounds.size.height,
            );
            if row.contains(point) {
                return Some(*hunk_id);
            }
        }
        None
    }

    fn reset_focused_hunk(&mut self) -> ContentResponse {
        let Some(hunk_id) = self.focused_hunk else {
            return ContentResponse::default();
        };
        let changed = self.reset_hunk(hunk_id);
        ContentResponse {
            consumed: changed,
            changed,
            activated: changed,
            ..Default::default()
        }
    }

    fn handle_key(&mut self, key: ControlKey) -> ContentResponse {
        if self.hunks.is_empty() {
            return ContentResponse::default();
        }
        let last = self.hunks.len() - 1;
        match key {
            ControlKey::Up => {
                let next = self.focused_hunk.map_or(0, |i| i.saturating_sub(1));
                let changed = self.focused_hunk != Some(next);
                self.focused_hunk = Some(next);
                self.focus_visible = true;
                ContentResponse::consumed(changed)
            }
            ControlKey::Down => {
                let next = self.focused_hunk.map_or(0, |i| (i + 1).min(last));
                let changed = self.focused_hunk != Some(next);
                self.focused_hunk = Some(next);
                self.focus_visible = true;
                ContentResponse::consumed(changed)
            }
            ControlKey::Home => {
                let changed = self.focused_hunk != Some(0);
                self.focused_hunk = Some(0);
                self.focus_visible = true;
                ContentResponse::consumed(changed)
            }
            ControlKey::End => {
                let changed = self.focused_hunk != Some(last);
                self.focused_hunk = Some(last);
                self.focus_visible = true;
                ContentResponse::consumed(changed)
            }
            ControlKey::Enter => {
                let hunk_id = self.focused_hunk.unwrap_or(0);
                self.focused_hunk = Some(hunk_id);
                let next = match self.hunks[hunk_id].decision {
                    DiffHunkDecision::Pending | DiffHunkDecision::Rejected => {
                        DiffHunkDecision::Accepted
                    }
                    DiffHunkDecision::Accepted => DiffHunkDecision::Rejected,
                };
                let changed = self.set_hunk_decision(hunk_id, next);
                ContentResponse {
                    consumed: true,
                    changed,
                    activated: changed,
                    ..Default::default()
                }
            }
            ControlKey::Escape => self.reset_focused_hunk(),
            _ => ContentResponse::default(),
        }
    }
}

impl Component for DiffReviewContent {
    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn focusable(&self) -> bool {
        !self.hunks.is_empty()
    }

    fn set_focus(&mut self, focused: bool, visible: bool) {
        self.focused = focused;
        self.focus_visible = focused && visible;
        if focused && visible && self.focused_hunk.is_none() && !self.hunks.is_empty() {
            self.focused_hunk = Some(0);
        }
        if !focused {
            self.pressed_action = None;
        }
    }

    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.focused = false;
            self.focus_visible = false;
            self.pressed_action = None;
        }
    }

    fn pointer_capture_current(&self) -> bool {
        self.pressed_action.is_some()
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        let width = finite(available.width);
        let diff_frame = self.diff_frame(text, Rect::new(0., 0., width, 1e6));
        let mut scratch = self.runtime.clone();
        let layout = scratch.render(
            &mut Scene::new(),
            text,
            &self.model,
            diff_frame,
            None,
            Palette::from(tekes_ui_tokens::Theme::LIGHT),
            1.0,
        );
        let (_, _, badge_h, _, _) = Self::badge_metrics(text);
        let min_h = if self.hunks.is_empty() { 0. } else { badge_h };
        MeasuredChild::new(Size::new(width, layout.content_height.max(min_h)))
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.last_frame = frame;
        let diff_frame = self.diff_frame(text, frame);
        self.runtime.render(
            &mut Scene::new(),
            text,
            &self.model,
            diff_frame,
            Some(clip),
            Palette::from(tekes_ui_tokens::Theme::LIGHT),
            1.0,
        );
        self.sync_action_rects(text, frame);
    }

    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        self.last_frame = frame;
        let diff_frame = self.diff_frame(text, frame);
        self.runtime.render(
            scene,
            text,
            &self.model,
            diff_frame,
            Some(clip),
            theme.palette,
            1.0,
        );
        self.sync_action_rects(text, frame);

        let Some(visible_clip) = frame.intersection(&clip).filter(|r| !r.is_empty()) else {
            return;
        };
        let radius = proposal::metric("radius", "radius-control").unwrap_or(6.0);
        let stroke = proposal::metric("stroke", "stroke-rule").unwrap_or(1.0);
        let palette = theme.palette;

        if self.focused
            && self.focus_visible
            && let Some(hunk_id) = self.focused_hunk
            && let Some((_, bounds)) = self
                .runtime
                .hunk_bounds()
                .iter()
                .find(|(id, _)| *id == hunk_id)
        {
            let row_rect = Rect::new(
                frame.min_x(),
                bounds.min_y(),
                frame.size.width,
                bounds.size.height,
            );
            if row_rect.intersection(&visible_clip).is_some() {
                crate::paint::focus_ring(scene, row_rect, palette, radius);
            }
        }

        let surface = theme.surface();
        let frame_colors = tekes_ui_tokens::surface_palette::resolve_surface(
            palette,
            surface,
            "surface-frame",
            "rest",
        )
        .expect("validated DiffReviewContent surface-frame packet");

        for hunk in &self.hunks {
            let badges = [
                (
                    self.hunk_accept_rects
                        .get(hunk.id)
                        .copied()
                        .unwrap_or_default(),
                    "Accept",
                    hunk.decision == DiffHunkDecision::Accepted,
                    self.pressed_action == Some((hunk.id, true)),
                    "content-status-succeeded",
                ),
                (
                    self.hunk_reject_rects
                        .get(hunk.id)
                        .copied()
                        .unwrap_or_default(),
                    "Reject",
                    hunk.decision == DiffHunkDecision::Rejected,
                    self.pressed_action == Some((hunk.id, false)),
                    "content-status-failed",
                ),
            ];
            for (rect, label, selected, pressed, active_usage) in badges {
                let Some(v) = rect.intersection(&visible_clip).filter(|r| !r.is_empty()) else {
                    continue;
                };
                let state = if pressed {
                    "pressed"
                } else if selected {
                    "selected"
                } else {
                    "rest"
                };
                let quiet = tekes_ui_tokens::surface_palette::resolve_surface(
                    palette,
                    surface,
                    "action-quiet",
                    state,
                )
                .expect("validated DiffReviewContent action-quiet packet");
                let active = tekes_ui_tokens::surface_palette::resolve_surface(
                    palette,
                    surface,
                    active_usage,
                    "rest",
                )
                .expect("validated DiffReviewContent status packet");
                let fill = if pressed || selected {
                    quiet.background
                } else {
                    frame_colors.background
                };
                let border = if selected {
                    Some(active.text)
                } else {
                    quiet.boundary.or(frame_colors.boundary)
                };
                let ink = if selected { active.text } else { quiet.text };
                scene.push_clip(v);
                let mut quad = Quad::new(rect, fill).with_corner_radius(radius);
                if let Some(border) = border {
                    quad = quad.with_border(stroke, border);
                }
                scene.push_quad(quad);
                text.draw(
                    scene,
                    label,
                    proposal::TextRole::UiCaption,
                    rect,
                    ButtonTextAlign::Center,
                    ink,
                );
                scene.pop_clip();
            }
        }
    }

    fn pointer_event(&mut self, pointer: &PointerEvent) -> ContentResponse {
        if !pointer.is_primary() {
            return ContentResponse::default();
        }
        match pointer.phase {
            PointerPhase::Down => {
                if let Some((hunk_id, is_accept)) = self.hit_action(pointer.position) {
                    self.pressed_action = Some((hunk_id, is_accept));
                    self.focused_hunk = Some(hunk_id);
                    self.focus_visible = false;
                    return ContentResponse {
                        consumed: true,
                        changed: true,
                        capture_pointer: true,
                        ..Default::default()
                    };
                }
                if let Some(hunk_id) = self.hit_hunk_row(pointer.position) {
                    let changed = self.focused_hunk != Some(hunk_id);
                    self.focused_hunk = Some(hunk_id);
                    self.focus_visible = false;
                    return ContentResponse::consumed(changed);
                }
                if self.last_frame.contains(pointer.position) {
                    ContentResponse::consumed(false)
                } else {
                    ContentResponse::default()
                }
            }
            PointerPhase::Up => {
                let Some((hunk_id, is_accept)) = self.pressed_action.take() else {
                    return ContentResponse::default();
                };
                let target_rect = if is_accept {
                    self.hunk_accept_rects.get(hunk_id).copied()
                } else {
                    self.hunk_reject_rects.get(hunk_id).copied()
                };
                let inside =
                    target_rect.is_some_and(|r| !r.is_empty() && r.contains(pointer.position));
                if inside {
                    let decision = if is_accept {
                        DiffHunkDecision::Accepted
                    } else {
                        DiffHunkDecision::Rejected
                    };
                    let changed = self.set_hunk_decision(hunk_id, decision);
                    ContentResponse {
                        consumed: true,
                        changed: true,
                        activated: changed,
                        ..Default::default()
                    }
                } else {
                    ContentResponse::consumed(true)
                }
            }
            PointerPhase::Move | PointerPhase::Drag | PointerPhase::Enter | PointerPhase::Exit => {
                ContentResponse::default()
            }
        }
    }

    fn key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        if !key.down
            || key.modifiers.command
            || key.modifiers.control
            || key.modifiers.alt
            || key.modifiers.shift
        {
            return ContentResponse::default();
        }
        key.key.map(|k| self.handle_key(k)).unwrap_or_default()
    }

    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        match event {
            ContentEvent::Pointer(pointer) => self.pointer_event(pointer),
            ContentEvent::PointerDown(position)
            | ContentEvent::PointerUp(position)
            | ContentEvent::PointerMove(position) => self.pointer_event(&PointerEvent {
                position: *position,
                phase: match event {
                    ContentEvent::PointerDown(_) => PointerPhase::Down,
                    ContentEvent::PointerUp(_) => PointerPhase::Up,
                    _ => PointerPhase::Move,
                },
                button: Some(PointerButton::Primary),
                modifiers: InputModifiers::default(),
                click_count: 1,
            }),
            ContentEvent::Key { key, down: true } => self.handle_key(*key),
            ContentEvent::TextCommand(
                TextEditCommand::DeleteBackward | TextEditCommand::DeleteForward,
            ) => self.reset_focused_hunk(),
            ContentEvent::Cancel => {
                if self.pressed_action.take().is_some() {
                    ContentResponse::consumed(true)
                } else {
                    ContentResponse::default()
                }
            }
            _ => ContentResponse::default(),
        }
    }

    fn semantics(&self) -> ContentSemantics {
        let accepted = self
            .hunks
            .iter()
            .filter(|h| h.decision == DiffHunkDecision::Accepted)
            .count();
        let rejected = self
            .hunks
            .iter()
            .filter(|h| h.decision == DiffHunkDecision::Rejected)
            .count();
        let total = self.hunks.len();
        let mut s = ContentSemantics::new(ContentRole::Group, "Diff Review");
        s.value = Some(format!("{accepted}/{total} accepted, {rejected} rejected"));
        s
    }

    fn semantic_parts(&self) -> Vec<SemanticPart> {
        let mut parts = Vec::with_capacity(self.hunks.len() * 2);
        for hunk in &self.hunks {
            let n = hunk.id + 1;
            let mut accept_sem =
                ContentSemantics::new(ContentRole::Button, format!("Accept hunk {n}"));
            accept_sem.selected = hunk.decision == DiffHunkDecision::Accepted;
            parts.push(SemanticPart {
                index: hunk.id * 2,
                frame: self
                    .hunk_accept_rects
                    .get(hunk.id)
                    .copied()
                    .unwrap_or_default(),
                focused: self.focused && self.focused_hunk == Some(hunk.id),
                semantics: accept_sem,
            });

            let mut reject_sem =
                ContentSemantics::new(ContentRole::Button, format!("Reject hunk {n}"));
            reject_sem.selected = hunk.decision == DiffHunkDecision::Rejected;
            parts.push(SemanticPart {
                index: hunk.id * 2 + 1,
                frame: self
                    .hunk_reject_rects
                    .get(hunk.id)
                    .copied()
                    .unwrap_or_default(),
                focused: false,
                semantics: reject_sem,
            });
        }
        parts
    }

    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        if !matches!(action, AccessibilityAction::Press) {
            return ContentResponse::default();
        }
        let Some(part) = part else {
            return ContentResponse::default();
        };
        let hunk_id = part / 2;
        if hunk_id >= self.hunks.len() {
            return ContentResponse::default();
        }
        let decision = if part % 2 == 0 {
            DiffHunkDecision::Accepted
        } else {
            DiffHunkDecision::Rejected
        };
        self.focused_hunk = Some(hunk_id);
        let changed = self.set_hunk_decision(hunk_id, decision);
        ContentResponse {
            consumed: true,
            changed,
            activated: true,
            ..Default::default()
        }
    }
}
