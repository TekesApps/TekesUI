//! Original notice owners and fixed action proxies; no independent countdown or input engine.
use super::action_proxy::Exposure;
use super::*;
use crate::{
    extended::{Banner, NoticeTone, Toast},
    feedback_view::{BannerView, ToastView, ViewLayout},
};
use std::{
    cell::{Ref, RefCell},
    rc::Rc,
    time::Duration,
};

#[derive(Debug)]
struct ToastOwner {
    arranged: bool,
    model: Toast,
    view: ToastView,
    window_active: bool,
    runnable: bool,
    dismissed_action: bool,
    action_activated: bool,
    activated_action_id: Option<ComponentId>,
    exposure: Exposure,
    last: Option<Duration>,
    fraction: Duration,
    #[cfg(test)]
    hover_calls: usize,
}
impl ToastOwner {
    fn available(&self) -> bool {
        self.window_active
            && self.runnable
            && self.model.visible
            && !self.exposure.pending()
            && self.view.focus_target().is_some()
    }
    fn available_action(&self) -> bool {
        self.window_active
            && self.runnable
            && self.model.visible
            && !self.exposure.pending()
            && self.view.action_focus_target().is_some()
    }
    fn revoke(&mut self) {
        self.arranged = false;
        self.dismissed_action = false;
        self.activated_action_id = None;
        self.exposure.revoke();
        self.view.cancel();
        self.view.invalidate_geometry();
        self.clear_sample();
    }
    fn clear_sample(&mut self) {
        self.last = None;
        self.fraction = Duration::ZERO;
    }
}
/// Passive message Group containing the original View, an optional secondary action proxy,
/// and one fixed Dismiss proxy.
#[derive(Debug)]
pub struct ToastContent {
    name: String,
    expected_action_id: ComponentId,
    secondary_action: Option<(ComponentId, String)>,
    owner: Rc<RefCell<ToastOwner>>,
    children: Vec<Content>,
}
impl ToastContent {
    pub fn new(
        name: impl Into<String>,
        model: Toast,
        dismiss_id: ComponentId,
    ) -> Result<Self, CompositionError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        let owner = Rc::new(RefCell::new(ToastOwner {
            arranged: false,
            model,
            view: ToastView::default(),
            window_active: true,
            runnable: false,
            dismissed_action: false,
            action_activated: false,
            activated_action_id: None,
            exposure: Exposure::default(),
            last: None,
            fraction: Duration::ZERO,
            #[cfg(test)]
            hover_calls: 0,
        }));
        Ok(Self {
            name,
            expected_action_id: dismiss_id,
            secondary_action: None,
            children: vec![Content::new(
                dismiss_id,
                ToastProxy {
                    owner: owner.clone(),
                },
            )],
            owner,
        })
    }
    pub fn with_action(
        mut self,
        label: impl Into<String>,
        action_id: ComponentId,
    ) -> Result<Self, CompositionError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        if action_id == self.expected_action_id {
            return Err(CompositionError::DuplicateId(action_id));
        }
        let action_child = Content::new(
            action_id,
            ToastActionProxy {
                owner: self.owner.clone(),
                action_id,
                label: label.clone(),
            },
        );
        if self.secondary_action.is_some() {
            self.children[0] = action_child;
        } else {
            self.children.insert(0, action_child);
        }
        self.secondary_action = Some((action_id, label.clone()));
        let mut o = self.owner.borrow_mut();
        o.arranged = false;
        o.view.set_action_label(Some(label));
        drop(o);
        Ok(self)
    }
    pub fn action_activated(&self) -> bool {
        self.owner.borrow().action_activated
    }
    pub fn take_action_activated(&mut self) -> bool {
        let mut o = self.owner.borrow_mut();
        let activated = o.action_activated;
        o.action_activated = false;
        activated
    }
    pub fn model(&self) -> Ref<'_, Toast> {
        Ref::map(self.owner.borrow(), |o| &o.model)
    }
    pub fn layout(&self) -> ViewLayout {
        self.owner.borrow().view.layout()
    }
    pub fn set_metadata(&mut self, name: impl Into<String>) -> Result<(), CompositionError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        self.validate()?;
        self.name = name;
        Ok(())
    }
    fn intact(&self) -> bool {
        match &self.secondary_action {
            None => {
                self.children.len() == 1
                    && self.children.first().is_some_and(|c| {
                        c.id == self.expected_action_id
                            && c.component::<ToastProxy>()
                                .is_some_and(|p| Rc::ptr_eq(&p.owner, &self.owner))
                    })
            }
            Some((action_id, label)) => {
                self.children.len() == 2
                    && self.children.first().is_some_and(|c| {
                        c.id == *action_id
                            && c.component::<ToastActionProxy>().is_some_and(|p| {
                                Rc::ptr_eq(&p.owner, &self.owner)
                                    && p.action_id == *action_id
                                    && p.label == *label
                            })
                    })
                    && self.children.get(1).is_some_and(|c| {
                        c.id == self.expected_action_id
                            && c.component::<ToastProxy>()
                                .is_some_and(|p| Rc::ptr_eq(&p.owner, &self.owner))
                    })
            }
        }
    }
}
impl Component for ToastContent {
    fn host_reveal_passthrough(&self) -> bool {
        // The original View derives its action slot only from width, height and
        // text metrics. Arrange forwards the same ancestor clip to the fixed
        // proxy; scrolling translates both without introducing a local clip.
        self.intact() && self.owner.borrow().arranged
    }

