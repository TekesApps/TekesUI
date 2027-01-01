//! 自定义 NSView：背衬层是 CAMetalLayer，负责输入事件的规整、尺寸与缩放同步、按需重绘。
//!
//! 设计见 docs/platform-boundary.md 的“帧节奏”与“实时缩放”两节。要点：
//! - 空闲时没有任何定时器或 display link；只有 AppKit 因 `setNeedsDisplay` 调 `updateLayer`
//!   或因尺寸变化调 `setFrameSize:` 时才投递事件。
//! - 尺寸变化在 `setFrameSize:` 里同步投递 `Resized` 和 `Redraw`，不等下一个显示周期。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSDragOperation, NSDraggingDestination, NSDraggingInfo, NSEvent, NSEventType, NSMenuItem,
    NSMenuItemValidation, NSPasteboard, NSTextInputClient, NSTrackingArea, NSTrackingAreaOptions,
    NSView, NSViewLayerContentsPlacement, NSViewLayerContentsRedrawPolicy,
};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSObjectNSDelayedPerforming, NSObjectNSThreadPerformAdditions,
    NSObjectProtocol, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize,
};
use objc2_quartz_core::{
    CACurrentMediaTime, CADisplayLink, CAFrameRateRange, CALayer, CAMetalDisplayLink,
    CAMetalDisplayLinkDelegate, CAMetalDisplayLinkUpdate, CAMetalLayer,
};

use crate::event::{
    AnimationFrame, Event, KeyEvent, KeyEventKind, Modifiers, MouseButton, MouseEvent,
    MouseEventKind, Point, ScrollEvent, ScrollPhase, Size, Vec2,
};
use crate::shared::{GeometryState, Shared};

/// Coalesces bursts of `mouseMoved:` events within a single runloop cycle while
/// preserving exact latest pointer coordinates and strict ordering before any
/// click, drag, enter/exit, scroll, key, or draw event.
#[derive(Debug, Default)]
pub(crate) struct MouseMoveCoalescer {
    pending: Option<MouseEvent>,
    flush_scheduled: bool,
}

impl MouseMoveCoalescer {
    pub(crate) fn push(&mut self, event: MouseEvent) -> bool {
        self.pending = Some(event);
        if !self.flush_scheduled {
            self.flush_scheduled = true;
            true
        } else {
            false
        }
    }

    pub(crate) fn take(&mut self) -> Option<MouseEvent> {
        self.pending.take()
    }

    pub(crate) fn flush_scheduled_callback(&mut self) -> Option<MouseEvent> {
        self.flush_scheduled = false;
        self.pending.take()
    }