    fn interactive(&self) -> bool {
        true
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if !self.intact() {
            return Err(CompositionError::InvalidSlotCount);
        }
        if self.name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        Ok(())
    }
    fn active(&self) -> bool {
        self.intact() && self.owner.borrow().model.visible
    }
    fn fixed_slots(&self) -> bool {
        true
    }
    fn paints_children(&self) -> bool {
        true
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.owner.borrow_mut().arranged = false;
        if !self.intact() {
            return MeasuredChild::new(Size::default());
        }
        let o = self.owner.borrow();
        MeasuredChild::new(ToastView::measure_with_action(
            &mut FrameTextAdapter(text, None, true),
            &o.model.message,
            self.secondary_action
                .as_ref()
                .map(|(_, label)| label.as_str()),
            available.width,
            proposal::TextRole::UiBody,
        ))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.owner.borrow_mut().arranged = false;
        if !self.intact() {
            return;
        }
        let (action_frame, dismiss_frame) = {
            let mut o = self.owner.borrow_mut();
            let ToastOwner { model, view, .. } = &mut *o;
            view.prepare(
                &mut FrameTextAdapter(text, None, true),
                model,
                frame,
                Some(clip),
                proposal::TextRole::UiBody,
            );
            (
                view.logical_action_focus_target().unwrap_or_default(),
                view.logical_focus_target().unwrap_or_default(),
            )
        };
        if self.secondary_action.is_some() {
            self.children[0].arrange(text, action_frame, clip);
            self.children[1].arrange(text, dismiss_frame, clip);
        } else {
            self.children[0].arrange(text, dismiss_frame, clip);
        }
        self.owner.borrow_mut().arranged = !frame.is_empty();
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        _frame: Rect,
        _clip: Rect,
        theme: ContentTheme,
    ) {
        if !self.intact() {
            return;
        }
        let mut o = self.owner.borrow_mut();
        let frames_allowed = o.window_active && o.runnable && !o.model.paused;
        let ToastOwner { model, view, .. } = &mut *o;
        view.set_surface(theme.surface())
            .expect("canonical inherited Surface");
        view.paint_prepared(
            scene,
            &mut FrameTextAdapter(text, None, frames_allowed),
            model,
            theme.palette,
        );
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(ContentRole::Group, &self.name);
        s.description = Some(self.owner.borrow().model.message.clone());
        s
    }
    fn window_active_changed(&mut self, active: bool) {
        let mut o = self.owner.borrow_mut();
        if !active {
            o.revoke();
        }
        o.window_active = active;
        o.view.set_window_active(active);
    }
    fn presentation_runnable_changed(&mut self, runnable: bool) {
        let mut o = self.owner.borrow_mut();
        if !runnable {
            if o.runnable && o.model.visible {
                o.revoke();
            }
            o.clear_sample();
        }
        o.runnable = runnable;
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            let mut o = self.owner.borrow_mut();
            o.runnable = false;
            o.revoke();
            o.view.clear_presentation();
        }
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        if let ContentEvent::PointerMove(p) = event {
            if !self.intact() {
                return ContentResponse::default();
            }
            let mut o = self.owner.borrow_mut();
            let before = o.model.paused;
            #[cfg(test)]
            {
                o.hover_calls += 1;
            }
            let ToastOwner { model, view, .. } = &mut *o;
            view.pointer_move(model, *p);
            if o.model.paused || before != o.model.paused {
                o.clear_sample();
            }
            return ContentResponse {
                consumed: true,
                changed: true,
                ..Default::default()
            };
        }
        ContentResponse::default()
    }
}
#[derive(Debug)]
struct ToastProxy {
    owner: Rc<RefCell<ToastOwner>>,
}
impl Component for ToastProxy {
    fn rectangular_input_geometry(&self) -> bool {
        // The original View supplies the full logical action rectangle and
        // clips its ButtonModel hit target with the forwarded ancestor Rect.
        // This grants ordinary rectangular input, not curve or prepared effects.
        true
    }