    pub(crate) fn clear(&mut self) {
        self.pending = None;
        self.flush_scheduled = false;
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct AccessibilityDiff {
    pub(crate) structural: bool,
    pub(crate) focus_changed: bool,
    pub(crate) value_changed: Vec<crate::accessibility::AccessibilityKey>,
    pub(crate) selection_changed: Vec<crate::accessibility::AccessibilityKey>,
}

/// Computes the O(N) accessibility diff between `previous` and `nodes` snapshots.
pub(crate) fn compute_accessibility_diff(
    nodes: &[crate::accessibility::AccessibilityNode],
    previous: &[crate::accessibility::AccessibilityNode],
) -> AccessibilityDiff {
    let structural = is_structural_accessibility_change(nodes, previous);
    let focus_changed = nodes.iter().find(|n| n.focused).map(|n| n.key)
        != previous.iter().find(|n| n.focused).map(|n| n.key);
    let previous_by_key: HashMap<
        crate::accessibility::AccessibilityKey,
        &crate::accessibility::AccessibilityNode,
    > = previous.iter().map(|node| (node.key, node)).collect();
    let mut value_changed = Vec::new();
    let mut selection_changed = Vec::new();
    for node in nodes {
        if let Some(&old) = previous_by_key.get(&node.key) {
            if old.value != node.value
                || old.selected != node.selected
                || (matches!(
                    node.role,
                    crate::accessibility::AccessibilityRole::Slider(_)
                ) && old.role != node.role)
            {
                value_changed.push(node.key);
            }
            if old.text_selection != node.text_selection {
                selection_changed.push(node.key);
            }
        }
    }
    AccessibilityDiff {
        structural,
        focus_changed,
        value_changed,
        selection_changed,
    }
}

#[derive(Debug)]
pub(crate) struct ViewIvars {
    pub(crate) shared: Weak<Shared>,
    text_keys: RefCell<crate::text_key::TextKeyTracker>,
    external_enabled: Cell<bool>,
    external_accepted: Cell<bool>,
    layer: RefCell<Option<Retained<CAMetalLayer>>>,
    tracking_area: RefCell<Option<Retained<NSTrackingArea>>>,
    cursor_regions: RefCell<Vec<crate::CursorRegion>>,
    last_cursor_icon: Cell<Option<Option<crate::CursorIcon>>>,
    mouse_move_coalescer: RefCell<MouseMoveCoalescer>,
    /// 按需创建的显示链接。创建后一直存在，不跑的时候是暂停状态（`isPaused`），
    /// 窗口关闭或应用结束时 invalidate（它强引用 target，也就是这个视图）。
    link: RefCell<Option<Retained<CADisplayLink>>>,
    metal_link: RefCell<Option<Retained<CAMetalDisplayLink>>>,
    metal_start_pending: Cell<bool>,
    last_animation_end: Cell<f64>,
    yield_next_animation_tick: Cell<bool>,
    live_resizing: Cell<bool>,
    vibrant: Cell<bool>,
    pub(crate) scrolling_active: Cell<bool>,
    scroll_settle_scheduled: Cell<bool>,
    cursor_tracking_dirty: Cell<bool>,
}

define_class!(
    // SAFETY: 父类 NSView 没有额外的子类化要求，TekesView 不实现 Drop。
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ViewIvars]
    #[derive(Debug)]
    pub(crate) struct TekesView;

    // SAFETY: NSObjectProtocol 没有安全要求。
    unsafe impl NSObjectProtocol for TekesView {}

    // SAFETY: AppKit supplies the current dragging session on the main thread.
    // Only copy is offered. No source item is moved or removed.
    unsafe impl NSDraggingDestination for TekesView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            crate::ffi_boundary("TekesView::draggingEntered:", || self.drag_operation(sender))
        }
        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            crate::ffi_boundary("TekesView::draggingUpdated:", || self.drag_operation(sender))
        }
        #[unsafe(method(prepareForDragOperation:))]
        fn prepare_for_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            crate::ffi_boundary("TekesView::prepareForDragOperation:", || {
                self.drag_operation(sender) == NSDragOperation::Copy
            })
        }
        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            crate::ffi_boundary("TekesView::performDragOperation:", || {
                let Some(position) = self.drag_target(sender) else { return false };
                self.deliver_external(Some(position), &sender.draggingPasteboard())
            })
        }
    }

    // SAFETY: required NSTextInputClient methods use AppKit's exact ABI. Rust owns
    // document state; native callbacks only dispatch edits or query a published copy.
    #[allow(non_snake_case)]
    unsafe impl NSTextInputClient for TekesView {
        #[unsafe(method(insertText:replacementRange:))]
        unsafe fn insertText_replacementRange(&self,string:&objc2::runtime::AnyObject,replacement:objc2_foundation::NSRange) {
            crate::ffi_boundary("TekesView::insertText:replacementRange:", || {
                self.note_text_callback(false);
                if let Some(shared) = self.shared() {
                    shared.dispatch(Event::TextCommit{text:input_string(string),replacement:input_range(replacement)});
                }
            });
        }
        #[unsafe(method(doCommandBySelector:))]
        unsafe fn doCommandBySelector(&self,selector:objc2::runtime::Sel) {
            crate::ffi_boundary("TekesView::doCommandBySelector:", || {
                self.note_text_callback(true);
                if let Some(command) = crate::event::TextEditCommand::from_objc_selector(
                    &selector.name().to_string_lossy(),
                ) && let Some(shared) = self.shared() {
                    shared.dispatch(Event::TextCommand(command));
                }
            });
        }
        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        unsafe fn setMarkedText_selectedRange_replacementRange(&self,string:&objc2::runtime::AnyObject,selection:objc2_foundation::NSRange,replacement:objc2_foundation::NSRange) {
            crate::ffi_boundary("TekesView::setMarkedText:selectedRange:replacementRange:", || {
                self.note_text_callback(false);
                if let Some(shared) = self.shared() {
                    shared.dispatch(Event::TextPreedit{text:input_string(string),clauses:input_clauses(string),selection:selection.location..selection.location.saturating_add(selection.length),replacement:input_range(replacement)});
                }
            });
        }
        #[unsafe(method(unmarkText))]
        fn unmarkText(&self) {
            crate::ffi_boundary("TekesView::unmarkText", || {
                self.note_text_callback(false);
                if let Some(shared) = self.shared() {
                    shared.dispatch(Event::TextUnmark);
                }
            });
        }
        #[unsafe(method(selectedRange))]
        fn selectedRange(&self)->objc2_foundation::NSRange {
            crate::ffi_boundary("TekesView::selectedRange", || {
                self.shared().and_then(|s| s.text_input.borrow().as_ref().map(|s|native_range(s.selection.clone()))).unwrap_or(not_found())
            })
        }
        #[unsafe(method(markedRange))]
        fn markedRange(&self)->objc2_foundation::NSRange {
            crate::ffi_boundary("TekesView::markedRange", || {
                self.shared().and_then(|s| s.text_input.borrow().as_ref().and_then(|s|s.marked.clone()).map(native_range)).unwrap_or(not_found())
            })
        }
        #[unsafe(method(hasMarkedText))]
        fn hasMarkedText(&self)->bool {
            crate::ffi_boundary("TekesView::hasMarkedText", || {
                self.shared().is_some_and(|s| s.text_input.borrow().as_ref().is_some_and(|s|s.marked.is_some()))
            })
        }
        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        unsafe fn attributedSubstringForProposedRange_actualRange(&self,range:objc2_foundation::NSRange,actual:*mut objc2_foundation::NSRange)->Option<Retained<objc2_foundation::NSAttributedString>> {
            crate::ffi_boundary("TekesView::attributedSubstringForProposedRange:actualRange:", || {
                let shared = self.shared()?;
                let state = shared.text_input.borrow();
                let state = state.as_ref()?;
                if range.location == isize::MAX as usize {
                    return None;
                }
                let (start, end, slice) = crate::event::utf16_slice_clamped_expanding_surrogates(
                    &state.text,
                    range.location,
                    range.location.saturating_add(range.length),
                )?;
                if !actual.is_null() {
                    unsafe { *actual = objc2_foundation::NSRange::new(start, end - start); }
                }
                Some(objc2_foundation::NSAttributedString::initWithString(
                    objc2_foundation::NSAttributedString::alloc(),
                    &objc2_foundation::NSString::from_str(slice),
                ))
            })
        }
        #[unsafe(method_id(validAttributesForMarkedText))]
        fn validAttributesForMarkedText(&self)->Retained<NSArray<objc2_foundation::NSAttributedStringKey>> {
            crate::ffi_boundary("TekesView::validAttributesForMarkedText", || {
                unsafe {NSArray::from_slice(&[objc2_app_kit::NSMarkedClauseSegmentAttributeName,objc2_app_kit::NSUnderlineStyleAttributeName])}
            })
        }
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        unsafe fn firstRectForCharacterRange_actualRange(&self,_range:objc2_foundation::NSRange,actual:*mut objc2_foundation::NSRange)->NSRect {
            crate::ffi_boundary("TekesView::firstRectForCharacterRange:actualRange:", || {
                if !actual.is_null(){unsafe {*actual=not_found();}}
                let geometry = _range.location.checked_add(_range.length).and_then(|end| {
                    self.shared().and_then(|shared| shared.text_input.borrow().as_ref().and_then(|s| s.first_rect_for_range(_range.location..end)))
                });
                let Some((covered, origin, size)) = geometry else {return NSRect::ZERO;};
                if !actual.is_null(){unsafe {*actual=native_range(covered);}}
                let rect=NSRect::new(objc2_foundation::NSPoint::new(origin.x,origin.y),NSSize::new(size.width,size.height));
                let rect=self.convertRect_toView(rect,None);self.window().map_or(rect,|w|w.convertRectToScreen(rect))
            })
        }
        #[unsafe(method(characterIndexForPoint:))]
        fn characterIndexForPoint(&self,point:objc2_foundation::NSPoint)->usize {
            crate::ffi_boundary("TekesView::characterIndexForPoint:", || {
                let p=self.window().map_or(point,|w|w.convertPointFromScreen(point));let p=self.convertPoint_fromView(p,None);
                self.shared().and_then(|shared| shared.text_input.borrow().as_ref().and_then(|s|s.character_index_for_point(Point{x:p.x,y:p.y}))).unwrap_or(isize::MAX as usize)
            })
        }
    }

    // SAFETY: QuartzCore's exact public delegate ABI. The display link is added
    // only to the main run loop; this MainThreadOnly view owns its weak delegate.
    #[allow(non_snake_case)]
    unsafe impl CAMetalDisplayLinkDelegate for TekesView {
        #[unsafe(method(metalDisplayLink:needsUpdate:))]
        fn metalDisplayLink_needsUpdate(&self, _link: &CAMetalDisplayLink, update: &CAMetalDisplayLinkUpdate) {
            crate::ffi_boundary("TekesView::metalDisplayLink:needsUpdate:", || {
                let callback_time = CACurrentMediaTime();
                // A handler may stop/invalidate the link during this callback.
                let _lifetime_guard = _link.retain();
                let Some(shared) = self.shared() else {
                    return;
                };
                shared.link_callbacks.set(shared.link_callbacks.get() + 1);
                let current = self.ivars().metal_link.borrow().clone();
                if !current.as_ref().is_some_and(|link| std::ptr::eq(&**link, _link)) { return; }
                if !shared.ready.get() || !shared.animating.get() || self.ivars().live_resizing.get() { return; }
                self.flush_pending_mouse_move();
                shared.animation_frames.set(shared.animation_frames.get() + 1);
                // Keep a missed callback from enlarging the nominal refresh budget.
                let hz = self.window().and_then(|w| w.screen()).map_or(60, |s| s.maximumFramesPerSecond()).clamp(1, 120);
                let interval = 1.0 / hz as f64;
                let target = update.targetPresentationTimestamp();
                let frame = AnimationFrame::new(target - interval, target, callback_time, interval)
                    .with_submission_deadline(update.targetTimestamp());
                shared.dispatch_metal_frame(frame, self.metal_layer(), update.drawable());
            });
        }
    }

    impl TekesView {

        #[unsafe(method_id(accessibilityHitTest:))]
        fn content_accessibility_hit_test(&self, point: NSPoint) -> Option<Retained<objc2::runtime::AnyObject>> {
            crate::ffi_boundary("TekesView::accessibilityHitTest:", || {
                let Some(shared) = self.shared() else {
                    return unsafe { msg_send![super(self), accessibilityHitTest: point] };
                };
                let snapshot = shared.content_geometry.borrow().clone();
                if let Some(snapshot) = snapshot.filter(|s| s.is_current())
                    && let Some(objects) = shared.objects()
                    && let Some(key) = {
                        let local = self.convertPoint_fromView(objects.window.convertPointFromScreen(point), None);
                        snapshot.hit_test(crate::event::Point { x: local.x, y: local.y })
                    }
                    && let Some(element) = shared.accessibility_elements.borrow().get(&key).cloned()
                {
                    Some(element.into())
                } else {
                    unsafe { msg_send![super(self), accessibilityHitTest: point] }
                }
            })
        }
        #[unsafe(method_id(accessibilityChildren))]
        fn accessibility_children(&self) -> Retained<objc2_foundation::NSArray> {
            crate::ffi_boundary("TekesView::accessibilityChildren", || {
                self.accessibility_children_snapshot()
            })
        }

        #[unsafe(method_id(accessibilityFocusedUIElement))]
        fn accessibility_focused_ui_element(&self) -> Retained<objc2::runtime::AnyObject> {
            crate::ffi_boundary("TekesView::accessibilityFocusedUIElement", || {
                let Some(shared) = self.shared() else {
                    return self.retain().into();
                };
                let authorized = shared
                    .content_geometry
                    .borrow()
                    .as_ref()
                    .is_none_or(|p| p.is_current());
                let focused_key = shared
                    .accessibility_nodes
                    .borrow()
                    .iter()
                    .find(|node| !shared.is_inactive_surface() && authorized && node.focused)
                    .map(|node| node.key);
                focused_key
                    .and_then(|key| shared.accessibility_elements.borrow().get(&key).cloned())
                    .map(Into::into)
                    .unwrap_or_else(|| self.retain().into())
            })
        }

        #[unsafe(method(tekesStartMetalLink))]
        fn start_metal_link_deferred(&self) {
            crate::ffi_boundary("TekesView::tekesStartMetalLink", || {
                self.ivars().metal_start_pending.set(false);
                let Some(shared) = self.shared() else {
                    return;
                };
                if !shared.is_inactive_surface() && shared.animating.get() && !self.ivars().live_resizing.get() {
                    if shared.can_dispatch_synchronously() {
                        self.start_metal_link_now();
                    } else {
                        self.schedule_metal_start();
                    }
                }
            });
        }

        #[unsafe(method(tekesCaretBlink))]
        fn caret_blink(&self) {
            crate::ffi_boundary("TekesView::tekesCaretBlink", || {
                let Some(shared) = self.shared() else {
                    return;
                };
                let active=shared.text_input.borrow().as_ref().is_some_and(|s|!s.read_only&&s.selection.is_empty());
                if active && !shared.is_inactive_surface() {
                    shared.dispatch(Event::CaretBlink);
                    self.schedule_caret_blink();
                } else {shared.caret_scheduled.set(false);}
            });
        }

        // ---- 视图属性 ----

        /// 左上角为原点，与引擎一致。AppKit 会据此把 convertPoint 的结果翻转好，
        /// 鼠标位置不需要手动 `height - y`。
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            crate::ffi_boundary("TekesView::isFlipped", || true)
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            crate::ffi_boundary("TekesView::hitTest:", || {
                let event = objc2_app_kit::NSApplication::sharedApplication(self.mtm()).currentEvent();
                self.toolbar_hit_target(point, event.as_deref()).or_else(|| {
                    // SAFETY: unchanged native hit testing for every other point.
                    unsafe { msg_send![super(self), hitTest: point] }
                })
            })
        }

        /// 默认整个视图不透明，让窗口服务器不必混合下层；启用 opt-in vibrancy 且未开启
        /// Reduce Transparency 时返回 false，允许下层 NSVisualEffectView 透过。
        #[unsafe(method(isOpaque))]
        fn is_opaque(&self) -> bool {
            crate::ffi_boundary("TekesView::isOpaque", || !self.ivars().vibrant.get())
        }

        #[unsafe(method(allowsVibrancy))]
        fn allows_vibrancy(&self) -> bool {
            crate::ffi_boundary("TekesView::allowsVibrancy", || self.ivars().vibrant.get())
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            crate::ffi_boundary("TekesView::acceptsFirstResponder", || true)
        }

        /// 窗口未激活时的第一次点击也送达视图，而不只是激活窗口。
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            crate::ffi_boundary("TekesView::acceptsFirstMouse:", || true)
        }

        // ---- 层 ----

        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            crate::ffi_boundary("TekesView::wantsUpdateLayer", || true)
        }

        #[unsafe(method_id(makeBackingLayer))]
        fn make_backing_layer(&self) -> Retained<CALayer> {
            crate::ffi_boundary("TekesView::makeBackingLayer", || {
                let layer = self
                    .shared()
                    .map(|s| {
                        crate::presentation::ObservedMetalLayer::new(s.presentation.clone())
                            .into_super()
                    })
                    .unwrap_or_default();
                // 渲染层按 gamma 空间混合，与 AppKit 一致，所以层的色彩空间标成 sRGB，
                // 不让系统把显示器的色域再转换一次。
                let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
                layer.setColorspace(srgb.as_deref());
                layer.setOpaque(!self.ivars().vibrant.get());
                // drawableSize 归渲染器管（wgpu 配置 surface 时设置），平台层不碰；
                // 在渲染器接管之前，CAMetalLayer 自己按 bounds * contentsScale 算。
                layer.setContentsScale(self.scale_factor());
                *self.ivars().layer.borrow_mut() = Some(layer.clone());
                layer.into_super()
            })
        }

        /// 实测（macOS 26）：背衬层是 CAMetalLayer 时，`setNeedsDisplay:` 会被转成层的 needsDisplay，
        /// 但 CAMetalLayer 从不执行 display，AppKit 也就不会调用 `updateLayer`，连同步的
        /// `display` 也不会。所以按需重绘不走这条路，而是 `request_redraw` 自己在主 runloop 上排一次
        /// 性的 `tekesPerformRedraw`（见下）。这里保留实现：万一 AppKit 因别的原因调用，
        /// 照样投递 `Redraw`。
        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {
            crate::ffi_boundary("TekesView::updateLayer", || {
                let Some(shared) = self.shared() else {
                    return;
                };
                if shared.is_inactive_surface() || !shared.ready.get() {
                    return;
                }
                if shared.animating.get() && !self.ivars().live_resizing.get() {
                    shared.redraw_pending.set(false);
                    return;
                }
                shared.redraw_pending.set(false);
                shared.dispatch(Event::Redraw);
            });
        }

        #[unsafe(method(tekesFlushMouseMove))]
        fn flush_mouse_move_scheduled(&self) {
            crate::ffi_boundary("TekesView::tekesFlushMouseMove", || {
                let ev = self
                    .ivars()
                    .mouse_move_coalescer
                    .borrow_mut()
                    .flush_scheduled_callback();
                if let Some(ev) = ev {
                    self.dispatch_mouse_event(ev);
                }
            });
        }

        #[unsafe(method(tekesScrollCursorSettle))]
        fn scroll_cursor_settle(&self) {
            crate::ffi_boundary("TekesView::tekesScrollCursorSettle", || {
                self.ivars().scroll_settle_scheduled.set(false);
                self.ivars().scrolling_active.set(false);
                self.ivars().cursor_tracking_dirty.set(true);
                let Some(shared) = self.shared() else {
                    return;
                };
                if shared.is_inactive_surface() {
                    return;
                }
                shared.dispatch(Event::ScrollSettled);
                self.flush_cursor_tracking_if_needed();
                if let Some(window) = self.window()
                    && window.isKeyWindow()
                {
                    let p = self
                        .convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
                    let bounds = self.bounds();
                    if p.x >= bounds.origin.x
                        && p.x < bounds.origin.x + bounds.size.width
                        && p.y >= bounds.origin.y
                        && p.y < bounds.origin.y + bounds.size.height
                    {
                        let modifiers = crate::event::Modifiers::NONE;
                        self.dispatch_mouse_event(MouseEvent {
                            kind: MouseEventKind::Moved,
                            position: Point { x: p.x, y: p.y },
                            modifiers,
                        });
                    }
                }
            });
        }

        /// `request_redraw` 排进主 runloop（common modes）的一次性回调，合并后只投递一次 `Redraw`。
        /// 没有定时器，也没有 display link：runloop 在没有排队回调时停在 `mach_msg`。
        #[unsafe(method(tekesPerformRedraw))]
        fn perform_redraw(&self) {
            crate::ffi_boundary("TekesView::tekesPerformRedraw", || {
                self.flush_pending_mouse_move();
                let Some(shared) = self.shared() else {
                    return;
                };
                shared.redraw_scheduled.set(false);
                // 已经被同步重绘（缩放或抢先刷新路径）满足的请求，这里不再重复。
                if !shared.is_inactive_surface() && shared.ready.get() && shared.redraw_pending.replace(false) {
                    shared.dispatch(Event::Redraw);
                }
            });
        }

        /// 显示链接的回调。第一件事是读时钟：`callback_time` 要尽量接近回调真正发生的时刻。
        /// 动画模式关着时（暂停之前已经排队的最后一次回调）只计数，不投递。
        #[unsafe(method(tekesDisplayLinkFired:))]
        fn display_link_fired(&self, link: &CADisplayLink) {
            crate::ffi_boundary("TekesView::tekesDisplayLinkFired:", || {
                let callback_time = CACurrentMediaTime();
                let Some(shared) = self.shared() else {
                    return;
                };
                shared.link_callbacks.set(shared.link_callbacks.get() + 1);
                // Pausing CAD may leave one callback queued. Outside live resize
                // only the Metal delegate may drive this opt-in renderer.
                if Self::uses_metal_display_link() && !self.ivars().live_resizing.get() { return; }
                if shared.is_inactive_surface() || !shared.ready.get() || !shared.animating.get() {
                    return;
                }
                let duration = link.duration();
                if should_yield_display_link(
                    shared.can_dispatch_synchronously(),
                    self.ivars().yield_next_animation_tick.replace(false),
                    self.ivars().last_animation_end.get(),
                    callback_time,
                    duration,
                ) {
                    return;
                }
                self.flush_pending_mouse_move();
                shared
                    .animation_frames
                    .set(shared.animation_frames.get() + 1);
                let frame = AnimationFrame::new(
                    link.timestamp(),
                    link.targetTimestamp(),
                    callback_time,
                    duration,
                );
                shared.dispatch(Event::AnimationFrame(frame));
                let finished_time = CACurrentMediaTime();
                self.ivars().last_animation_end.set(finished_time);
                if animation_frame_overran(callback_time, finished_time, duration) {
                    self.ivars().yield_next_animation_tick.set(true);
                }
            });
        }

        // ---- 尺寸与缩放 ----

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            crate::ffi_boundary("TekesView::setFrameSize:", || {
                // SAFETY: 调用父类实现，签名一致。
                let () = unsafe { msg_send![super(self), setFrameSize: size] };
                self.sync_geometry(false);
            });
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn view_did_change_backing_properties(&self) {
            crate::ffi_boundary("TekesView::viewDidChangeBackingProperties", || {
                // SAFETY: 调用父类实现，签名一致。
                let () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
                self.sync_geometry(false);
            });
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn view_did_move_to_window(&self) {
            crate::ffi_boundary("TekesView::viewDidMoveToWindow", || {
                // SAFETY: 调用父类实现，签名一致。
                let () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
                self.sync_geometry(false);
            });
        }

        // ---- 实时缩放 ----
        //
        // 实时缩放期间打开 presentsWithTransaction：渲染层在主线程同步呈现
        // （commit + waitUntilScheduled + present），内容与窗口边框在同一个 Core Animation
        // 事务里更新，边缘不会错位。结束后关掉，回到普通的异步呈现。
        // wgpu 在每次取 drawable 时读取这个属性，所以渲染层不需要额外配合。

        #[unsafe(method(viewWillStartLiveResize))]
        fn view_will_start_live_resize(&self) {
            crate::ffi_boundary("TekesView::viewWillStartLiveResize", || {
                // SAFETY: 调用父类实现，签名一致。
                let () = unsafe { msg_send![super(self), viewWillStartLiveResize] };
                self.ivars().live_resizing.set(true);
                if Self::uses_metal_display_link() {
                    self.stop_metal_link();
                    // CADisplayLink supplies timing without reserving drawables;
                    // keep animation moving while AppKit resizes/reconfigures.
                    if self.shared().is_some_and(|s| s.animating.get()) { self.set_display_link_running(true); }
                }
                self.metal_layer().setPresentsWithTransaction(true);
            });
        }

        #[unsafe(method(viewDidEndLiveResize))]
        fn view_did_end_live_resize(&self) {
            crate::ffi_boundary("TekesView::viewDidEndLiveResize", || {
                // SAFETY: 调用父类实现，签名一致。
                let () = unsafe { msg_send![super(self), viewDidEndLiveResize] };
                self.metal_layer().setPresentsWithTransaction(false);
                self.ivars().live_resizing.set(false);
                if Self::uses_metal_display_link() && self.shared().is_some_and(|s| s.animating.get()) {
                    self.set_metal_display_link_running(true);
                }
            });
        }

        // ---- 外观 ----

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn view_did_change_effective_appearance(&self) {
            crate::ffi_boundary("TekesView::viewDidChangeEffectiveAppearance", || {
                // SAFETY: 调用父类实现，签名一致。
                let () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
                if let Some(shared) = self.shared() {
                    shared.check_appearance(false);
                }
            });
        }

        // ---- 跟踪区域：mouseMoved / mouseEntered / mouseExited ----

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            crate::ffi_boundary("TekesView::updateTrackingAreas", || {
                // SAFETY: 调用父类实现，签名一致。
                let () = unsafe { msg_send![super(self), updateTrackingAreas] };
                let ivars = self.ivars();
                if let Some(old) = ivars.tracking_area.borrow_mut().take() {
                    self.removeTrackingArea(&old);
                }
                // InVisibleRect：区域自动跟随可见矩形，尺寸变化时无需重建。
                // ActiveInActiveApp：应用处于前台时就有 hover，不要求窗口是 key window。
                let options = NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::ActiveInActiveApp
                    | NSTrackingAreaOptions::InVisibleRect
                    | NSTrackingAreaOptions::CursorUpdate;
                // SAFETY: owner 是 self，options 合法，userInfo 为 None。
                let area = unsafe {
                    NSTrackingArea::initWithRect_options_owner_userInfo(
                        NSTrackingArea::alloc(),
                        self.bounds(),
                        options,
                        Some(self),
                        None,
                    )
                };
                self.addTrackingArea(&area);
                *ivars.tracking_area.borrow_mut() = Some(area);
                // Maintain a single view-wide NSTrackingArea (InVisibleRect) and
                // drive interior Text/Pointer/Resize cursor switches directly from
                // hit-test cursor regions on mouseMoved:/cursorUpdate: without
                // per-draw AppKit tracking area churn.
            });
        }

        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, event: &NSEvent) {
            crate::ffi_boundary("TekesView::cursorUpdate:", || {
                if self.ivars().scrolling_active.get() {
                    self.ivars().cursor_tracking_dirty.set(true);
                    return;
                }
                let point = self.view_point(event);
                let (icon, cursor) = self.cursor_for_point(point);
                cursor.set();
                self.ivars().last_cursor_icon.set(Some(icon));
                if self.shared().is_some_and(|s| !s.is_inactive_surface()) && self.trace_cursor("cursor-update", point) {
                    // Diagnostic-only, read-only sample after AppKit finishes the event.
                    unsafe {
                        self.performSelector_withObject_afterDelay_inModes(
                            sel!(tekesReviewCursor), None, 0.0,
                            &NSArray::from_slice(&[NSRunLoopCommonModes]));
                    }
                }
            });
        }

        #[unsafe(method(tekesReviewCursor))]
        fn review_cursor_after_event(&self) {
            crate::ffi_boundary("TekesView::tekesReviewCursor", || {
                if self.shared().is_none_or(|s| s.is_inactive_surface()) {
                    return;
                }
                if let Some(window) = self.window() {
                    let point = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
                    self.trace_cursor("after-runloop", Point { x: point.x, y: point.y });
                }
            });
        }

        // ---- 鼠标 ----

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::mouseDown:", || self.button_event(e, true));
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::mouseUp:", || self.button_event(e, false));
        }
        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::rightMouseDown:", || self.button_event(e, true));
        }
        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::rightMouseUp:", || self.button_event(e, false));
        }
        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::otherMouseDown:", || self.button_event(e, true));
        }
        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::otherMouseUp:", || self.button_event(e, false));
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::mouseDragged:", || self.drag_event(e));
        }
        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::rightMouseDragged:", || self.drag_event(e));
        }
        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::otherMouseDragged:", || self.drag_event(e));
        }
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::mouseMoved:", || self.enqueue_mouse_move(e));
        }
        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::mouseEntered:", || self.mouse(e, MouseEventKind::Entered));
        }
        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::mouseExited:", || self.mouse(e, MouseEventKind::Exited));
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::scrollWheel:", || {
                self.flush_pending_mouse_move();
                let ev = ScrollEvent {
                    timestamp: e.timestamp(),
                    delta: Vec2 {
                        x: e.scrollingDeltaX(),
                        y: e.scrollingDeltaY(),
                    },
                    precise: e.hasPreciseScrollingDeltas(),
                    phase: ScrollPhase::from_ns_phase(e.phase().bits()),
                    momentum_phase: ScrollPhase::from_ns_phase(e.momentumPhase().bits()),
                    inverted: e.isDirectionInvertedFromDevice(),
                    position: self.view_point(e),
                    modifiers: modifiers_of(e),
                };
                // Bounded native Others-scroll diagnosis: geometry/deltas only.
                static OTHERS_SCROLL_TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                if *OTHERS_SCROLL_TRACE
                    .get_or_init(|| std::env::var_os("TEKESUI_OTHERS_SCROLL_TRACE").is_some())
                {
                    eprintln!("OTHERS_SCROLL_NATIVE window={} event={ev:?}", e.windowNumber());
                }
                let active_phase = matches!(
                    ev.phase,
                    ScrollPhase::Began | ScrollPhase::Changed | ScrollPhase::MayBegin
                ) || matches!(
                    ev.momentum_phase,
                    ScrollPhase::Began | ScrollPhase::Changed
                );
                let ended_phase =
                    matches!(ev.phase, ScrollPhase::Ended | ScrollPhase::Cancelled);
                let momentum_ended = matches!(
                    ev.momentum_phase,
                    ScrollPhase::Ended | ScrollPhase::Cancelled
                );
                let discrete_wheel = ev.phase == ScrollPhase::None
                    && ev.momentum_phase == ScrollPhase::None
                    && (ev.delta.x != 0.0 || ev.delta.y != 0.0);
                if active_phase {
                    self.ivars().scrolling_active.set(true);
                    self.cancel_scroll_cursor_settle();
                } else if momentum_ended {
                    self.ivars().scrolling_active.set(true);
                    self.schedule_scroll_cursor_settle(0.06);
                } else if ended_phase || discrete_wheel {
                    self.ivars().scrolling_active.set(true);
                    self.schedule_scroll_cursor_settle(0.15);
                }
                let Some(shared) = self.shared() else {
                    return;
                };
                shared.dispatch(Event::Scroll(ev));
            });
        }

        // ---- 键盘 ----
        //
        // An active Rust text owner supplies NSTextInputClient state. AppKit
        // interprets editing keys/IME, including Command-modified deletion.
        // Other Command shortcuts stay on the host's ordinary key route.

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::keyDown:", || {
                if e.keyCode() == 53 && crate::dialog::escape_from_native_modal(e.windowNumber(), e.timestamp()) {
                    return;
                }
                self.flush_pending_mouse_move();
                let Some(shared) = self.shared() else {
                    return;
                };
                let editing = shared.text_input.borrow().is_some();
                let key = self.key_data(e, KeyEventKind::Down);
                // Let AppKit interpret unmodified/Ctrl/Alt keys as well as
                // Command-modified text navigation and deletion shortcuts.
                let text_binding = crate::event::is_macos_text_binding_key(&key);
                if editing {
                    let composing = shared.text_input.borrow().as_ref().is_some_and(|s|s.marked.is_some());
                    let started = self.ivars().text_keys.borrow_mut().begin(key.clone(),composing);
                    if let Some(crate::TextKeyEvent::Started(context)) = started {
                        shared.dispatch(Event::TextKey(crate::TextKeyEvent::Started(context.clone())));
                        let handled = if !text_binding {None}
                            else {self.inputContext().map(|input|input.handleEvent(e))};
                        // Never offer the same physical key to the input system twice.
                        // Only a definite unhandled key (or deliberate Command route)
                        // uses the existing raw-key fallback.
                        let fallback = handled != Some(true)
                            && self.ivars().text_keys.borrow().can_fallback(context.id);
                        if fallback {shared.dispatch(Event::Key(key));}
                        let finished = self.ivars().text_keys.borrow_mut().finish(context.id,handled);
                        if let Some(finished) = finished {shared.dispatch(Event::TextKey(finished));}
                        return;
                    }
                }
                if editing && text_binding {
                    self.interpretKeyEvents(&NSArray::from_slice(&[e]));
                } else {shared.dispatch(Event::Key(key));}
            });
        }
        #[unsafe(method(keyUp:))]
        fn key_up(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::keyUp:", || self.key_event(e, KeyEventKind::Up));
        }
        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, e: &NSEvent) {
            crate::ffi_boundary("TekesView::flagsChanged:", || {
                self.flush_pending_mouse_move();
                if let Some(shared) = self.shared() {
                    shared.dispatch(Event::ModifiersChanged(modifiers_of(e)));
                }
            });
        }
        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            crate::ffi_boundary("TekesView::undo:", || {
                self.dispatch_text_command(crate::event::TextEditCommand::Undo);
            });
        }
        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            crate::ffi_boundary("TekesView::redo:", || {
                self.dispatch_text_command(crate::event::TextEditCommand::Redo);
            });
        }
        #[unsafe(method(cut:))]
        fn cut(&self, _sender: Option<&AnyObject>) {
            crate::ffi_boundary("TekesView::cut:", || {
                self.dispatch_text_command(crate::event::TextEditCommand::Cut);
            });
        }
        #[unsafe(method(copy:))]
        fn copy(&self, _sender: Option<&AnyObject>) {
            crate::ffi_boundary("TekesView::copy:", || {
                self.dispatch_text_command(crate::event::TextEditCommand::Copy);
            });
        }
        #[unsafe(method(paste:))]
        fn paste(&self, _sender: Option<&AnyObject>) {
            crate::ffi_boundary("TekesView::paste:", || {
                if self.ivars().external_enabled.get() {
                    let board = crate::shared::text_pasteboard();
                    if board.availableTypeFromArray(&crate::external_input::types()).is_some()
                        && self.route_external(None, vec![])
                    {
                        self.deliver_external(None, &board);
                        return;
                    }
                }
                self.dispatch_text_command(crate::event::TextEditCommand::Paste);
            });
        }
        #[unsafe(method(pasteAsPlainText:))]
        fn paste_as_plain_text(&self, _sender: Option<&AnyObject>) {
            crate::ffi_boundary("TekesView::pasteAsPlainText:", || {
                self.dispatch_text_command(crate::event::TextEditCommand::Paste);
            });
        }
        #[unsafe(method(delete:))]
        fn delete_selection(&self, _sender: Option<&AnyObject>) {
            crate::ffi_boundary("TekesView::delete:", || {
                self.dispatch_text_command(crate::event::TextEditCommand::DeleteSelection);
            });
        }
        #[unsafe(method(selectAll:))]
        fn select_all(&self, _sender: Option<&AnyObject>) {
            crate::ffi_boundary("TekesView::selectAll:", || {
                self.dispatch_text_command(crate::event::TextEditCommand::SelectAll);
            });
        }
    }

    // SAFETY: NSMenuItemValidation runs on the main thread with a valid NSMenuItem reference.
    unsafe impl NSMenuItemValidation for TekesView {
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, menu_item: &NSMenuItem) -> bool {
            crate::ffi_boundary("TekesView::validate_menu_item", || {
                let Some(action) = menu_item.action() else {
                    return true;
                };
                if action == sel!(undo:)
                    || action == sel!(redo:)
                    || action == sel!(cut:)
                    || action == sel!(copy:)
                    || action == sel!(paste:)
                    || action == sel!(pasteAsPlainText:)
                    || action == sel!(delete:)
                    || action == sel!(selectAll:)
                {
                    let Some(shared) = self.shared() else {
                        return false;
                    };
                    if shared.is_inactive_surface() {
                        return false;
                    }
                    let text = shared.text_input.borrow();
                    let Some(state) = text.as_ref() else {
                        return false;
                    };
                    if action == sel!(copy:) {
                        return !state.selection.is_empty();
                    }
                    if action == sel!(delete:) || action == sel!(pasteAsPlainText:) {
                        return !state.read_only && state.marked.is_none()
                            && (action != sel!(delete:) || !state.selection.is_empty());
                    }
                    if action == sel!(cut:) {
                        return !state.read_only && !state.selection.is_empty();
                    }
                    if action == sel!(paste:) || action == sel!(undo:) || action == sel!(redo:) {
                        return !state.read_only;
                    }
                    return true;
                }
                true
            })
        }
    }
);