    fn active(&self) -> bool {
        self.owner.borrow().available()
    }
    fn focusable(&self) -> bool {
        self.active()
    }
    fn measure(&mut self, _text: &mut dyn ButtonTextRenderer, _available: Size) -> MeasuredChild {
        MeasuredChild::new(Size::default())
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        let mut o = self.owner.borrow_mut();
        let focused = focused && o.available();
        o.view.focus_dismiss(focused, visible);
    }
    fn semantic_frame(&self, _frame: Rect) -> Rect {
        self.owner
            .borrow()
            .view
            .logical_focus_target()
            .unwrap_or_default()
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(ContentRole::Button, "Dismiss");
        s.disabled = !self.active();
        s
    }
    fn bubble_handled_event(&self, event: &ContentEvent) -> bool {
        matches!(event.routing_event().as_ref(), ContentEvent::PointerMove(_))
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        let mut o = self.owner.borrow_mut();
        if matches!(event, ContentEvent::Cancel) {
            o.view.cancel();
            return Default::default();
        }
        if !o.available() {
            return Default::default();
        }
        let mut r = ContentResponse::default();
        match event {
            ContentEvent::PointerMove(p) => {
                o.view.pointer_move_button(*p);
                r.changed = true;
            }
            ContentEvent::PointerDown(p) => {
                r.consumed = o.view.pointer_down(*p);
                r.capture_pointer = r.consumed;
                r.changed = r.consumed;
            }
            ContentEvent::PointerUp(p) => {
                let ToastOwner { model, view, .. } = &mut *o;
                r.activated = view.pointer_up(model, *p);
                r.consumed = true;
                r.changed = true;
            }
            ContentEvent::Key { key, down } => {
                let ToastOwner { model, view, .. } = &mut *o;
                r.activated = view.key(model, *key, *down);
                r.consumed = matches!(key, ControlKey::Space | ControlKey::Enter);
                r.changed = r.consumed;
            }
            _ => {}
        }
        if r.activated {
            o.revoke();
            o.dismissed_action = true;
            o.action_activated = false;
        }
        r
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        let mut o = self.owner.borrow_mut();
        if part.is_some() || !matches!(action, AccessibilityAction::Press) || !o.available() {
            return Default::default();
        }
        let ToastOwner { model, view, .. } = &mut *o;
        let activated = view.activate_dismiss(model);
        if activated {
            o.revoke();
            o.dismissed_action = true;
            o.action_activated = false;
        }
        ContentResponse {
            consumed: activated,
            changed: activated,
            activated,
            ..Default::default()
        }
    }
}
#[derive(Debug)]
struct ToastActionProxy {
    owner: Rc<RefCell<ToastOwner>>,
    action_id: ComponentId,
    label: String,
}
impl Component for ToastActionProxy {
    fn rectangular_input_geometry(&self) -> bool {
        true
    }
    fn active(&self) -> bool {
        self.owner.borrow().available_action()
    }
    fn focusable(&self) -> bool {
        self.active()
    }
    fn measure(&mut self, _text: &mut dyn ButtonTextRenderer, _available: Size) -> MeasuredChild {
        MeasuredChild::new(Size::default())
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        let mut o = self.owner.borrow_mut();
        let focused = focused && o.available_action();
        o.view.focus_action(focused, visible);
    }
    fn semantic_frame(&self, _frame: Rect) -> Rect {
        self.owner
            .borrow()
            .view
            .logical_action_focus_target()
            .unwrap_or_default()
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(ContentRole::Button, &self.label);
        s.disabled = !self.active();
        s
    }
    fn bubble_handled_event(&self, event: &ContentEvent) -> bool {
        matches!(event.routing_event().as_ref(), ContentEvent::PointerMove(_))
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        let mut o = self.owner.borrow_mut();
        if matches!(event, ContentEvent::Cancel) {
            o.view.cancel();
            return Default::default();
        }
        if !o.available_action() {
            return Default::default();
        }
        let mut r = ContentResponse::default();
        match event {
            ContentEvent::PointerMove(p) => {
                o.view.pointer_move_action(*p);
                r.changed = true;
            }
            ContentEvent::PointerDown(p) => {
                r.consumed = o.view.pointer_down_action(*p);
                r.capture_pointer = r.consumed;
                r.changed = r.consumed;
            }
            ContentEvent::PointerUp(p) => {
                let ToastOwner { model, view, .. } = &mut *o;
                r.activated = view.pointer_up_action(model, *p);
                r.consumed = true;
                r.changed = true;
            }
            ContentEvent::Key { key, down } => {
                let ToastOwner { model, view, .. } = &mut *o;
                r.activated = view.key_action(model, *key, *down);
                r.consumed = matches!(key, ControlKey::Space | ControlKey::Enter);
                r.changed = r.consumed;
            }
            _ => {}
        }
        if r.activated {
            o.revoke();
            o.action_activated = true;
            o.activated_action_id = Some(self.action_id);
        }
        r
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        let mut o = self.owner.borrow_mut();
        if part.is_some() || !matches!(action, AccessibilityAction::Press) || !o.available_action()
        {
            return Default::default();
        }
        let ToastOwner { model, view, .. } = &mut *o;
        let activated = view.activate_action(model);
        if activated {
            o.revoke();
            o.action_activated = true;
            o.activated_action_id = Some(self.action_id);
        }
        ContentResponse {
            consumed: activated,
            changed: activated,
            activated,
            ..Default::default()
        }
    }
}