fn not_found() -> objc2_foundation::NSRange {
    objc2_foundation::NSRange::new(isize::MAX as usize, 0)
}
fn input_range(r: objc2_foundation::NSRange) -> Option<std::ops::Range<usize>> {
    (r.location != isize::MAX as usize).then(|| r.location..r.location.saturating_add(r.length))
}
fn native_range(r: std::ops::Range<usize>) -> objc2_foundation::NSRange {
    objc2_foundation::NSRange::new(r.start, r.end.saturating_sub(r.start))
}
fn input_clauses(value: &objc2::runtime::AnyObject) -> Vec<std::ops::Range<usize>> {
    let Some(text) = value.downcast_ref::<objc2_foundation::NSAttributedString>() else {
        return Vec::new();
    };
    let mut index = 0;
    let mut clauses = Vec::new();
    while index < text.length() {
        let mut range = objc2_foundation::NSRange::new(index, 1);
        // SAFETY: index is inside the attributed string; out-range pointer is valid.
        let attribute = unsafe {
            text.attribute_atIndex_effectiveRange(
                objc2_app_kit::NSMarkedClauseSegmentAttributeName,
                index,
                &mut range,
            )
        };
        let end = range
            .location
            .saturating_add(range.length)
            .min(text.length());
        if attribute.is_some() && end > range.location {
            clauses.push(range.location..end);
        }
        index = end.max(index + 1);
    }
    clauses
}