#[derive(Debug)]
struct BannerOwner {
    arranged: bool,
    model: Banner,
    view: BannerView,
    window_active: bool,
    runnable: bool,
    dismissed_action: bool,
    exposure: Exposure,
}
impl BannerOwner {
    fn available(&self) -> bool {
        self.window_active
            && self.runnable
            && self.model.visible
            && self.model.dismissible
            && !self.exposure.pending()
            && self.view.focus_target().is_some()
    }
    fn revoke(&mut self) {
        self.arranged = false;
        self.dismissed_action = false;
        self.exposure.revoke();
        self.view.cancel();
        self.view.invalidate_geometry();
    }
}
/// Passive message Group containing the original View and one fixed Dismiss proxy.
#[derive(Debug)]
pub struct BannerContent {
    name: String,
    expected_action_id: ComponentId,
    owner: Rc<RefCell<BannerOwner>>,
    children: Vec<Content>,
}
impl BannerContent {
    pub fn new(
        name: impl Into<String>,
        model: Banner,
        dismiss_id: ComponentId,
    ) -> Result<Self, CompositionError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        let owner = Rc::new(RefCell::new(BannerOwner {
            arranged: false,
            model,
            view: BannerView::default(),
            window_active: true,
            runnable: false,
            dismissed_action: false,
            exposure: Exposure::default(),
        }));
        Ok(Self {
            name,
            expected_action_id: dismiss_id,
            children: vec![Content::new(
                dismiss_id,
                BannerProxy {
                    owner: owner.clone(),
                },
            )],
            owner,
        })
    }
    pub fn model(&self) -> Ref<'_, Banner> {
        Ref::map(self.owner.borrow(), |o| &o.model)
    }
    pub fn layout(&self) -> ViewLayout {
        self.owner.borrow().view.layout()
    }
    pub fn set_metadata(&mut self, name: impl Into<String>) -> Result<(), CompositionError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        self.validate()?;
        self.name = name;
        Ok(())
    }
    fn intact(&self) -> bool {
        self.children.len() == 1
            && self.children.first().is_some_and(|c| {
                c.id == self.expected_action_id
                    && c.component::<BannerProxy>()
                        .is_some_and(|p| Rc::ptr_eq(&p.owner, &self.owner))
            })
    }
}
impl Component for BannerContent {
    fn host_reveal_passthrough(&self) -> bool {
        // The original View derives its action slot only from width, height and
        // text metrics. Arrange forwards the same ancestor clip to the fixed
        // proxy; scrolling translates both without introducing a local clip.
        self.intact() && self.owner.borrow().arranged
    }

    fn validate(&self) -> Result<(), CompositionError> {
        if !self.intact() {
            return Err(CompositionError::InvalidSlotCount);
        }
        if self.name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        Ok(())
    }
    fn active(&self) -> bool {
        self.intact() && self.owner.borrow().model.visible
    }
    fn fixed_slots(&self) -> bool {
        true
    }
    fn paints_children(&self) -> bool {
        true
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.owner.borrow_mut().arranged = false;
        if !self.intact() {
            return MeasuredChild::new(Size::default());
        }
        let o = self.owner.borrow();
        MeasuredChild::new(BannerView::measure(
            &mut FrameTextAdapter(text, None, true),
            &o.model.message,
            available.width,
            o.model.dismissible,
            proposal::TextRole::UiBody,
        ))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.owner.borrow_mut().arranged = false;
        if !self.intact() {
            return;
        }
        let action = {
            let mut o = self.owner.borrow_mut();
            let BannerOwner { model, view, .. } = &mut *o;
            view.prepare(
                &mut FrameTextAdapter(text, None, true),
                model,
                frame,
                Some(clip),
                proposal::TextRole::UiBody,
            );
            view.logical_focus_target().unwrap_or_default()
        };
        self.children[0].arrange(text, action, clip);
        self.owner.borrow_mut().arranged = !frame.is_empty();
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        _frame: Rect,
        _clip: Rect,
        theme: ContentTheme,
    ) {
        if !self.intact() {
            return;
        }
        let mut o = self.owner.borrow_mut();
        let BannerOwner { model, view, .. } = &mut *o;
        view.set_surface(theme.surface())
            .expect("canonical inherited Surface");
        view.paint_prepared(
            scene,
            &mut FrameTextAdapter(text, None, true),
            model,
            theme.palette,
        );
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(ContentRole::Group, &self.name);
        s.description = Some(self.owner.borrow().model.message.clone());
        s
    }
    fn window_active_changed(&mut self, active: bool) {
        let mut o = self.owner.borrow_mut();
        if !active {
            o.revoke();
        }
        o.window_active = active;
        o.view.set_window_active(active);
    }
    fn presentation_runnable_changed(&mut self, runnable: bool) {
        let mut o = self.owner.borrow_mut();
        if !runnable && o.runnable && o.model.visible {
            o.revoke();
        }
        o.runnable = runnable;
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            let mut o = self.owner.borrow_mut();
            o.runnable = false;
            o.revoke();
        }
    }
}
#[derive(Debug)]
struct BannerProxy {
    owner: Rc<RefCell<BannerOwner>>,
}
impl Component for BannerProxy {
    fn rectangular_input_geometry(&self) -> bool {
        // The original View supplies the full logical action rectangle and
        // clips its ButtonModel hit target with the forwarded ancestor Rect.
        // This grants ordinary rectangular input, not curve or prepared effects.
        true
    }