fn input_string(value: &objc2::runtime::AnyObject) -> String {
    if let Some(s) = value.downcast_ref::<objc2_foundation::NSString>() {
        s.to_string()
    } else if let Some(s) = value.downcast_ref::<objc2_foundation::NSAttributedString>() {
        s.string().to_string()
    } else {
        String::new()
    }
}

fn modifiers_of(e: &NSEvent) -> Modifiers {
    Modifiers::from_ns_flags(e.modifierFlags().bits())
}

impl TekesView {
    fn trace_cursor(&self, stage: &str, point: Point) -> bool {
        // Opt-in tracing must also work on the exact release candidate. Without
        // this environment variable there is no file I/O or deferred sampling.
        static CURSOR_REVIEW_PATH: std::sync::OnceLock<Option<std::ffi::OsString>> =
            std::sync::OnceLock::new();
        if let Some(path) =
            CURSOR_REVIEW_PATH.get_or_init(|| std::env::var_os("TEKESUI_CURSOR_REVIEW"))
        {
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let (kind, cursor) = self.cursor_for_point(point);
                let current = objc2_app_kit::NSCursor::currentCursor();
                let arrow = objc2_app_kit::NSCursor::arrowCursor();
                let regions = self.ivars().cursor_regions.borrow();
                let _ = writeln!(
                    file,
                    "CURSOR_REVIEW stage={stage} time={:?} x={} y={} selected={kind:?} native_current_matches={} native_is_arrow={} key={} regions={regions:?}",
                    std::time::Instant::now(),
                    point.x,
                    point.y,
                    std::ptr::eq(&*current, &*cursor),
                    std::ptr::eq(&*current, &*arrow),
                    self.window().is_some_and(|window| window.isKeyWindow())
                );
                return true;
            }
        }
        false
    }

    pub(crate) fn cursor_for_point(
        &self,
        point: Point,
    ) -> (Option<crate::CursorIcon>, Retained<objc2_app_kit::NSCursor>) {
        let icon = hit_test_cursor_icon(&self.ivars().cursor_regions.borrow(), point);
        let cursor = match icon {
            Some(crate::CursorIcon::IBeam) => objc2_app_kit::NSCursor::IBeamCursor(),
            Some(crate::CursorIcon::PointingHand) => objc2_app_kit::NSCursor::pointingHandCursor(),
            Some(crate::CursorIcon::ResizeHorizontal) => resize_cursor(true),
            Some(crate::CursorIcon::ResizeVertical) => resize_cursor(false),
            None => objc2_app_kit::NSCursor::arrowCursor(),
        };
        (icon, cursor)
    }

    pub(crate) fn toolbar_hit_target(
        &self,
        point: NSPoint,
        event: Option<&NSEvent>,
    ) -> Option<Retained<NSView>> {
        // Returning a native titlebar sibling during cursor routing creates a
        // responder cycle: titlebar -> content hitTest -> titlebar button.
        // This exception exists only to route actual traffic-light presses.
        let event = event?;
        if !matches!(
            event.r#type(),
            NSEventType::LeftMouseDown | NSEventType::LeftMouseUp | NSEventType::LeftMouseDragged
        ) {
            return None;
        }
        let window = self.window()?;
        if event.windowNumber() != window.windowNumber() {
            return None;
        }
        let shared = self.shared()?;
        if shared.toolbar_row_height.get().is_some()
            && let Some(objects) = shared.objects()
            && objects
                .window
                .styleMask()
                .contains(objc2_app_kit::NSWindowStyleMask::FullSizeContentView)
            && !objects
                .window
                .styleMask()
                .contains(objc2_app_kit::NSWindowStyleMask::FullScreen)
        {
            // SAFETY: this NSView is retained by its original native window.
            let parent = unsafe { self.superview() };
            let local = self.convertPoint_fromView(point, parent.as_deref());
            for kind in [
                objc2_app_kit::NSWindowButton::CloseButton,
                objc2_app_kit::NSWindowButton::MiniaturizeButton,
                objc2_app_kit::NSWindowButton::ZoomButton,
            ] {
                if let Some(button) = objects.window.standardWindowButton(kind) {
                    let rect = self.convertRect_fromView(button.bounds(), Some(&button));
                    if !button.isHiddenOrHasHiddenAncestor()
                        && button.isEnabled()
                        && local.x >= rect.origin.x
                        && local.x < rect.origin.x + rect.size.width
                        && local.y >= rect.origin.y
                        && local.y < rect.origin.y + rect.size.height
                    {
                        // A large row can put the original button below its
                        // native parent's bounds. Return that exact native
                        // control, rather than synthesize an action or proxy.
                        return Some(button.into_super().into_super());
                    }
                }
            }
        }

        None
    }

    fn apply_cursor_for_point(&self, point: Point) {
        if self.shared().is_none_or(|s| s.is_inactive_surface()) {
            return;
        }
        let (icon, cursor) = self.cursor_for_point(point);
        if self.ivars().last_cursor_icon.get() != Some(icon) {
            cursor.set();
            self.ivars().last_cursor_icon.set(Some(icon));
        }
    }

    fn refresh_cursor_at_pointer_if_key(&self) {
        if self.shared().is_none_or(|s| s.is_inactive_surface()) {
            return;
        }
        if let Some(window) = self.window()
            && window.isKeyWindow()
        {
            let p = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
            let bounds = self.bounds();
            if p.x >= bounds.origin.x
                && p.x < bounds.origin.x + bounds.size.width
                && p.y >= bounds.origin.y
                && p.y < bounds.origin.y + bounds.size.height
            {
                self.apply_cursor_for_point(Point { x: p.x, y: p.y });
            }
        }
    }

    pub(crate) fn set_cursor_regions(&self, regions: Vec<crate::CursorRegion>) {
        if *self.ivars().cursor_regions.borrow() == regions {
            return;
        }
        *self.ivars().cursor_regions.borrow_mut() = regions;
        self.ivars().last_cursor_icon.set(None);
        // Never tear down / recreate AppKit NSTrackingAreas on region updates.
        // Defer cursor refresh while scrolling or animating so row gaps passing
        // under a stationary pointer do not flicker the hardware cursor.
        if self.ivars().scrolling_active.get() || self.shared().is_some_and(|s| s.animating.get()) {
            self.ivars().cursor_tracking_dirty.set(true);
            return;
        }
        self.ivars().cursor_tracking_dirty.set(false);
        self.refresh_cursor_at_pointer_if_key();
        if cfg!(debug_assertions)
            && let Some(window) = self.window()
        {
            let point =
                self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
            self.trace_cursor(
                "regions-rebuilt",
                Point {
                    x: point.x,
                    y: point.y,
                },
            );
        }
    }

    pub(crate) fn is_scrolling(&self) -> bool {
        self.ivars().scrolling_active.get()
    }

    fn cancel_scroll_cursor_settle(&self) {
        if self.ivars().scroll_settle_scheduled.replace(false) {
            // SAFETY: `self` inherits from `NSObject`; cancelling a matching delayed selector is safe on main thread.
            unsafe {
                let target: &objc2_foundation::NSObject = self;
                objc2_foundation::NSObject::cancelPreviousPerformRequestsWithTarget_selector_object(
                    target,
                    sel!(tekesScrollCursorSettle),
                    None,
                );
            }
        }
    }

    fn schedule_scroll_cursor_settle(&self, delay_secs: f64) {
        self.cancel_scroll_cursor_settle();
        self.ivars().scroll_settle_scheduled.set(true);
        // SAFETY: zero-arg selector on this MainThreadOnly view scheduled in common modes.
        unsafe {
            self.performSelector_withObject_afterDelay_inModes(
                sel!(tekesScrollCursorSettle),
                None,
                delay_secs,
                &NSArray::from_slice(&[NSRunLoopCommonModes]),
            );
        }
    }

    pub(crate) fn flush_cursor_tracking_if_needed(&self) {
        self.cancel_scroll_cursor_settle();
        self.ivars().scrolling_active.set(false);
        if self.ivars().cursor_tracking_dirty.replace(false) {
            self.ivars().last_cursor_icon.set(None);
            self.refresh_cursor_at_pointer_if_key();
        }
    }

    pub(crate) fn accessibility_children_snapshot(&self) -> Retained<objc2_foundation::NSArray> {
        self.shared()
            .map(|s| crate::accessibility::native::elements_for_parent(&s, None))
            .unwrap_or_default()
    }

    pub(crate) fn accessibility_nodes_changed(
        &self,
        previous: &[crate::accessibility::AccessibilityNode],
    ) {
        let Some(shared) = self.shared() else {
            return;
        };
        let diag = crate::shared::draw_diagnostic_enabled();
        let t0 = diag.then(std::time::Instant::now);
        let nodes = shared.accessibility_nodes.borrow();
        let diff = compute_accessibility_diff(&nodes, previous);
        let mut elements = shared.accessibility_elements.borrow_mut();
        {
            let snapshot = shared.accessibility_nodes.snapshot();
            let positions = snapshot.positions();
            elements.retain(|key, _| positions.contains_key(key));
        }
        for node in nodes.iter() {
            elements.entry(node.key).or_insert_with(|| {
                crate::accessibility::NativeAccessibilityElement::new(shared.mtm, &shared, node.key)
            });
        }
        let elements_count = elements.len();
        drop(elements);
        drop(nodes);
        let t_diff = diag.then(std::time::Instant::now);
        // Editing changes are not structural layout changes. Announce the real
        // owner so assistive clients can query its updated value and selection.
        unsafe {
            if diff.structural {
                // AppKit's layout contract carries the currently changed subtree.
                // Snapshot the roots before posting; no cache borrow crosses callbacks.
                let changed_elements = self.accessibility_children_snapshot();
                let user_info =
                    objc2_foundation::NSDictionary::<_, objc2::runtime::AnyObject>::from_slices(
                        &[objc2_app_kit::NSAccessibilityUIElementsKey],
                        &[changed_elements.as_ref()],
                    );
                // Unlike focus notifications (routed through NSApp), ordinary
                // layout observers belong to an unignored accessibility object.
                if let Some(target) = objc2_app_kit::NSAccessibilityUnignoredAncestor(self) {
                    objc2_app_kit::NSAccessibilityPostNotificationWithUserInfo(
                        &target,
                        objc2_app_kit::NSAccessibilityLayoutChangedNotification,
                        Some(&user_info),
                    );
                }
            }
            if diff.focus_changed {
                objc2_app_kit::NSAccessibilityPostNotification(
                    self,
                    objc2_app_kit::NSAccessibilityFocusedUIElementChangedNotification,
                );
            }
            for key in &diff.value_changed {
                let element = shared.accessibility_elements.borrow().get(key).cloned();
                if let Some(element) = element {
                    objc2_app_kit::NSAccessibilityPostNotification(
                        &element,
                        objc2_app_kit::NSAccessibilityValueChangedNotification,
                    );
                }
            }
            for key in &diff.selection_changed {
                let element = shared.accessibility_elements.borrow().get(key).cloned();
                if let Some(element) = element {
                    objc2_app_kit::NSAccessibilityPostNotification(
                        &element,
                        objc2_app_kit::NSAccessibilitySelectedTextChangedNotification,
                    );
                }
            }
        }
        if let (Some(a), Some(b)) = (t0, t_diff) {
            let c = std::time::Instant::now();
            let mut timing = shared.ax_publish_timing.get();
            timing.view_diff_ns = b.duration_since(a).as_nanos() as u64;
            timing.notify_ns = c.duration_since(b).as_nanos() as u64;
            timing.elements_count = elements_count;
            timing.structural = diff.structural;
            timing.focus_changed = diff.focus_changed;
            timing.value_changed_count = diff.value_changed.len();
            timing.selection_changed_count = diff.selection_changed.len();
            shared.ax_publish_timing.set(timing);
        }
    }

    pub(crate) fn schedule_caret_blink(&self) {
        if self.shared().is_none_or(|s| s.is_inactive_surface()) {
            return;
        }
        // SAFETY: main thread, selector has no arguments, common runloop modes.
        unsafe {
            self.performSelector_withObject_afterDelay_inModes(
                sel!(tekesCaretBlink),
                None,
                0.5,
                &NSArray::from_slice(&[NSRunLoopCommonModes]),
            );
        }
    }
    pub(crate) fn set_external_input_enabled(&self, enabled: bool) {
        if self.ivars().external_enabled.replace(enabled) != enabled {
            if enabled {
                self.registerForDraggedTypes(&crate::external_input::types());
            } else {
                self.unregisterDraggedTypes();
            }
        }
    }

    pub(crate) fn accept_external_input(&self) {
        self.ivars().external_accepted.set(true);
    }

    fn route_external(&self, position: Option<Point>, items: Vec<crate::ExternalInput>) -> bool {
        let Some(shared) = self.shared() else {
            return false;
        };
        // AppKit needs an immediate answer. Never queue a drop for later execution
        // after a nested application callback already returned rejection to Finder.
        if shared.dispatching.get()
            || shared.is_inactive_surface()
            || !self.ivars().external_enabled.get()
        {
            return false;
        }
        self.ivars().external_accepted.set(false);
        shared.dispatch(Event::ExternalInput { position, items });
        self.ivars().external_accepted.get()
    }

    fn drag_target(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> Option<Point> {
        if !sender
            .draggingSourceOperationMask()
            .contains(NSDragOperation::Copy)
        {
            return None;
        }
        let point = self.convertPoint_fromView(sender.draggingLocation(), None);
        let position = Point {
            x: point.x,
            y: point.y,
        };
        self.route_external(Some(position), vec![])
            .then_some(position)
    }

    fn drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        if self.drag_target(sender).is_some() {
            NSDragOperation::Copy
        } else {
            NSDragOperation::None
        }
    }

    fn deliver_external(&self, position: Option<Point>, board: &NSPasteboard) -> bool {
        let items = crate::external_input::read(board);
        !items.is_empty() && self.route_external(position, items)
    }

    fn dispatch_text_command(&self, command: crate::event::TextEditCommand) {
        let Some(shared) = self.shared() else {
            return;
        };
        if shared.is_inactive_surface() {
            return;
        }
        let has_text = shared.text_input.borrow().as_ref().is_some_and(|state| {
            use crate::event::TextEditCommand::*;
            match command {
                Paste | DeleteSelection => {
                    !state.read_only
                        && state.marked.is_none()
                        && (command != DeleteSelection || !state.selection.is_empty())
                }
                _ => true,
            }
        });
        if has_text {
            shared.dispatch(Event::TextCommand(command));
        }
    }

    fn shared(&self) -> Option<Rc<Shared>> {
        self.ivars().shared.upgrade()
    }

    pub(crate) fn clear_tracking_areas(&self) {
        let ivars = self.ivars();
        if let Some(old) = ivars.tracking_area.borrow_mut().take() {
            self.removeTrackingArea(&old);
        }
    }

    pub(crate) fn new(
        mtm: MainThreadMarker,
        shared: Rc<Shared>,
        frame: NSRect,
    ) -> Retained<TekesView> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars {
            shared: Rc::downgrade(&shared),
            text_keys: RefCell::new(Default::default()),
            external_enabled: Cell::new(false),
            external_accepted: Cell::new(false),
            layer: RefCell::new(None),
            tracking_area: RefCell::new(None),
            cursor_regions: RefCell::new(Vec::new()),
            last_cursor_icon: Cell::new(None),
            mouse_move_coalescer: RefCell::new(MouseMoveCoalescer::default()),
            link: RefCell::new(None),
            metal_link: RefCell::new(None),
            metal_start_pending: Cell::new(false),
            last_animation_end: Cell::new(0.0),
            yield_next_animation_tick: Cell::new(false),
            live_resizing: Cell::new(false),
            vibrant: Cell::new(false),
            scrolling_active: Cell::new(false),
            scroll_settle_scheduled: Cell::new(false),
            cursor_tracking_dirty: Cell::new(false),
        });
        // SAFETY: NSView 的指定初始化方法 initWithFrame: 签名正确。
        let view: Retained<TekesView> = unsafe { msg_send![super(this), initWithFrame: frame] };
        // 注意：`setWantsLayer(true)` 会把重绘策略重置成 Never，所以策略必须在它之后设置
        // （实测）。OnSetNeedsDisplay：AppKit 不因缩放自动重绘层内容。缩放时的重绘由
        // `setFrameSize:` 同步投递；如果用 DuringViewResize，AppKit 会在缩放时再自己重绘一次，
        // 同一次缩放画两帧，还会与渲染层写入 drawable 的内容冲突。
        view.setWantsLayer(true);
        view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::OnSetNeedsDisplay);
        // 新 drawable 还没来时，旧内容按原尺寸钉在左上角，不拉伸。
        // 不能直接设层的 contentsGravity：AppKit 管着背衬层，会按视图的 layerContentsPlacement
        // 把它改回 resize（实测）。TopLeft 是对视图而言的“左上”，AppKit 会处理翻转。
        view.setLayerContentsPlacement(NSViewLayerContentsPlacement::TopLeft);
        view
    }

    /// 在主 runloop 上排一次 `tekesPerformRedraw`。同一时刻是否已排由调用方用 `redraw_pending` 保证。
    pub(crate) fn schedule_redraw(&self) {
        if self.shared().is_none_or(|s| s.is_inactive_surface()) {
            return;
        }
        // SAFETY: selector 是上面定义的无参方法；modes 数组里是 AppKit 导出的全局常量。
        unsafe {
            let modes = NSArray::from_slice(&[NSRunLoopCommonModes]);
            self.performSelectorOnMainThread_withObject_waitUntilDone_modes(
                sel!(tekesPerformRedraw),
                None,
                false,
                Some(&modes),
            );
        }
    }

    /// 启动或暂停显示链接。第一次启动时创建：`NSView.displayLink(target:selector:)`（macOS 14），
    /// 自动跟随视图所在窗口的屏幕；加进主 runloop 的 common modes（实时缩放、菜单跟踪期间也能走）；
    /// 帧率范围 60–120，首选 120，ProMotion 上给到 120Hz，只有 60Hz 的屏幕自然落到 60。
    /// 返回启动之后链接是否在跑（系统不支持时为 false）；暂停永远返回 false。
    pub(crate) fn set_display_link_running(&self, run: bool) -> bool {
        if Self::uses_metal_display_link() && !self.ivars().live_resizing.get() {
            return self.set_metal_display_link_running(run);
        }
        let existing = self.ivars().link.borrow().clone();
        if !run {
            self.ivars().yield_next_animation_tick.set(false);
            self.ivars().last_animation_end.set(0.0);
            if let Some(link) = existing {
                link.setPaused(true);
            }
            if !self.ivars().scrolling_active.get() {
                self.flush_cursor_tracking_if_needed();
            }
            return false;
        }
        let link = match existing {
            Some(link) => link,
            None => {
                if !self.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
                    return false;
                }
                // SAFETY: target 是 self，selector 是上面 define_class 里定义的、接受一个
                // CADisplayLink 参数的方法。
                let link = unsafe {
                    self.displayLinkWithTarget_selector(self, sel!(tekesDisplayLinkFired:))
                };
                link.setPreferredFrameRateRange(CAFrameRateRange::new(120.0, 120.0, 120.0));
                link.setPaused(true);
                // SAFETY: 主线程；common modes 是 Foundation 导出的全局常量。
                unsafe {
                    link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
                }
                *self.ivars().link.borrow_mut() = Some(link.clone());
                link
            }
        };
        link.setPaused(false);
        true
    }

    fn uses_metal_display_link() -> bool {
        static USE_METAL_DISPLAY_LINK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *USE_METAL_DISPLAY_LINK
            .get_or_init(|| std::env::var("TEKES_METAL_DISPLAY_LINK").as_deref() == Ok("1"))
    }

    /// CAMetalDisplayLink owns layer drawable-count configuration while alive.
    /// wgpu reconfigures it on resize, so detach the link before that operation.
    fn stop_metal_link(&self) {
        let link = self.ivars().metal_link.borrow_mut().take();
        if let Some(link) = link {
            link.setPaused(true);
            link.invalidate();
            link.setDelegate(None);
        }
        if let Some(shared) = self.shared() {
            shared.discard_metal_frames();
            shared
                .presentation
                .metal_display_link
                .store(false, std::sync::atomic::Ordering::Relaxed);
        }
        if !self.ivars().live_resizing.get() && !self.ivars().scrolling_active.get() {
            self.flush_cursor_tracking_if_needed();
        }
    }

    /// Opt-in diagnostic driver. The ordinary production driver is unchanged.
    fn set_metal_display_link_running(&self, run: bool) -> bool {
        let cad = self.ivars().link.borrow().clone();
        if let Some(cad) = cad {
            cad.setPaused(true);
        }
        let existing = self.ivars().metal_link.borrow().clone();
        if !run {
            self.stop_metal_link();
            return false;
        }
        if self.ivars().live_resizing.get() {
            return true;
        }
        if existing.as_ref().is_some_and(|link| !link.isPaused()) {
            return true;
        }
        self.schedule_metal_start();
        true
    }

    fn schedule_metal_start(&self) {
        if self.shared().is_none_or(|s| s.is_inactive_surface()) {
            return;
        }
        if !self.ivars().metal_start_pending.replace(true) {
            // SAFETY: exact zero-argument selector on this main-thread view.
            unsafe {
                self.performSelector_withObject_afterDelay_inModes(
                    sel!(tekesStartMetalLink),
                    None,
                    0.001,
                    &NSArray::from_slice(&[NSRunLoopCommonModes]),
                );
            }
        }
    }

    fn start_metal_link_now(&self) {
        let existing = self.ivars().metal_link.borrow().clone();
        let link = existing.unwrap_or_else(|| {
            let link = CAMetalDisplayLink::initWithMetalLayer(
                CAMetalDisplayLink::alloc(),
                &self.metal_layer(),
            );
            link.setPaused(true);
            link.setDelegate(Some(ProtocolObject::from_ref(self)));
            link.setPreferredFrameLatency(1.0);
            link.setPreferredFrameRateRange(CAFrameRateRange::new(120.0, 120.0, 120.0));
            *self.ivars().metal_link.borrow_mut() = Some(link.clone());
            // SAFETY: main-thread NSView; common modes continue during tracking.
            unsafe {
                link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
            }
            link
        });
        if let Some(shared) = self.shared() {
            shared
                .presentation
                .metal_display_link
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        link.setPaused(false);
    }

    /// 窗口关闭或应用结束时调用：invalidate 显示链接，断开它对视图的强引用。
    pub(crate) fn invalidate_display_link(&self) {
        self.stop_metal_link();
        let cad = self.ivars().link.borrow_mut().take();
        if let Some(link) = cad {
            link.invalidate();
        }
    }

    /// Cancels delayed `performSelector:` callbacks queued on this view during teardown.
    pub(crate) fn cancel_pending_performs(&self) {
        // SAFETY: `self` inherits from `NSObject` via `NSView` -> `NSResponder`;
        // cancelling pending perform requests avoids delayed callbacks after close.
        unsafe {
            let target: &objc2_foundation::NSObject = self;
            objc2_foundation::NSObject::cancelPreviousPerformRequestsWithTarget(target);
        }
        self.ivars().metal_start_pending.set(false);
        self.ivars().scroll_settle_scheduled.set(false);
        self.ivars().mouse_move_coalescer.borrow_mut().clear();
        if let Some(shared) = self.shared() {
            shared.redraw_pending.set(false);
            shared.redraw_scheduled.set(false);
            shared.caret_scheduled.set(false);
        }
    }

    /// 确保背衬层已经创建并返回它。
    pub(crate) fn metal_layer(&self) -> Retained<CAMetalLayer> {
        if self.ivars().layer.borrow().is_none() {
            // 访问 layer 会让 AppKit 调 makeBackingLayer。
            let _ = self.layer();
        }
        self.ivars()
            .layer
            .borrow()
            .clone()
            .expect("wantsLayer 之后 makeBackingLayer 一定被调用过")
    }

    pub(crate) fn scale_factor(&self) -> f64 {
        match self.window() {
            Some(w) => w.backingScaleFactor(),
            // 还没挂到窗口时，用主屏幕的缩放因子做初值，挂上去后会再同步。
            None => objc2_app_kit::NSScreen::mainScreen(self.mtm())
                .map(|s| s.backingScaleFactor())
                .unwrap_or(1.0),
        }
    }

    /// Selftest-only observation; counts actual positive Metal presentation receipts.
    #[cfg(feature = "selftest")]
    pub(crate) fn selftest_presented_count(&self) -> u64 {
        let Some(shared) = self.shared() else {
            return 0;
        };
        let observer = &shared.presentation;
        observer
            .enabled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        observer.frames.lock().map_or(0, |frames| {
            frames
                .iter()
                .filter(|frame| frame.presented_at > 0.0)
                .count() as u64
        })
    }

    pub(crate) fn is_live_resizing(&self) -> bool {
        self.ivars().live_resizing.get()
    }

    pub(crate) fn set_vibrant(&self, vibrant: bool) {
        let changed = self.ivars().vibrant.replace(vibrant) != vibrant;
        if changed || self.ivars().layer.borrow().is_some() {
            self.sync_layer_opacity();
        }
    }

    pub(crate) fn sync_layer_opacity(&self) {
        let opaque = !self.ivars().vibrant.get();
        if let Some(layer) = self.ivars().layer.borrow().clone()
            && layer.isOpaque() != opaque
        {
            layer.setOpaque(opaque);
        }
    }

    pub(crate) fn size_points(&self) -> Size {
        let s = self.bounds().size;
        Size {
            width: s.width,
            height: s.height,
        }
    }

    pub(crate) fn drawable_size_px(&self) -> (u32, u32) {
        self.size_points().to_drawable(self.scale_factor())
    }

    /// NSEvent 的窗口坐标 → 视图坐标（左上角为原点，因为 isFlipped）。
    fn view_point(&self, e: &NSEvent) -> Point {
        let p = self.convertPoint_fromView(e.locationInWindow(), None);
        Point { x: p.x, y: p.y }
    }

    fn dispatch_mouse_event(&self, ev: MouseEvent) {
        let point = ev.position;
        self.trace_cursor("mouse-before-dispatch", point);
        if let Some(shared) = self.shared() {
            shared.dispatch(Event::Mouse(ev));
        }
        self.trace_cursor("mouse-after-dispatch", point);
    }

    pub(crate) fn flush_pending_mouse_move(&self) {
        let ev = self.ivars().mouse_move_coalescer.borrow_mut().take();
        if let Some(ev) = ev {
            self.dispatch_mouse_event(ev);
        }
    }

    fn enqueue_mouse_move(&self, e: &NSEvent) {
        #[cfg(feature = "selftest")]
        if let Some(shared) = self.shared() {
            // Track native ingress, before coalescing can hide a move away and back.
            shared
                .pointer_epoch
                .set(shared.pointer_epoch.get().wrapping_add(1));
        }
        let ev = MouseEvent {
            kind: MouseEventKind::Moved,
            position: self.view_point(e),
            modifiers: modifiers_of(e),
        };
        if self.ivars().scrolling_active.get() {
            self.ivars().cursor_tracking_dirty.set(true);
        } else {
            self.flush_cursor_tracking_if_needed();
            self.apply_cursor_for_point(ev.position);
        }
        let should_schedule = self.ivars().mouse_move_coalescer.borrow_mut().push(ev);
        if should_schedule && self.shared().is_some_and(|s| !s.is_inactive_surface()) {
            // SAFETY: zero-arg selector on this MainThreadOnly view; common modes
            // ensures coalesced moves flush promptly even during menu tracking.
            unsafe {
                let modes = NSArray::from_slice(&[NSRunLoopCommonModes]);
                self.performSelectorOnMainThread_withObject_waitUntilDone_modes(
                    sel!(tekesFlushMouseMove),
                    None,
                    false,
                    Some(&modes),
                );
            }
        }
    }

    fn mouse(&self, e: &NSEvent, kind: MouseEventKind) {
        #[cfg(feature = "selftest")]
        if let Some(shared) = self.shared() {
            // Track native ingress, before coalescing can hide a move away and back.
            shared
                .pointer_epoch
                .set(shared.pointer_epoch.get().wrapping_add(1));
        }
        self.flush_pending_mouse_move();
        if matches!(kind, MouseEventKind::Down { .. } | MouseEventKind::Entered) {
            self.flush_cursor_tracking_if_needed();
        }
        // Track the original native type, independently of a synthesized
        // object's buttonNumber (AppKit's object factory may leave it at zero).
        match e.r#type() {
            NSEventType::LeftMouseDown => {
                if let Some(shared) = self.shared() {
                    *shared.titlebar_drag_origin.borrow_mut() = Some(e.retain());
                }
            }
            NSEventType::LeftMouseUp => {
                if let Some(shared) = self.shared() {
                    shared.titlebar_drag_origin.borrow_mut().take();
                }
            }
            _ => {}
        }
        let ev = MouseEvent {
            kind,
            position: self.view_point(e),
            modifiers: modifiers_of(e),
        };
        match ev.kind {
            MouseEventKind::Entered | MouseEventKind::Dragged { .. } => {
                self.apply_cursor_for_point(ev.position);
            }
            MouseEventKind::Exited => {
                self.ivars().last_cursor_icon.set(None);
            }
            _ => {}
        }
        self.dispatch_mouse_event(ev);
    }

    fn button_event(&self, e: &NSEvent, down: bool) {
        let button = MouseButton::from_button_number(e.buttonNumber());
        let click_count = e.clickCount().max(0) as u32;
        let kind = if down {
            MouseEventKind::Down {
                button,
                click_count,
            }
        } else {
            MouseEventKind::Up {
                button,
                click_count,
            }
        };
        self.mouse(e, kind);
    }

    fn drag_event(&self, e: &NSEvent) {
        let button = MouseButton::from_button_number(e.buttonNumber());
        self.mouse(e, MouseEventKind::Dragged { button });
    }

    fn key_data(&self, e: &NSEvent, kind: KeyEventKind) -> KeyEvent {
        KeyEvent {
            kind,
            key_code: e.keyCode(),
            characters: e.characters().map(|s| s.to_string()).unwrap_or_default(),
            characters_ignoring_modifiers: e
                .charactersIgnoringModifiers()
                .map(|s| s.to_string())
                .unwrap_or_default(),
            modifiers: modifiers_of(e),
            is_repeat: kind == KeyEventKind::Down && e.isARepeat(),
        }
    }
    fn key_event(&self, e: &NSEvent, kind: KeyEventKind) {
        self.flush_pending_mouse_move();
        if let Some(shared) = self.shared() {
            shared.dispatch(Event::Key(self.key_data(e, kind)));
        }
    }
    fn note_text_callback(&self, command: bool) {
        self.ivars().text_keys.borrow_mut().note_callback(command);
    }
    pub(crate) fn set_text_key_events(&self, enabled: bool) -> bool {
        self.ivars().text_keys.borrow_mut().set_enabled(enabled)
    }

    /// 把层的 contentsScale 对齐到窗口缩放因子，算出新的 drawable 像素尺寸。
    /// 几何信息相对上一次投递有变化（或 `force`）时，同步投递 `Resized`，紧接着同步投递 `Redraw`。
    ///
    /// 层的更新总是做，投递才需要 `ready`：`Created` 之前 AppKit 的初始回调只更新层。
    pub(crate) fn sync_geometry(&self, force: bool) {
        let Some(shared) = self.shared() else {
            return;
        };
        let scale = self.scale_factor();
        let size = self.size_points();
        let drawable = size.to_drawable(scale);
        let layer = self.metal_layer();
        if layer.contentsScale() != scale {
            layer.setContentsScale(scale);
        }
        if !shared.ready.get() {
            return;
        }
        let state = GeometryState {
            size,
            scale,
            drawable,
        };
        if !force && shared.last_geometry.get() == Some(state) {
            return;
        }
        let metal = Self::uses_metal_display_link();
        if metal {
            self.stop_metal_link();
        }
        shared.last_geometry.set(Some(state));
        shared.dispatch(Event::Resized {
            size,
            scale,
            drawable_size: drawable,
        });
        // 同步重绘：不等下一轮 runloop，否则实时缩放时窗口已经变了而内容还是旧尺寸。
        // 这一帧同时满足此前挂起的重绘请求；runloop 里已排的 `tekesPerformRedraw` 到点时
        // 看到标志已清，什么也不做。
        shared.redraw_pending.set(false);
        shared.dispatch(Event::Redraw);
        if metal && shared.animating.get() && !self.ivars().live_resizing.get() {
            self.schedule_metal_start();
        }
    }
}