    fn active(&self) -> bool {
        self.owner.borrow().available()
    }
    fn focusable(&self) -> bool {
        self.active()
    }
    fn measure(&mut self, _text: &mut dyn ButtonTextRenderer, _available: Size) -> MeasuredChild {
        MeasuredChild::new(Size::default())
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        let mut o = self.owner.borrow_mut();
        let focused = focused && o.available();
        o.view.focus_dismiss(focused, visible);
    }
    fn semantic_frame(&self, _frame: Rect) -> Rect {
        self.owner
            .borrow()
            .view
            .logical_focus_target()
            .unwrap_or_default()
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(ContentRole::Button, "Dismiss");
        s.disabled = !self.active();
        s
    }
    fn bubble_handled_event(&self, event: &ContentEvent) -> bool {
        matches!(event.routing_event().as_ref(), ContentEvent::PointerMove(_))
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        let mut o = self.owner.borrow_mut();
        if matches!(event, ContentEvent::Cancel) {
            o.view.cancel();
            return Default::default();
        }
        if !o.available() {
            return Default::default();
        }
        let mut r = ContentResponse::default();
        match event {
            ContentEvent::PointerMove(p) => {
                o.view.pointer_move_button(*p);
                r.changed = true;
            }
            ContentEvent::PointerDown(p) => {
                r.consumed = o.view.pointer_down(*p);
                r.capture_pointer = r.consumed;
                r.changed = r.consumed;
            }
            ContentEvent::PointerUp(p) => {
                let BannerOwner { model, view, .. } = &mut *o;
                r.activated = view.pointer_up(model, *p);
                r.consumed = true;
                r.changed = true;
            }
            ContentEvent::Key { key, down } => {
                let BannerOwner { model, view, .. } = &mut *o;
                r.activated = view.key(model, *key, *down);
                r.consumed = matches!(key, ControlKey::Space | ControlKey::Enter);
                r.changed = r.consumed;
            }
            _ => {}
        }
        if r.activated {
            o.revoke();
            o.dismissed_action = true;
        }
        r
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        let mut o = self.owner.borrow_mut();
        if part.is_some() || !matches!(action, AccessibilityAction::Press) || !o.available() {
            return Default::default();
        }
        let BannerOwner { model, view, .. } = &mut *o;
        let activated = view.activate_dismiss(model);
        if activated {
            o.revoke();
            o.dismissed_action = true;
        }
        ContentResponse {
            consumed: activated,
            changed: activated,
            activated,
            ..Default::default()
        }
    }
}