/// Prefer current divider cursors while retaining compatibility with older macOS.
#[allow(deprecated)]
fn resize_cursor(horizontal: bool) -> Retained<objc2_app_kit::NSCursor> {
    use objc2::ClassType;
    use objc2_app_kit::NSCursor;
    let selector = if horizontal {
        sel!(columnResizeCursor)
    } else {
        sel!(rowResizeCursor)
    };
    // SAFETY: query the class before calling selectors introduced by newer AppKit.
    let supported: objc2::runtime::Bool =
        unsafe { msg_send![NSCursor::class(), respondsToSelector: selector] };
    match (horizontal, supported.as_bool()) {
        (true, true) => NSCursor::columnResizeCursor(),
        (false, true) => NSCursor::rowResizeCursor(),
        (true, false) => NSCursor::resizeLeftRightCursor(),
        (false, false) => NSCursor::resizeUpDownCursor(),
    }
}

fn should_yield_display_link(
    can_dispatch: bool,
    yield_flag: bool,
    last_end: f64,
    callback_time: f64,
    duration: f64,
) -> bool {
    // A nested AppKit loop (e.g. NSAlert.runModal) keeps ticking while the
    // window handler is borrowed. A CADisplayLink tick has no drawable to
    // retain. Let the next live tick advance time instead of replaying
    // missed presentations on the input thread when the handler returns.
    if !can_dispatch || yield_flag {
        return true;
    }
    let min_idle_gap = if duration.is_finite() && duration > 0.0 {
        (duration * 0.15).clamp(0.001, 0.004)
    } else {
        0.002
    };
    last_end > 0.0 && callback_time >= last_end && (callback_time - last_end) < min_idle_gap
}

fn animation_frame_overran(callback_time: f64, finished_time: f64, duration: f64) -> bool {
    duration.is_finite()
        && duration > 0.0
        && finished_time > callback_time
        && (finished_time - callback_time) >= duration * 0.75
}

pub(crate) fn hit_test_cursor_icon(
    regions: &[crate::CursorRegion],
    point: Point,
) -> Option<crate::CursorIcon> {
    regions
        .iter()
        .rev()
        .find(|r| {
            point.x >= r.origin.x
                && point.x < r.origin.x + r.size.width
                && point.y >= r.origin.y
                && point.y < r.origin.y + r.size.height
        })
        .map(|r| r.icon)
}

pub(crate) fn is_structural_accessibility_change(
    nodes: &[crate::accessibility::AccessibilityNode],
    previous: &[crate::accessibility::AccessibilityNode],
) -> bool {
    nodes.len() != previous.len()
        || nodes.iter().zip(previous).any(|(a, b)| {
            a.key != b.key
                || a.parent != b.parent
                || a.role != b.role
                || a.frame != b.frame
                || a.label != b.label
                || a.description != b.description
                || a.enabled != b.enabled
                || a.expanded != b.expanded
                || a.invalid != b.invalid
                || a.required != b.required
                || a.read_only != b.read_only
        })
}