fn visit(node: &Content, f: &mut impl FnMut(&Content)) {
    f(node);
    for c in node.component.children() {
        visit(c, f);
    }
}
fn visit_mut(node: &mut Content, f: &mut impl FnMut(&mut Content)) {
    f(node);
    if let Some(children) = node.component.children_mut() {
        for c in children {
            visit_mut(c, f);
        }
    }
}
pub(super) fn clear_samples(node: &mut Content) {
    visit_mut(node, &mut |n| {
        if let Some(t) = n.component_mut::<ToastContent>() {
            t.owner.borrow_mut().clear_sample();
        }
    });
}
pub(super) fn authorized_action(node: &Content, target: ComponentId) -> bool {
    fn check(n: &Content, target: ComponentId, ancestors: bool) -> Option<bool> {
        let active = ancestors && n.component.active();
        if let Some(t) = n.component::<ToastContent>()
            && (t.expected_action_id == target
                || t.secondary_action
                    .as_ref()
                    .is_some_and(|(id, _)| *id == target))
        {
            let o = t.owner.borrow();
            let target_authorized = if t.expected_action_id == target {
                o.dismissed_action
            } else {
                o.activated_action_id == Some(target)
            };
            return Some(
                ancestors
                    && t.intact()
                    && o.window_active
                    && (target_authorized
                        || active && o.runnable && !o.exposure.pending() && o.model.visible),
            );
        }
        if let Some(t) = n.component::<BannerContent>()
            && t.expected_action_id == target
        {
            let o = t.owner.borrow();
            return Some(
                ancestors
                    && t.intact()
                    && o.window_active
                    && (o.dismissed_action
                        || active
                            && o.runnable
                            && !o.exposure.pending()
                            && o.model.visible
                            && o.model.dismissible),
            );
        }
        n.component
            .children()
            .iter()
            .find_map(|c| check(c, target, active))
    }
    check(node, target, true).unwrap_or(true)
}
impl ContentHost {
    pub(super) fn preflight_notice_structures(&self) -> Result<(), CompositionError> {
        let mut result = Ok(());
        visit(&self.root, &mut |n| {
            if let Some(t) = n.component::<ToastContent>() {
                result = result.and(t.validate());
            }
            if let Some(t) = n.component::<BannerContent>() {
                result = result.and(t.validate());
            }
        });
        result
    }
    pub(super) fn publish_notice_exposures(&mut self) -> Result<(), CompositionError> {
        enum NoticeMountReservation {
            Single(Option<u64>),
            Pair(Option<(u64, u64)>),
        }
        let mut mounts = Vec::new();
        let mut result = Ok(());
        visit(&self.root, &mut |n| {
            if let Some(t) = n.component::<ToastContent>() {
                let o = t.owner.borrow();
                let has_target = o.view.focus_target().is_some()
                    || (t.secondary_action.is_some() && o.view.action_focus_target().is_some());
                if o.runnable
                    && o.window_active
                    && o.model.visible
                    && has_target
                    && o.exposure.pending()
                {
                    if t.secondary_action.is_some() {
                        match o.exposure.reserve() {
                            Ok(Some(m0)) => match actions::try_next_mount() {
                                Ok(m1) => mounts
                                    .push((n.id, NoticeMountReservation::Pair(Some((m0, m1))))),
                                Err(e) => result = Err(e),
                            },
                            Ok(None) => mounts.push((n.id, NoticeMountReservation::Pair(None))),
                            Err(e) => result = Err(e),
                        }
                    } else {
                        match o.exposure.reserve() {
                            Ok(m) => mounts.push((n.id, NoticeMountReservation::Single(m))),
                            Err(e) => result = Err(e),
                        }
                    }
                }
            }
            if let Some(t) = n.component::<BannerContent>() {
                let o = t.owner.borrow();
                if o.runnable
                    && o.window_active
                    && o.model.visible
                    && o.model.dismissible
                    && o.view.focus_target().is_some()
                    && o.exposure.pending()
                {
                    match o.exposure.reserve() {
                        Ok(m) => mounts.push((n.id, NoticeMountReservation::Single(m))),
                        Err(e) => result = Err(e),
                    }
                }
            }
        });
        result?;
        for (id, mount) in mounts {
            let n = self.root.find_mut(id).unwrap();
            if let Some(t) = n.component_mut::<ToastContent>() {
                match mount {
                    NoticeMountReservation::Single(m) => {
                        if let Some(m) = m {
                            t.children[0].mount = m;
                        }
                    }
                    NoticeMountReservation::Pair(pair) => {
                        if let Some((m0, m1)) = pair {
                            t.children[0].mount = m0;
                            t.children[1].mount = m1;
                        }
                    }
                }
                t.owner.borrow_mut().exposure.published();
            }
            if let Some(t) = n.component_mut::<BannerContent>() {
                if let NoticeMountReservation::Single(Some(m)) = mount {
                    t.children[0].mount = m;
                }
                t.owner.borrow_mut().exposure.published();
            }
        }
        Ok(())
    }
    // One frame-local sample, all owners validated read-only before any advance.
    pub(super) fn advance_notices(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<(), CompositionError> {
        let now = text.motion_context().map(|m| m.now);
        let mut error = None;
        visit(&self.root, &mut |n| {
            if let Some(t) = n.component::<ToastContent>() {
                let o = t.owner.borrow();
                if o.runnable && o.window_active && o.model.visible && !o.model.paused {
                    if now.is_none() {
                        error = Some(CompositionError::MissingNoticeClock(n.id));
                    } else if o.last.is_some_and(|last| now.unwrap() < last) {
                        error = Some(CompositionError::NoticeClockWentBackwards(n.id));
                    }
                }
            }
        });
        if let Some(e) = error {
            clear_samples(&mut self.root);
            self.dirty = false;
            return Err(e);
        }
        let mut request = false;
        visit_mut(&mut self.root, &mut |n| {
            if let Some(t) = n.component_mut::<ToastContent>() {
                let mut o = t.owner.borrow_mut();
                if !o.runnable || !o.window_active || !o.model.visible || o.model.paused {
                    o.clear_sample();
                    return;
                }
                let now = now.expect("all runnable notice clocks validated");
                let elapsed = o
                    .last
                    .map_or(Duration::ZERO, |last| now - last)
                    .saturating_add(o.fraction);
                let ms = elapsed.as_millis().min(u32::MAX as u128) as u32;
                o.last = Some(now);
                o.fraction = if elapsed.as_millis() > u32::MAX as u128 {
                    Duration::ZERO
                } else {
                    elapsed - Duration::from_millis(ms as u64)
                };
                let ToastOwner { model, view, .. } = &mut *o;
                view.advance(model, ms);
                if !o.model.visible {
                    o.revoke();
                } else if o.model.remaining_ms() > 0 {
                    request = true;
                }
            }
        });
        if request {
            text.request_animation_frame();
        }
        Ok(())
    }
    fn update_toast(
        &mut self,
        id: ComponentId,
        model: Toast,
        force: bool,
    ) -> Result<(), CompositionError> {
        enum ReservedToastMounts {
            One(u64),
            Two(actions::MountRange),
        }
        self.root.ids(&mut BTreeSet::new())?;
        let t = self
            .root
            .find(id)
            .ok_or(CompositionError::MissingId(id))?
            .component::<ToastContent>()
            .ok_or(CompositionError::InvalidNotice(id))?;
        if !force && *t.model() == model {
            return Ok(());
        }
        let secondary_id = t.secondary_action.as_ref().map(|(id, _)| *id);
        let reserved = if secondary_id.is_some() {
            ReservedToastMounts::Two(
                actions::reserve_mounts(2).ok_or(CompositionError::MountExhausted)?,
            )
        } else {
            ReservedToastMounts::One(actions::try_next_mount()?)
        };
        let action_id = t.expected_action_id;
        if let Some(secondary_id) = secondary_id {
            self.cancel_subtree(secondary_id);
        }
        self.cancel_subtree(action_id);
        let t = self
            .root
            .find_mut(id)
            .unwrap()
            .component_mut::<ToastContent>()
            .unwrap();
        {
            let mut o = t.owner.borrow_mut();
            o.model = model;
            o.revoke();
            o.action_activated = false;
            o.exposure.replaced();
        }
        match reserved {
            ReservedToastMounts::One(mount) => t.children[0].mount = mount,
            ReservedToastMounts::Two(mut range) => {
                t.children[0].mount = range.take();
                t.children[1].mount = range.take();
            }
        }
        self.dirty = true;
        Ok(())
    }
    fn update_banner(
        &mut self,
        id: ComponentId,
        model: Banner,
        force: bool,
    ) -> Result<(), CompositionError> {
        self.root.ids(&mut BTreeSet::new())?;
        let t = self
            .root
            .find(id)
            .ok_or(CompositionError::MissingId(id))?
            .component::<BannerContent>()
            .ok_or(CompositionError::InvalidNotice(id))?;
        if !force && *t.model() == model {
            return Ok(());
        }
        let mount = actions::try_next_mount()?;
        let action_id = t.expected_action_id;
        self.cancel_subtree(action_id);
        let t = self
            .root
            .find_mut(id)
            .unwrap()
            .component_mut::<BannerContent>()
            .unwrap();
        {
            let mut o = t.owner.borrow_mut();
            o.model = model;
            o.revoke();
            o.exposure.replaced();
        }
        t.children[0].mount = mount;
        self.dirty = true;
        Ok(())
    }
    pub fn show_toast(
        &mut self,
        id: ComponentId,
        message: impl Into<String>,
        tone: NoticeTone,
        duration_ms: u32,
    ) -> Result<(), CompositionError> {
        self.update_toast(id, Toast::new(message, tone, duration_ms), true)
    }
    pub fn set_toast_visible(
        &mut self,
        id: ComponentId,
        visible: bool,
    ) -> Result<(), CompositionError> {
        let mut model = self
            .root
            .find(id)
            .ok_or(CompositionError::MissingId(id))?
            .component::<ToastContent>()
            .ok_or(CompositionError::InvalidNotice(id))?
            .model()
            .clone();
        model.visible = visible;
        self.update_toast(id, model, false)
    }
    pub fn set_toast_paused(
        &mut self,
        id: ComponentId,
        paused: bool,
    ) -> Result<(), CompositionError> {
        self.root.ids(&mut BTreeSet::new())?;
        let t = self
            .root
            .find_mut(id)
            .ok_or(CompositionError::MissingId(id))?
            .component_mut::<ToastContent>()
            .ok_or(CompositionError::InvalidNotice(id))?;
        let mut o = t.owner.borrow_mut();
        if o.model.paused == paused {
            return Ok(());
        }
        o.model.paused = paused;
        o.clear_sample();
        self.dirty = true;
        Ok(())
    }
    pub fn dismiss_toast(&mut self, id: ComponentId) -> Result<(), CompositionError> {
        let mut model = self
            .root
            .find(id)
            .ok_or(CompositionError::MissingId(id))?
            .component::<ToastContent>()
            .ok_or(CompositionError::InvalidNotice(id))?
            .model()
            .clone();
        model.dismiss();
        self.update_toast(id, model, false)
    }
    pub fn replace_banner(
        &mut self,
        id: ComponentId,
        model: Banner,
    ) -> Result<(), CompositionError> {
        self.update_banner(id, model, true)
    }
}

pub(super) fn hide_subtree(node: &mut Content) {
    visit_mut(node, &mut |n| {
        if let Some(t) = n.component_mut::<ToastContent>() {
            t.owner.borrow_mut().revoke();
        }
        if let Some(t) = n.component_mut::<BannerContent>() {
            t.owner.borrow_mut().revoke();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Text;
    impl ButtonTextRenderer for Text {
        fn motion_context(&self) -> Option<ControlMotionContext> {
            Some(ControlMotionContext {
                now: Duration::ZERO,
                reduced_motion: true,
            })
        }
        fn measure(&mut self, _: &str, _: proposal::TextRole, w: f32) -> Size {
            Size::new(w.min(80.), 18.)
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
    const T: ComponentId = ComponentId(790);
    const A: ComponentId = ComponentId(791);
    fn host() -> ContentHost {
        let mut h = ContentHost::new(Content::new(
            T,
            ToastContent::new("Toast", Toast::new("Saved", NoticeTone::Info, 1000), A).unwrap(),
        ))
        .unwrap();
        paint(&mut h).unwrap();
        h
    }
    fn paint(h: &mut ContentHost) -> Result<(), CompositionError> {
        let f = Rect::new(0., 0., 360., 200.);
        h.render(
            &mut Scene::new(),
            &mut Text,
            f,
            f,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
    }
    fn calls(h: &ContentHost) -> usize {
        h.get(T)
            .unwrap()
            .component::<ToastContent>()
            .unwrap()
            .owner
            .borrow()
            .hover_calls
    }
    #[test]
    fn notice_actions_reveal_and_dismiss_in_rectangular_scroll() {
        for toast in [true, false] {
            let notice = if toast {
                Content::new(
                    T,
                    ToastContent::new("Toast", Toast::new("Saved", NoticeTone::Info, 5000), A)
                        .unwrap(),
                )
            } else {
                Content::new(
                    T,
                    BannerContent::new(
                        "Banner",
                        Banner {
                            message: "Saved".into(),
                            tone: NoticeTone::Info,
                            dismissible: true,
                            visible: true,
                        },
                        A,
                    )
                    .unwrap(),
                )
            };
            let mut h = ContentHost::new(Content::new(
                ComponentId(792),
                ScrollContent::new(ScrollArea::default(), notice),
            ))
            .unwrap();
            h.set_action_events(true);
            paint(&mut h).unwrap();
            let original = h.get(A).unwrap().frame();
            // The real dismiss action remains partly visible, but must scroll
            // to expose its last four pixels before focus/activation.
            let frame = Rect::new(0., 0., 360., original.max_y() - 4.);
            h.render(
                &mut Scene::new(),
                &mut Text,
                frame,
                frame,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
            assert!(h.get(A).unwrap().visible().is_some());
            assert!(h.focus(Some(A), true), "toast={toast}");
            h.render(
                &mut Scene::new(),
                &mut Text,
                frame,
                frame,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
            let moved = h.get(A).unwrap().frame();
            assert!(
                moved.min_y() < original.min_y(),
                "toast={toast}: {original:?} -> {moved:?}"
            );
            assert_eq!(h.get(A).unwrap().visible(), Some(moved));
            let view_action = if toast {
                h.get(T)
                    .unwrap()
                    .component::<ToastContent>()
                    .unwrap()
                    .owner
                    .borrow()
                    .view
                    .logical_focus_target()
            } else {
                h.get(T)
                    .unwrap()
                    .component::<BannerContent>()
                    .unwrap()
                    .owner
                    .borrow()
                    .view
                    .logical_focus_target()
            };
            assert_eq!(view_action, Some(moved));
            assert!(
                h.accessibility_action(A, None, AccessibilityAction::Press)
                    .activated
            );
            assert!(h.drain_actions().iter().any(|a| a.target == A));
            let visible = if toast {
                h.get(T)
                    .unwrap()
                    .component::<ToastContent>()
                    .unwrap()
                    .model()
                    .visible
            } else {
                h.get(T)
                    .unwrap()
                    .component::<BannerContent>()
                    .unwrap()
                    .model()
                    .visible
            };
            assert!(!visible);
        }
    }
    #[test]
    fn original_hover_once_ordinary_exit_and_captured_route_from() {
        let mut h = host();
        let p = h.get(A).unwrap().frame().center();
        let outside = Point::new(800., 800.);
        h.event(&ContentEvent::PointerMove(p));
        assert_eq!(calls(&h), 1);
        h.event(&ContentEvent::PointerMove(outside));
        assert_eq!(calls(&h), 2);
        h.event(&ContentEvent::PointerDown(p));
        assert_eq!(calls(&h), 2);
        assert_eq!(h.pointer_capture().map(|v| v.0), Some(A));
        h.event(&ContentEvent::PointerMove(p));
        assert_eq!(calls(&h), 3);
        h.event(&ContentEvent::PointerMove(outside));
        assert_eq!(calls(&h), 4);
        let pointer = PointerEvent {
            position: p,
            phase: PointerPhase::Move,
            button: None,
            modifiers: Default::default(),
            click_count: 0,
        };
        h.event(&ContentEvent::Pointer(pointer));
        assert_eq!(calls(&h), 5);
    }
    #[test]
    fn allocation_failure_before_cancel_and_recovery_pending() {
        let mut h = host();
        let p = h.get(A).unwrap().frame().center();
        let old = h.semantic_mount(A);
        h.event(&ContentEvent::PointerDown(p));
        let capture = h.pointer_capture();
        actions::FAIL_MOUNT.with(|f| f.set(true));
        let result = h.show_toast(T, "New", NoticeTone::Warning, 5000);
        actions::FAIL_MOUNT.with(|f| f.set(false));
        assert_eq!(result, Err(CompositionError::MountExhausted));
        assert_eq!(capture, h.pointer_capture());
        assert_eq!(old, h.semantic_mount(A));
        assert_eq!(
            h.get(T)
                .unwrap()
                .component::<ToastContent>()
                .unwrap()
                .model()
                .message,
            "Saved"
        );
        h.set_window_active(false);
        h.set_window_active(true);
        actions::FAIL_MOUNT.with(|f| f.set(true));
        let result = paint(&mut h);
        actions::FAIL_MOUNT.with(|f| f.set(false));
        assert_eq!(result, Err(CompositionError::MountExhausted));
        assert!(h.semantic_mount(A).is_none());
        assert!(!h.focus(Some(A), true));
        paint(&mut h).unwrap();
        assert_ne!(h.semantic_mount(A), old);
    }
    #[derive(Debug)]
    struct RetainedExit {
        active: bool,
        children: Vec<Content>,
        paints: usize,
    }
    impl Component for RetainedExit {
        fn active(&self) -> bool {
            self.active
        }
        fn paints_children(&self) -> bool {
            true
        }
        fn overlay_presented(&self) -> bool {
            true
        }
        fn children(&self) -> &[Content] {
            &self.children
        }
        fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
            Some(&mut self.children)
        }
        fn measure(&mut self, _: &mut dyn ButtonTextRenderer, size: Size) -> MeasuredChild {
            MeasuredChild::new(size)
        }
        fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
            self.children[0].measure(text, frame.size);
            self.children[0].arrange(text, frame, clip);
        }
        fn paint_overlay(
            &mut self,
            scene: &mut Scene,
            text: &mut dyn ButtonTextRenderer,
            _: Rect,
            _: Rect,
            theme: ContentTheme,
        ) {
            self.paints += 1;
            self.children[0].paint(scene, text, theme);
        }
    }
    #[test]
    fn retained_exit_paint_does_not_extend_clock_or_actions() {
        let mut h = ContentHost::new(Content::new(
            ComponentId(799),
            RetainedExit {
                active: true,
                paints: 0,
                children: vec![Content::new(
                    T,
                    ToastContent::new("Toast", Toast::new("Saved", NoticeTone::Info, 1000), A)
                        .unwrap(),
                )],
            },
        ))
        .unwrap();
        paint(&mut h).unwrap();
        h.root.component_mut::<RetainedExit>().unwrap().active = false;
        paint(&mut h).unwrap();
        assert_eq!(h.root.component::<RetainedExit>().unwrap().paints, 2);
        assert!(!h.animation_frame_requested());
        assert!(h.semantic_mount(A).is_none());
        let t = h.get(T).unwrap().component::<ToastContent>().unwrap();
        assert!(t.owner.borrow().last.is_none());
        assert_eq!(t.model().remaining_ms(), 1000);
    }
}