#[cfg(test)]
mod tests {
    use super::is_structural_accessibility_change;
    use crate::accessibility::{AccessibilityKey, AccessibilityNode, AccessibilityRole};
    use crate::event::{Point, Size};
    use crate::placement::Rect;

    fn text_node(value: &str, selection: std::ops::Range<usize>) -> AccessibilityNode {
        AccessibilityNode {
            key: AccessibilityKey {
                component: 1,
                part: None,
            },
            parent: None,
            role: AccessibilityRole::TextField,
            frame: Rect {
                origin: Point::default(),
                size: Size {
                    width: 120.0,
                    height: 32.0,
                },
            },
            label: "Search".into(),
            value: Some(value.into()),
            description: None,
            enabled: true,
            focused: true,
            selected: false,
            expanded: None,
            invalid: false,
            required: false,
            text_selection: Some(selection),
            read_only: false,
            can_show_menu: false,
        }
    }

    #[test]
    fn text_value_and_selection_edits_are_not_structural_layout_changes() {
        let before = [text_node("a", 1..1)];
        let after = [text_node("ab", 2..2)];
        assert!(!is_structural_accessibility_change(&after, &before));

        let mut moved = after.clone();
        moved[0].frame.size.width = 160.0;
        assert!(is_structural_accessibility_change(&moved, &before));
    }

    #[test]
    fn mouse_move_coalescer_keeps_latest_and_preserves_click_and_key_ordering() {
        use super::MouseMoveCoalescer;
        use crate::event::{Modifiers, MouseEvent, MouseEventKind};

        let mut coalescer = MouseMoveCoalescer::default();
        for i in 1..=50 {
            let scheduled = coalescer.push(MouseEvent {
                kind: MouseEventKind::Moved,
                position: Point {
                    x: i as f64,
                    y: (i * 2) as f64,
                },
                modifiers: Modifiers::default(),
            });
            assert_eq!(
                scheduled,
                i == 1,
                "only first move in a runloop burst schedules a flush"
            );
        }
        let flushed = coalescer
            .flush_scheduled_callback()
            .expect("latest move flushed");
        assert_eq!(flushed.position, Point { x: 50.0, y: 100.0 });
        assert!(coalescer.flush_scheduled_callback().is_none());

        // Burst of moves followed by click/key flushes the latest move synchronously
        // before the click/key, and the deferred callback becomes a no-op.
        assert!(coalescer.push(MouseEvent {
            kind: MouseEventKind::Moved,
            position: Point { x: 10.0, y: 20.0 },
            modifiers: Modifiers::default(),
        }));
        assert!(!coalescer.push(MouseEvent {
            kind: MouseEventKind::Moved,
            position: Point { x: 42.0, y: 84.0 },
            modifiers: Modifiers::default(),
        }));
        let pre_click = coalescer.take().expect("flushed before click");
        assert_eq!(pre_click.position, Point { x: 42.0, y: 84.0 });
        assert!(coalescer.flush_scheduled_callback().is_none());

        // A subsequent move pushed after synchronous take while flush is still
        // scheduled is still delivered when the scheduled callback runs.
        assert!(coalescer.push(MouseEvent {
            kind: MouseEventKind::Moved,
            position: Point { x: 5.0, y: 5.0 },
            modifiers: Modifiers::default(),
        }));
        assert_eq!(coalescer.take().unwrap().position, Point { x: 5.0, y: 5.0 });
        assert!(!coalescer.push(MouseEvent {
            kind: MouseEventKind::Moved,
            position: Point { x: 99.0, y: 11.0 },
            modifiers: Modifiers::default(),
        }));
        assert_eq!(
            coalescer.flush_scheduled_callback().unwrap().position,
            Point { x: 99.0, y: 11.0 }
        );
    }

    #[test]
    fn accessibility_diff_preserves_add_update_remove_parity_at_linear_scale() {
        use super::compute_accessibility_diff;
        use crate::accessibility::AccessibilityRange;

        let make_node = |id: u64, value: &str, selected: bool, focused: bool, sel: usize| {
            let mut node = text_node(value, sel..sel);
            node.key = AccessibilityKey {
                component: id,
                part: None,
            };
            node.selected = selected;
            node.focused = focused;
            node
        };

        let previous: Vec<_> = (1..=2000)
            .map(|id| make_node(id, "v0", false, id == 1, 0))
            .collect();
        let mut current: Vec<_> = (2..=2001)
            .map(|id| make_node(id, "v0", false, id == 500, 0))
            .collect();
        // Update value on id=10, selected on id=20, text_selection on id=30, slider range on id=40.
        current[10 - 2].value = Some("v1".into());
        current[20 - 2].selected = true;
        current[30 - 2].text_selection = Some(1..2);
        let mut prev_slider = previous.clone();
        prev_slider[40 - 1].role =
            AccessibilityRole::Slider(AccessibilityRange::new(0.0, 100.0).unwrap());
        current[40 - 2].role =
            AccessibilityRole::Slider(AccessibilityRange::new(0.0, 200.0).unwrap());

        let start = std::time::Instant::now();
        let diff = compute_accessibility_diff(&current, &prev_slider);
        let published = crate::accessibility::AccessibilityNodes::default();
        published.replace(current);
        let snapshot = published.snapshot();
        let positions = snapshot.positions();
        let elapsed = start.elapsed();

        assert_eq!(positions.len(), 2000);
        assert!(!positions.contains_key(&AccessibilityKey {
            component: 1,
            part: None,
        }));
        assert!(positions.contains_key(&AccessibilityKey {
            component: 2001,
            part: None,
        }));
        assert!(diff.structural);
        assert!(diff.focus_changed);
        assert_eq!(
            diff.value_changed,
            vec![
                AccessibilityKey {
                    component: 10,
                    part: None
                },
                AccessibilityKey {
                    component: 20,
                    part: None
                },
                AccessibilityKey {
                    component: 40,
                    part: None
                },
            ]
        );
        assert_eq!(
            diff.selection_changed,
            vec![AccessibilityKey {
                component: 30,
                part: None
            }]
        );
        assert!(
            elapsed < std::time::Duration::from_millis(250),
            "O(N) diff over 2000 nodes should be fast, took {elapsed:?}"
        );
    }

    #[test]
    fn direct_cursor_hit_test_preserves_text_pointer_resize_and_precedence() {
        use super::hit_test_cursor_icon;
        use crate::{CursorIcon, CursorRegion};

        let regions = vec![
            CursorRegion {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size {
                    width: 200.0,
                    height: 100.0,
                },
                icon: CursorIcon::IBeam,
            },
            CursorRegion {
                origin: Point { x: 40.0, y: 20.0 },
                size: Size {
                    width: 80.0,
                    height: 24.0,
                },
                icon: CursorIcon::PointingHand,
            },
            CursorRegion {
                origin: Point { x: 100.0, y: 0.0 },
                size: Size {
                    width: 8.0,
                    height: 100.0,
                },
                icon: CursorIcon::ResizeHorizontal,
            },
            CursorRegion {
                origin: Point { x: 220.0, y: 50.0 },
                size: Size {
                    width: 100.0,
                    height: 8.0,
                },
                icon: CursorIcon::ResizeVertical,
            },
        ];

        assert_eq!(
            hit_test_cursor_icon(&regions, Point { x: 10.0, y: 10.0 }),
            Some(CursorIcon::IBeam)
        );
        assert_eq!(
            hit_test_cursor_icon(&regions, Point { x: 60.0, y: 30.0 }),
            Some(CursorIcon::PointingHand)
        );
        // Back-to-front precedence: top-level splitter overrides link & text underneath.
        assert_eq!(
            hit_test_cursor_icon(&regions, Point { x: 104.0, y: 30.0 }),
            Some(CursorIcon::ResizeHorizontal)
        );
        assert_eq!(
            hit_test_cursor_icon(&regions, Point { x: 250.0, y: 54.0 }),
            Some(CursorIcon::ResizeVertical)
        );
        assert_eq!(
            hit_test_cursor_icon(&regions, Point { x: 400.0, y: 400.0 }),
            None
        );
    }

    #[test]
    fn nested_run_loop_skips_stale_ticks_and_resumes_on_the_next_live_frame() {
        let period = 1.0 / 60.0;
        let last_end = 10.0;
        for tick in 1..=132 {
            let now = last_end + f64::from(tick) * period;
            assert!(super::should_yield_display_link(
                false, false, last_end, now, period
            ));
        }
        let resumed = last_end + 133.0 * period;
        assert!(!super::should_yield_display_link(
            true, false, last_end, resumed, period
        ));
    }

    #[test]
    fn display_link_yield_breaks_overrun_and_preserves_healthy_cadence() {
        use super::{animation_frame_overran, should_yield_display_link};
        // 120Hz healthy: 3ms work, 5.3ms gap -> no overrun, no yield.
        let d120 = 1.0 / 120.0;
        assert!(!animation_frame_overran(10.0, 10.003, d120));
        assert!(!should_yield_display_link(
            true, false, 10.003, 10.0083, d120
        ));

        // 30Hz healthy: 4ms work, 29.3ms gap -> no overrun, no yield.
        let d30 = 1.0 / 30.0;
        assert!(!animation_frame_overran(10.0, 10.004, d30));
        assert!(!should_yield_display_link(
            true, false, 10.004, 10.0333, d30
        ));

        // 30Hz FIFO-blocked: 31ms work (>= 75% of 33.3ms) -> overrun forces next tick to yield.
        assert!(animation_frame_overran(10.0, 10.031, d30));
        assert!(should_yield_display_link(true, true, 10.031, 10.066, d30));

        // Back-to-back tick with only 0.15ms idle gap yields even without overrun flag.
        assert!(should_yield_display_link(
            true, false, 10.031, 10.03115, d30
        ));
        // After yielding once and giving the run loop room, normal ticks resume.
        assert!(!should_yield_display_link(true, false, 10.031, 10.066, d30));
    }
}
