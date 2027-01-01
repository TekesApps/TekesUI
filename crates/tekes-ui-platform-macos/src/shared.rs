//! 引擎侧句柄 `Window`、`WindowHandler` trait，以及事件分发核心 `Shared`。
//!
//! # 重入
//!
//! 引擎在 `handle` 里调用 `Window` 的方法（`set_title`、`close`、`set_content_size` 等），
//! AppKit 往往在这些调用里同步回调我们的视图或委托（`setFrameSize:`、`windowWillClose:`……），
//! 回调又想投递事件。如果直接再调一次 `handle`，就会对同一个 `&mut handler` 产生两个可变引用，
//! 对 `RefCell` 则是二次借用而 panic。
//!
//! 规则：
//! 1. `RefCell` 的借用永远不跨越任何外部调用（AppKit 调用、`handle`）。取出、放回都是一条语句内完成。
//! 2. 处理器用“取走再放回”的方式使用：分发期间 `handler` 槽是 `None`。
//! 3. `dispatching` 标志标记有一个分发循环正在运行。重入的 `dispatch` 只把事件放进队列就返回，
//!    由外层循环在当前 `handle` 返回后按顺序投递。事件的顺序因此保持，且任何时刻最多一个 `handle` 在运行。
//! 4. 队列里相邻重复的 `Redraw` 合并。
//!
//! `Window` 本身只是一组 `Retained` 引用和一个 `Rc<Shared>`，每次分发时临时构造，
//! 不持有任何 `RefCell` 借用，所以 `handle` 里随便调它的方法都不会二次借用。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventType, NSWindow, NSWindowButton};
use objc2_foundation::{MainThreadMarker, NSSize, NSString};

use crate::event::{Event, Size};
use crate::menu::CommandId;
use crate::placement::{PlacementReport, ScreenInfo};
use crate::view::TekesView;

// Opt-in finite geometry receipts; no timings, display-rate sampling or timers.
fn resize_review(message: std::fmt::Arguments<'_>) {
    #[cfg(debug_assertions)]
    {
        static RESIZE_REVIEW_PATH: std::sync::OnceLock<Option<std::ffi::OsString>> =
            std::sync::OnceLock::new();
        if let Some(path) =
            RESIZE_REVIEW_PATH.get_or_init(|| std::env::var_os("TEKESUI_RESIZE_REVIEW"))
        {
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(file, "{message}");
            }
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = message;
}

pub(crate) fn draw_diagnostic_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var_os("TEKESUI_APPHOST_DRAW_DIAGNOSTIC").as_deref() == Some("1".as_ref())
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccessibilityPublishTiming {
    pub validate_ns: u64,
    pub copy_ns: u64,
    pub view_diff_ns: u64,
    pub notify_ns: u64,
    pub node_count: usize,
    pub layout_count: usize,
    pub elements_count: usize,
    pub structural: bool,
    pub focus_changed: bool,
    pub value_changed_count: usize,
    pub selection_changed_count: usize,
}

/// 引擎实现的处理器。平台层在主线程上同步调用，一次只有一个调用在运行。
pub trait WindowHandler: 'static {
    fn allows_app_quit(&self) -> bool {
        true
    }
    /// Availability of an engine menu command, including a custom About item.
    /// AppKit can query repeatedly. Read window state without calling AppKit.
    /// Standard system actions such as New Window and Close use their own rules.
    fn command_enabled(&self, _id: CommandId) -> bool {
        true
    }
    /// Optional title for the standard `⌘W` menu item while this window is
    /// targeted (e.g. `"Close Tab"`). `None` uses `"Close Window"`.
    fn close_menu_title(&self) -> Option<&'static str> {
        None
    }
    /// Pure query controlling whether the standard `File -> Close` menu item and
    /// `⌘W` shortcut are currently enabled (e.g. false during IME preedit or modal).
    fn close_menu_enabled(&self) -> bool {
        true
    }
    /// Handle the `⌘W` menu shortcut before falling back to `performClose:`
    /// (`Event::CloseRequested`). Return `true` if consumed (e.g. closed an
    /// active tab). Clicking the red close button bypasses this hook.
    fn handle_close_shortcut(&mut self, _window: &mut Window) -> bool {
        false
    }
    fn handle(&mut self, event: Event, window: &mut Window);
}

/// 最近一次投递给引擎的几何信息，用来去重。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GeometryState {
    pub size: Size,
    pub scale: f64,
    pub drawable: (u32, u32),
}

#[derive(Clone)]
pub(crate) struct Objects {
    pub window: Retained<NSWindow>,
    pub view: Retained<TekesView>,
}

struct ProvidedFrame {
    layer: Retained<objc2_quartz_core::CAMetalLayer>,
    drawable: Retained<objc2::runtime::ProtocolObject<dyn objc2_quartz_core::CAMetalDrawable>>,
}

enum QueuedKind {
    Event(Event),
    CloseShortcut,
}

struct QueuedEvent {
    accessibility_authority:
        Option<std::rc::Rc<dyn crate::accessibility::AccessibilityGeometryLease>>,
    kind: QueuedKind,
    drawable: Option<ProvidedFrame>,
}

pub(crate) struct Shared {
    pub(crate) wake_state: std::sync::Arc<crate::wake::WakeState>,
    pub presentation: std::sync::Arc<crate::presentation::PresentationObserver>,
    pub caret_scheduled: Cell<bool>,
    pub text_input: RefCell<Option<crate::event::TextInputState>>,
    pub accessibility_nodes: crate::accessibility::AccessibilityNodes,
    pub content_geometry:
        RefCell<Option<std::rc::Rc<dyn crate::accessibility::AccessibilityGeometryLease>>>,
    pub accessibility_text_layouts: RefCell<
        HashMap<
            crate::accessibility::AccessibilityKey,
            crate::accessibility::AccessibilityTextLayout,
        >,
    >,
    pub accessibility_elements: RefCell<
        HashMap<
            crate::accessibility::AccessibilityKey,
            Retained<crate::accessibility::NativeAccessibilityElement>,
        >,
    >,
    pub mtm: MainThreadMarker,
    handler: RefCell<Option<Box<dyn WindowHandler>>>,
    queue: RefCell<VecDeque<QueuedEvent>>,
    pub(crate) dispatching: Cell<bool>,
    // AppKit requires the original native down, even when a component first
    // offers its unhandled drag later. Never retain a RefCell borrow over AppKit.
    pub(crate) titlebar_drag_origin: RefCell<Option<Retained<NSEvent>>>,
    // Native zoom may run a nested resize loop. Release the Rust handler first.
    pending_titlebar_zoom: Cell<bool>,
    pending_perform_close: Cell<bool>,
    cached_close_menu_title: Cell<Option<&'static str>>,
    pub(crate) new_window_command: Cell<Option<CommandId>>,
    pub(crate) toolbar_row_height: Cell<Option<f64>>,
    toolbar_aligning: Cell<bool>,
    toolbar_alignment_pending: Cell<bool>,
    pub redraw_pending: Cell<bool>,
    pub redraw_scheduled: Cell<bool>,
    pub redraw_generation: Cell<u64>,
    pub last_geometry: Cell<Option<GeometryState>>,
    pub last_motion: Cell<Option<bool>>,
    pub last_reduce_transparency: Cell<Option<bool>>,
    pub last_font_scale: Cell<Option<u32>>,
    pub last_accent_color: Cell<Option<[u32; 4]>>,
    pub last_appearance: Cell<Option<(bool, bool)>>,
    pub requested_vibrancy: Cell<Option<crate::config::WindowVibrancy>>,
    vibrancy_view: RefCell<Option<Retained<objc2_app_kit::NSVisualEffectView>>>,
    objects: RefCell<Option<Objects>>,
    /// 窗口摆放的选择结果（autosave 恢复了位置时为 None）。
    pub placement: RefCell<Option<PlacementReport>>,
    /// `Created` 已经投递。在此之前视图收到的回调（初始 setFrameSize 等）不投递事件。
    pub ready: Cell<bool>,
    pub closed: Cell<bool>,
    pub primary: Cell<bool>,
    pub reopenable: Cell<bool>,
    pub dormant: Cell<bool>,
    pub pending_wake_while_dormant: Cell<bool>,
    pub exclusive_restore: RefCell<Vec<std::rc::Weak<Shared>>>,
    pub exclusive_key: RefCell<Option<std::rc::Weak<Shared>>>,
    /// 统计：用于示例和测试。
    pub redraw_count: Cell<u64>,
    /// 持续动画模式是否开着（`Window::set_animating`）。
    pub animating: Cell<bool>,
    /// 显示链接回调被调用的总次数（不论动画模式开没开，用来验证关掉之后真的静默）。
    pub link_callbacks: Cell<u64>,
    pub metal_reentrant_queued: Cell<u64>,
    /// 其中作为 `AnimationFrame` 投递给引擎的次数。
    pub animation_frames: Cell<u64>,
    pub(crate) ax_publish_timing: Cell<AccessibilityPublishTiming>,
    #[cfg(feature = "selftest")]
    pub(crate) focus_loss_epoch: Cell<u64>,
    #[cfg(feature = "selftest")]
    pub(crate) pointer_epoch: Cell<u64>,
    #[cfg(feature = "selftest")]
    pub(crate) expected_window_dark: Cell<Option<bool>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("ready", &self.ready.get())
            .field("closed", &self.closed.get())
            .field("dormant", &self.dormant.get())
            .finish_non_exhaustive()
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        crate::wake::native::unregister(&self.wake_state);
    }
}

impl Shared {
    pub fn new(mtm: MainThreadMarker, handler: Box<dyn WindowHandler>) -> Rc<Shared> {
        let initial_close_title = handler.close_menu_title();
        Rc::new(Shared {
            wake_state: Default::default(),
            presentation: Default::default(),
            caret_scheduled: Cell::new(false),
            text_input: RefCell::new(None),
            accessibility_nodes: Default::default(),
            content_geometry: RefCell::new(None),
            accessibility_text_layouts: RefCell::new(HashMap::new()),
            accessibility_elements: RefCell::new(HashMap::new()),
            mtm,
            handler: RefCell::new(Some(handler)),
            queue: RefCell::new(VecDeque::new()),
            dispatching: Cell::new(false),
            titlebar_drag_origin: RefCell::new(None),
            pending_titlebar_zoom: Cell::new(false),
            pending_perform_close: Cell::new(false),
            cached_close_menu_title: Cell::new(initial_close_title),
            new_window_command: Cell::new(None),
            toolbar_row_height: Cell::new(None),
            toolbar_aligning: Cell::new(false),
            toolbar_alignment_pending: Cell::new(false),
            redraw_pending: Cell::new(false),
            redraw_scheduled: Cell::new(false),
            redraw_generation: Cell::new(0),
            last_geometry: Cell::new(None),
            last_motion: Cell::new(None),
            last_reduce_transparency: Cell::new(None),
            last_font_scale: Cell::new(None),
            last_accent_color: Cell::new(None),
            last_appearance: Cell::new(None),
            requested_vibrancy: Cell::new(None),
            vibrancy_view: RefCell::new(None),
            objects: RefCell::new(None),
            placement: RefCell::new(None),
            ready: Cell::new(false),
            closed: Cell::new(false),
            primary: Cell::new(false),
            reopenable: Cell::new(false),
            dormant: Cell::new(false),
            pending_wake_while_dormant: Cell::new(false),
            exclusive_restore: RefCell::new(Vec::new()),
            exclusive_key: RefCell::new(None),
            redraw_count: Cell::new(0),
            animating: Cell::new(false),
            link_callbacks: Cell::new(0),
            metal_reentrant_queued: Cell::new(0),
            animation_frames: Cell::new(0),
            ax_publish_timing: Cell::new(AccessibilityPublishTiming::default()),
            #[cfg(feature = "selftest")]
            focus_loss_epoch: Cell::new(0),
            #[cfg(feature = "selftest")]
            pointer_epoch: Cell::new(0),
            #[cfg(feature = "selftest")]
            expected_window_dark: Cell::new(None),
        })
    }

    pub(crate) fn is_inactive_surface(&self) -> bool {
        self.closed.get() || self.dormant.get()
    }

    pub(crate) fn command_enabled(&self, command: CommandId) -> bool {
        // A nested menu update during handle() cannot consult the handler
        // until HandlerGuard restores it. Never enable an unvalidated action.
        self.handler
            .try_borrow()
            .is_ok_and(|slot| slot.as_ref().is_some_and(|h| h.command_enabled(command)))
    }

    pub(crate) fn close_menu_title(&self) -> Option<&'static str> {
        if let Ok(guard) = self.handler.try_borrow()
            && let Some(handler) = guard.as_ref()
        {
            let title = handler.close_menu_title();
            self.cached_close_menu_title.set(title);
            return title;
        }
        self.cached_close_menu_title.get()
    }

    pub(crate) fn close_menu_enabled(&self) -> bool {
        self.handler
            .try_borrow()
            .is_ok_and(|slot| slot.as_ref().is_some_and(|h| h.close_menu_enabled()))
    }

    pub(crate) fn can_dispatch_synchronously(&self) -> bool {
        !self.dispatching.get()
    }

    /// Metal updates keep their drawable across reentrant AppKit callbacks. The
    /// thread-local handoff is installed only when this queued handler runs.
    pub(crate) fn dispatch_metal_frame(
        self: &Rc<Self>,
        frame: crate::AnimationFrame,
        layer: Retained<objc2_quartz_core::CAMetalLayer>,
        drawable: Retained<objc2::runtime::ProtocolObject<dyn objc2_quartz_core::CAMetalDrawable>>,
    ) {
        if self.dispatching.get() {
            self.metal_reentrant_queued
                .set(self.metal_reentrant_queued.get() + 1);
        }
        self.enqueue(QueuedEvent {
            accessibility_authority: None,
            kind: QueuedKind::Event(Event::AnimationFrame(frame)),
            drawable: Some(ProvidedFrame { layer, drawable }),
        });
    }

    /// Release queued drawables before reconfiguring their layer. Restore the
    /// ordinary event queue before dropping Objective-C objects (may reenter).
    pub(crate) fn discard_metal_frames(&self) {
        let mut pending = std::mem::take(&mut *self.queue.borrow_mut());
        let mut discarded = Vec::new();
        while let Some(event) = pending.pop_front() {
            if event.drawable.is_some() {
                discarded.push(event);
            } else {
                self.queue.borrow_mut().push_back(event);
            }
        }
        drop(discarded);
    }

    pub(crate) fn discard_dormant_events(&self) {
        let mut pending = std::mem::take(&mut *self.queue.borrow_mut());
        let mut discarded = Vec::new();
        while let Some(item) = pending.pop_front() {
            match &item.kind {
                QueuedKind::Event(Event::Focus(false) | Event::QuitRequested) => {
                    self.queue.borrow_mut().push_back(item);
                }
                QueuedKind::Event(Event::Wake) => {
                    self.pending_wake_while_dormant.set(true);
                    discarded.push(item);
                }
                _ => discarded.push(item),
            }
        }
        drop(discarded);
    }

    pub(crate) fn dispatch_close_shortcut(self: &Rc<Self>) {
        if self.is_inactive_surface() {
            return;
        }
        self.enqueue(QueuedEvent {
            accessibility_authority: None,
            kind: QueuedKind::CloseShortcut,
            drawable: None,
        });
    }

    /// 投递一个事件。重入时在当前 handler 返回后按顺序处理。
    pub fn dispatch(self: &Rc<Self>, event: Event) {
        if matches!(event, Event::Focus(false) | Event::CloseRequested) {
            #[cfg(feature = "selftest")]
            self.focus_loss_epoch
                .set(self.focus_loss_epoch.get().wrapping_add(1));
            self.titlebar_drag_origin.borrow_mut().take();
            self.pending_titlebar_zoom.set(false);
        }
        let accessibility_authority = if matches!(event, Event::Accessibility { .. }) {
            self.content_geometry.borrow().clone()
        } else {
            None
        };
        self.enqueue(QueuedEvent {
            accessibility_authority,
            kind: QueuedKind::Event(event),
            drawable: None,
        });
    }

    fn enqueue(self: &Rc<Self>, queued: QueuedEvent) {
        if let QueuedKind::Event(Event::Resized { size, .. }) = &queued.kind {
            resize_review(format_args!(
                "WINDOW_GEOMETRY width={} height={} handler_busy={}",
                size.width,
                size.height,
                self.dispatching.get()
            ));
        }
        if self.closed.get() && !matches!(queued.kind, QueuedKind::Event(Event::CloseRequested)) {
            return;
        }
        if self.dormant.get() {
            match &queued.kind {
                QueuedKind::Event(Event::Focus(false) | Event::QuitRequested) => {}
                QueuedKind::Event(Event::Wake) => {
                    self.pending_wake_while_dormant.set(true);
                    return;
                }
                _ => return,
            }
        }
        {
            let mut queue = self.queue.borrow_mut();
            if matches!(queued.kind, QueuedKind::Event(Event::Redraw))
                && queue
                    .back()
                    .is_some_and(|q| matches!(q.kind, QueuedKind::Event(Event::Redraw)))
            {
                return;
            }
            if matches!(queued.kind, QueuedKind::Event(Event::Focus(false)))
                && queue
                    .back()
                    .is_some_and(|q| matches!(q.kind, QueuedKind::Event(Event::Focus(false))))
            {
                return;
            }
            queue.push_back(queued);
        }
        if self.dispatching.replace(true) {
            return;
        }
        let _dispatch_guard = DispatchGuard(&self.dispatching);
        loop {
            let next = self.queue.borrow_mut().pop_front();
            let Some(QueuedEvent {
                accessibility_authority,
                kind,
                drawable,
            }) = next
            else {
                break;
            };
            match kind {
                QueuedKind::Event(mut event) => {
                    if let Event::Accessibility { target, .. } = &event {
                        // Queued/reentrant native actions retain their original whole-batch
                        // lease. A replacement cannot authorize an event from the old batch.
                        let authorized = match accessibility_authority.as_ref() {
                            Some(p) => p.authorizes_target(*target),
                            None => self.content_geometry.borrow().is_none(),
                        };
                        if !authorized {
                            continue;
                        }
                    }
                    if drawable.is_some() && (self.is_inactive_surface() || !self.animating.get()) {
                        continue;
                    }
                    if let Event::AnimationFrame(frame) = &mut event {
                        frame.dispatch_time = objc2_quartz_core::CACurrentMediaTime();
                    }
                    let taken = self.handler.borrow_mut().take();
                    let Some(handler) = taken else { break };
                    let mut handler_guard = HandlerGuard {
                        slot: &self.handler,
                        closed: &self.closed,
                        handler: Some(handler),
                    };
                    if event == Event::Redraw {
                        self.redraw_count.set(self.redraw_count.get() + 1);
                        if let Some(objects) = self.objects() {
                            let size = objects.view.size_points();
                            resize_review(format_args!(
                                "WINDOW_REDRAW width={} height={}",
                                size.width, size.height
                            ));
                        }
                    }
                    let mut window = Window::new(self.clone());
                    let handler = handler_guard.handler.as_mut().expect("handler present");
                    if let Some(frame) = drawable {
                        crate::presentation::with_provided_drawable(
                            &frame.layer,
                            frame.drawable,
                            || handler.handle(event, &mut window),
                        );
                    } else {
                        handler.handle(event, &mut window);
                    }
                    // Closing an auxiliary window does not end NSApp.run. HandlerGuard
                    // retires or restores the handler when dropped outside borrows.
                    drop(handler_guard);
                }
                QueuedKind::CloseShortcut => {
                    if self.is_inactive_surface() {
                        continue;
                    }
                    let taken = self.handler.borrow_mut().take();
                    let Some(handler) = taken else { break };
                    let mut handler_guard = HandlerGuard {
                        slot: &self.handler,
                        closed: &self.closed,
                        handler: Some(handler),
                    };
                    let mut window = Window::new(self.clone());
                    let handler = handler_guard.handler.as_mut().expect("handler present");
                    let consumed = handler.handle_close_shortcut(&mut window);
                    if !consumed && !self.is_inactive_surface() {
                        self.pending_perform_close.set(true);
                    }
                    drop(handler_guard);
                }
            }
        }
        drop(_dispatch_guard);
        crate::app::sync_close_menu_item(self.mtm);
        if self.pending_perform_close.replace(false)
            && !self.is_inactive_surface()
            && let Some(objects) = self.objects()
        {
            objects.window.performClose(None);
        }
        // Explicit selftest AX readiness runs only outside the mutable handler.
        #[cfg(feature = "selftest")]
        crate::selftest::run_published_step(self);
        // AppKit can synchronously resize through its whole zoom animation.
        // Starting it inside handle would queue every Resized/Redraw until the
        // animation returned. The handler is now restored, so each geometry
        // callback can draw without aliasing the original mutable handler.
        if self.pending_titlebar_zoom.replace(false)
            && !self.is_inactive_surface()
            && let Some(objects) = self.objects()
        {
            debug_assert!(self.handler.borrow().is_some());
            let before = self.redraw_count.get();
            objects.window.performZoom(None);
            resize_review(format_args!(
                "TITLEBAR_ZOOM handler_released=true redraws_during_zoom={}",
                self.redraw_count.get() - before
            ));
        }
    }

    fn toolbar_control_center(&self) -> Option<f64> {
        use objc2_app_kit::NSWindowStyleMask;
        if self.is_inactive_surface() {
            return None;
        }
        let height = self.toolbar_row_height.get()?;
        let objects = self.objects()?;
        let style = objects.window.styleMask();
        if !style.contains(NSWindowStyleMask::FullSizeContentView)
            || style.contains(NSWindowStyleMask::FullScreen)
        {
            return None;
        }
        let minimum = [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ]
        .into_iter()
        .filter_map(|kind| objects.window.standardWindowButton(kind))
        .filter(|button| !button.isHiddenOrHasHiddenAncestor())
        .map(|button| button.frame().size.height)
        .reduce(f64::max)?;
        Some(height.max(minimum) * 0.5)
    }

    pub(crate) fn align_toolbar_controls(self: &Rc<Self>) {
        // Our own origin writes synchronously emit the same frame notification.
        // The outer alignment owns all three buttons until its writes finish.
        if self.toolbar_aligning.get() {
            return;
        }
        let Some(center) = self.toolbar_control_center() else {
            return;
        };
        let Some(objects) = self.objects() else {
            return;
        };
        let controls = [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ];
        self.toolbar_aligning.set(true);
        for kind in controls {
            let Some(button) = objects.window.standardWindowButton(kind) else {
                continue;
            };
            if button.isHiddenOrHasHiddenAncestor() {
                continue;
            }
            // SAFETY: original AppKit button remains in its native view hierarchy.
            let Some(parent) = (unsafe { button.superview() }) else {
                continue;
            };
            let rect = objects
                .view
                .convertRect_fromView(button.bounds(), Some(&button));
            let target = objc2_foundation::NSRect::new(
                objc2_foundation::NSPoint::new(rect.origin.x, center - rect.size.height * 0.5),
                rect.size,
            );
            let native = parent.convertRect_fromView(target, Some(&objects.view));
            let old = button.frame();
            if (old.origin.y - native.origin.y).abs() > f64::EPSILON {
                // Only the vertical origin changes. Keep original native button,
                // parent, dimensions, horizontal position, actions and AX owner.
                button.setFrameOrigin(objc2_foundation::NSPoint::new(
                    old.origin.x,
                    native.origin.y,
                ));
            }
        }
        self.toolbar_aligning.set(false);
        // AppKit can reject the sending button's origin write while delivering
        // its native frame notification (#288). Other buttons still correct
        // synchronously. Check actual geometry after the whole pass; only a
        // remaining error needs one correction outside that setter's stack.
        let remaining = controls.into_iter().any(|kind| {
            let Some(button) = objects.window.standardWindowButton(kind) else {
                return false;
            };
            if button.isHiddenOrHasHiddenAncestor() {
                return false;
            }
            let rect = objects
                .view
                .convertRect_fromView(button.bounds(), Some(&button));
            (rect.origin.y + rect.size.height * 0.5 - center).abs() > 0.001
        });
        if remaining && !self.toolbar_alignment_pending.replace(true) {
            unsafe extern "C" {
                static _dispatch_main_q: c_void;
                fn dispatch_async_f(
                    queue: *const c_void,
                    context: *mut c_void,
                    work: extern "C" fn(*mut c_void),
                );
            }
            extern "C" fn correct(context: *mut c_void) {
                crate::ffi_boundary("Shared::align_toolbar_controls_correct", || {
                    // SAFETY: one main-queue callback owns this Box, created below
                    // on the main thread. Weak is never accessed on another thread
                    // and does not keep a closed/dropped window alive.
                    let weak = unsafe { Box::from_raw(context.cast::<std::rc::Weak<Shared>>()) };
                    if let Some(shared) = weak.upgrade() {
                        if !shared.is_inactive_surface() {
                            // Keep pending set throughout this attempt: synchronous
                            // notifications coalesce, and a failed attempt cannot
                            // schedule itself into an unbounded retry loop.
                            shared.align_toolbar_controls();
                        }
                        shared.toolbar_alignment_pending.set(false);
                    }
                });
            }
            let context = Box::into_raw(Box::new(Rc::downgrade(self))).cast();
            // SAFETY: same libdispatch main-queue mechanism as native wake and
            // selftest delivery; correct consumes this exact context once.
            unsafe { dispatch_async_f(&raw const _dispatch_main_q, context, correct) };
        }
    }

    /// 重新读取系统外观，变化了（或 `force`）就投递 `SystemAppearanceChanged`。
    pub fn check_appearance(self: &Rc<Self>, force: bool) {
        if !self.ready.get() || self.is_inactive_surface() {
            return;
        }
        let Some(o) = self.objects() else { return };
        let reduce =
            objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        if force || self.last_motion.get() != Some(reduce) {
            self.last_motion.set(Some(reduce));
            self.dispatch(Event::SystemMotionChanged(reduce));
        }
        let reduce_transparency = crate::appearance::reduce_transparency();
        if force || self.last_reduce_transparency.get() != Some(reduce_transparency) {
            self.last_reduce_transparency.set(Some(reduce_transparency));
            self.apply_vibrancy(reduce_transparency);
            self.dispatch(Event::SystemReduceTransparencyChanged(reduce_transparency));
        }
        let font_scale = crate::appearance::font_scale();
        let font_scale_bits = font_scale.to_bits();
        if force || self.last_font_scale.get() != Some(font_scale_bits) {
            self.last_font_scale.set(Some(font_scale_bits));
            self.dispatch(Event::SystemFontScaleChanged(font_scale));
        }
        if let Some(accent) = crate::appearance::control_accent_color_for_view(&o.view) {
            let accent_bits = accent.to_bits();
            if force || self.last_accent_color.get() != Some(accent_bits) {
                self.last_accent_color.set(Some(accent_bits));
                self.dispatch(Event::SystemAccentColorChanged(accent));
            }
        }
        let now = crate::appearance::read(&o.view);
        if !force && self.last_appearance.get() == Some(now) {
            return;
        }
        self.last_appearance.set(Some(now));
        self.dispatch(Event::SystemAppearanceChanged {
            dark: now.0,
            increase_contrast: now.1,
        });
    }

    pub(crate) fn apply_vibrancy(&self, reduce_transparency: bool) {
        use objc2::MainThreadOnly;
        use objc2_app_kit::{
            NSAutoresizingMaskOptions, NSColor, NSVisualEffectState, NSVisualEffectView,
        };

        if self.is_inactive_surface() {
            return;
        }
        let Some(o) = self.objects() else {
            return;
        };
        let resolved = crate::config::WindowVibrancy::resolve(
            self.requested_vibrancy.get(),
            reduce_transparency,
        );
        let was_first_responder = o.window.firstResponder().is_some_and(|responder| {
            std::ptr::eq(
                Retained::as_ptr(&responder).cast::<c_void>(),
                Retained::as_ptr(&o.view).cast::<c_void>(),
            )
        });
        if let Some(cfg) = resolved.config {
            let effect_view = {
                let existing = self.vibrancy_view.borrow().clone();
                if let Some(view) = existing {
                    view
                } else {
                    let created = NSVisualEffectView::initWithFrame(
                        NSVisualEffectView::alloc(self.mtm),
                        o.view.frame(),
                    );
                    created.setAutoresizingMask(
                        NSAutoresizingMaskOptions::ViewWidthSizable
                            | NSAutoresizingMaskOptions::ViewHeightSizable,
                    );
                    *self.vibrancy_view.borrow_mut() = Some(created.clone());
                    created
                }
            };
            effect_view.setMaterial(native_vibrancy_material(cfg.material));
            effect_view.setBlendingMode(native_vibrancy_blending_mode(cfg.blending_mode));
            effect_view.setState(NSVisualEffectState::FollowsWindowActiveState);
            effect_view.setEmphasized(cfg.emphasized);
            effect_view.setHidden(false);

            let already_mounted = o.window.contentView().is_some_and(|cv| {
                std::ptr::eq(
                    Retained::as_ptr(&cv).cast::<c_void>(),
                    Retained::as_ptr(&effect_view).cast::<c_void>(),
                )
            });
            if !already_mounted {
                let frame = o.view.frame();
                effect_view.setFrame(frame);
                o.view.setAutoresizingMask(
                    NSAutoresizingMaskOptions::ViewWidthSizable
                        | NSAutoresizingMaskOptions::ViewHeightSizable,
                );
                o.window.setContentView(Some(&effect_view));
                o.view.setFrame(effect_view.bounds());
                effect_view.addSubview(&o.view);
                if was_first_responder {
                    let _ = o.window.makeFirstResponder(Some(&o.view));
                }
            }
            o.window.setOpaque(false);
            o.window.setBackgroundColor(Some(&NSColor::clearColor()));
            o.view.set_vibrant(true);
        } else {
            o.view.set_vibrant(false);
            let existing = self.vibrancy_view.borrow().clone();
            if let Some(effect_view) = existing {
                effect_view.setState(NSVisualEffectState::Inactive);
                effect_view.setHidden(true);
                let mounted = o.window.contentView().is_some_and(|cv| {
                    std::ptr::eq(
                        Retained::as_ptr(&cv).cast::<c_void>(),
                        Retained::as_ptr(&effect_view).cast::<c_void>(),
                    )
                });
                if mounted {
                    let frame = effect_view.frame();
                    o.view.removeFromSuperview();
                    o.view.setFrame(frame);
                    o.window.setContentView(Some(&o.view));
                    if was_first_responder {
                        let _ = o.window.makeFirstResponder(Some(&o.view));
                    }
                }
                o.window.setOpaque(true);
                o.window
                    .setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
            }
        }
    }

    /// 应用结束时丢弃处理器，让它的 Drop 在 `run()` 返回之前执行。
    pub(crate) fn allows_app_quit(&self) -> bool {
        self.handler
            .borrow()
            .as_ref()
            .is_some_and(|h| h.allows_app_quit())
    }
    pub(crate) fn revoke_accessibility(&self) {
        if let Some(publication) = self.content_geometry.borrow_mut().take() {
            publication.revoke();
        }
        self.accessibility_nodes.borrow_mut().clear();
        self.accessibility_text_layouts.borrow_mut().clear();
        self.accessibility_elements.borrow_mut().clear();
    }
    pub(crate) fn objects(&self) -> Option<Objects> {
        self.objects.borrow().clone()
    }

    pub(crate) fn set_objects(&self, objects: Objects) {
        *self.objects.borrow_mut() = Some(objects);
    }

    pub fn finish(&self) {
        crate::app::restore_windows(self);
        crate::wake::native::unregister(&self.wake_state);
        self.closed.set(true);
        self.dormant.set(false);
        self.pending_wake_while_dormant.set(false);
        self.pending_perform_close.set(false);
        self.revoke_accessibility();
        self.text_input.borrow_mut().take();
        self.titlebar_drag_origin.borrow_mut().take();
        self.animating.set(false);
        self.discard_metal_frames();
        self.queue.borrow_mut().clear();
        let vibrancy_view = self.vibrancy_view.borrow_mut().take();
        let objects = self.objects.borrow_mut().take();
        if let Some(o) = &objects {
            o.view.cancel_pending_performs();
            o.view.invalidate_display_link();
            o.view.clear_tracking_areas();
        }
        let handler = self.handler.borrow_mut().take();
        drop(handler);
        drop(vibrancy_view);
        drop(objects);
    }

    /// 标记需要重绘（合并）。
    pub fn request_redraw(&self) {
        if self.is_inactive_surface() {
            return;
        }
        if begin_redraw_request(
            &self.redraw_pending,
            &self.redraw_scheduled,
            &self.redraw_generation,
        ) && let Some(o) = self.objects()
        {
            o.view.schedule_redraw();
        }
    }

    pub fn redraw_generation(&self) -> u64 {
        self.redraw_generation.get()
    }

    pub fn satisfy_pending_redraw(&self, generation: u64) {
        finish_redraw_request(&self.redraw_pending, &self.redraw_generation, generation);
    }
}

fn begin_redraw_request(
    pending: &Cell<bool>,
    scheduled: &Cell<bool>,
    generation: &Cell<u64>,
) -> bool {
    generation.set(generation.get().wrapping_add(1));
    pending.set(true);
    !scheduled.replace(true)
}

fn finish_redraw_request(pending: &Cell<bool>, generation: &Cell<u64>, expected_generation: u64) {
    if generation.get() == expected_generation {
        pending.set(false);
    }
}

/// 引擎持有的窗口句柄。只能在主线程使用，不是 `Send`。
///
/// 所有方法都可以在 `handle` 里随时调用。
#[derive(Debug)]
pub struct Window {
    shared: Rc<Shared>,
    window: Retained<NSWindow>,
    view: Retained<TekesView>,
}

impl Window {
    /// Opt this view into native attachment probes and deliveries.
    pub fn set_external_input_enabled(&self, enabled: bool) {
        self.view.set_external_input_enabled(enabled);
    }

    /// Answer the current synchronous external-input probe or delivery.
    pub fn accept_external_input(&self) {
        self.view.accept_external_input();
    }

    /// Route File → New Window (⌘N) to this window while it is key.
    /// Passing None restores the standard main-window reopen behavior.
    /// Finder and Dock reopen requests are independent of this registration.
    pub fn set_new_window_command(&self, command: Option<CommandId>) {
        self.shared.new_window_command.set(command);
    }

    /// Create another native window sharing this application's event loop.
    pub fn open_window(
        &self,
        config: crate::WindowConfig,
        handler: impl WindowHandler,
    ) -> crate::WindowHandle {
        crate::app::open_window(self.shared.mtm, config, handler, None)
    }

    /// Install this window's engine menus only while it is still the key
    /// window. Queued focus notifications from an older window are ignored.
    /// Standard App/Window menus and AppKit's window list are preserved.
    pub fn set_menu_bar(
        &self,
        bar: &crate::menu::MenuBar,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        self.set_menu_bar_with_file_items(bar, &[])
    }

    /// Install this window's engine menus and explicit standard File menu
    /// contributions only while it is still the key window.
    pub fn set_menu_bar_with_file_items(
        &self,
        bar: &crate::menu::MenuBar,
        file_items: &[crate::menu::MenuItem],
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        bar.validate_with_file_items(file_items)?;
        let app = objc2_app_kit::NSApplication::sharedApplication(self.shared.mtm);
        let app_delegate = app.delegate();
        let window_delegate = self.window.delegate();
        if app_delegate.is_none() && window_delegate.is_none() {
            return Err("window delegate is unavailable".into());
        }
        if !self.window.isKeyWindow() {
            return Ok(false);
        }
        if let Some(delegate) = app_delegate.as_ref() {
            let target: &AnyObject = delegate.as_ref();
            crate::menu_build::replace_engine_menus(self.shared.mtm, bar, file_items, target)?;
        } else if let Some(delegate) = window_delegate.as_ref() {
            let target: &AnyObject = delegate.as_ref();
            crate::menu_build::replace_engine_menus(self.shared.mtm, bar, file_items, target)?;
        }
        crate::app::sync_close_menu_item(self.shared.mtm);
        Ok(true)
    }

    /// Create Settings at this window's frame before its first presentation.
    /// Show Settings first, then hide the anchor and other visible app windows.
    pub fn open_exclusive_window(
        &self,
        config: crate::WindowConfig,
        handler: impl WindowHandler,
    ) -> crate::WindowHandle {
        crate::app::open_window(self.shared.mtm, config, handler, Some(&self.shared))
    }

    /// Match this window's frame, show the cover, then hide other app windows.
    /// Closing the auxiliary window restores only those previously visible windows;
    /// its original anchor adopts the cover's current frame.
    pub fn present_exclusive(&self, child: &crate::WindowHandle) {
        crate::app::present_exclusive(&child.shared, &self.shared);
    }

    /// UI-thread creation of a background-safe notification proxy. Clones do
    /// not retain this window; queued work is discarded when it closes.
    pub fn wake_proxy(&self) -> crate::WindowWake {
        crate::wake::native::register(&self.shared)
    }
    /// Visibility at this instant; a fully covered/minimized window cannot be
    /// used as evidence of visible presentation cadence.
    pub fn is_occluded(&self) -> bool {
        !self
            .window
            .occlusionState()
            .contains(objc2_app_kit::NSWindowOcclusionState::Visible)
    }

    /// Publish hover shapes after layout. AppKit restores the default cursor on exit.
    pub fn set_cursor_regions(&self, regions: Vec<crate::CursorRegion>) {
        self.view.set_cursor_regions(regions);
    }

    /// Whether a scroll gesture, momentum phase, or wheel settle window is active.
    pub fn is_scrolling(&self) -> bool {
        self.view.is_scrolling()
    }

    pub fn is_key_window(&self) -> bool {
        self.window.isKeyWindow()
    }

    /// Effective keyboard scope, including application activation. A background
    /// application's retained key window alone does not establish active input.
    pub fn is_active(&self) -> bool {
        objc2_app_kit::NSApplication::sharedApplication(self.shared.mtm).isActive()
            && self.window.isKeyWindow()
    }

    /// Enable optional drawable receipts for benchmarking; disabled in normal UI.
    pub fn set_presentation_timing(&self, enabled: bool) {
        if enabled && let Ok(mut frames) = self.shared.presentation.frames.lock() {
            frames.reserve(crate::presentation::MAX_PRESENTED_FRAMES);
        }
        self.shared
            .presentation
            .enabled
            .store(enabled, std::sync::atomic::Ordering::Relaxed);
    }
    /// Benchmark counters (provided drawable consumptions, ordinary acquisitions).
    pub fn drawable_acquisition_counts(&self) -> (u64, u64) {
        use std::sync::atomic::Ordering;
        (
            self.shared
                .presentation
                .provided_drawables
                .load(Ordering::Relaxed),
            self.shared
                .presentation
                .fallback_acquires
                .load(Ordering::Relaxed),
        )
    }

    pub fn metal_reentrant_queued(&self) -> u64 {
        self.shared.metal_reentrant_queued.get()
    }

    pub fn drawable_serial(&self) -> u64 {
        self.shared
            .presentation
            .serial
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn presented_frames(&self) -> Vec<crate::PresentedFrame> {
        self.shared
            .presentation
            .frames
            .lock()
            .map(|v| v.iter().copied().collect())
            .unwrap_or_default()
    }

    pub fn drain_presented_frames(&self) -> Vec<crate::PresentedFrame> {
        self.shared
            .presentation
            .frames
            .lock()
            .map(|mut v| v.drain(..).collect())
            .unwrap_or_default()
    }
    /// Enable Started/Finished provenance around text-owner key-downs. Legacy
    /// callback events are still delivered exactly once. Default is disabled.
    /// Reject changes during a key span, so the FIFO markers stay balanced.
    pub fn set_text_key_events(&self, enabled: bool) -> bool {
        !self.shared.is_inactive_surface() && self.view.set_text_key_events(enabled)
    }
    pub fn set_text_input_state(&self, state: Option<crate::event::TextInputState>) {
        if self.shared.closed.get() || (self.shared.dormant.get() && state.is_some()) {
            return;
        }
        let blink = state
            .as_ref()
            .is_some_and(|s| !s.read_only && s.selection.is_empty());
        let discard = crate::event::TextInputState::conversion_ended(
            self.shared.text_input.borrow().as_ref(),
            state.as_ref(),
        );
        *self.shared.text_input.borrow_mut() = state;
        if blink && !self.shared.caret_scheduled.replace(true) {
            self.view.schedule_caret_blink();
        }
        if let Some(context) = self.view.inputContext() {
            // Publish the cleared marked range before asking IMK to finish its
            // conversion. No RefCell borrow may survive a native callback.
            if discard {
                context.discardMarkedText();
            }
            context.invalidateCharacterCoordinates();
        }
    }
    pub fn last_accessibility_publish_timing(&self) -> AccessibilityPublishTiming {
        self.shared.ax_publish_timing.get()
    }
    /// Commit one accessibility geometry lease, or clear and revoke any previous publication.
    /// No borrowed store survives notification or host/native callbacks.
    pub fn set_accessibility_geometry_lease(
        &self,
        lease: Option<Rc<dyn crate::accessibility::AccessibilityGeometryLease>>,
    ) -> bool {
        let diag = draw_diagnostic_enabled();
        let t0 = diag.then(std::time::Instant::now);
        if diag {
            self.shared
                .ax_publish_timing
                .set(AccessibilityPublishTiming::default());
        }
        if lease.is_none() && !self.shared.is_inactive_surface() {
            if let Some(old) = self.shared.content_geometry.borrow_mut().take() {
                old.revoke();
            }
            let previous = self.shared.accessibility_nodes.replace(Vec::new());
            self.shared.accessibility_text_layouts.borrow_mut().clear();
            self.view.accessibility_nodes_changed(&previous);
            return false;
        }
        let lease = if self.shared.is_inactive_surface() {
            None
        } else {
            lease
        };
        if let Some(old) = self.shared.content_geometry.borrow().as_ref() {
            old.revoke();
        }
        let accepted = lease
            .as_ref()
            .is_some_and(|l| l.is_current() && l.is_valid());
        let t_validate = diag.then(std::time::Instant::now);
        let stored: Rc<dyn crate::accessibility::AccessibilityGeometryLease> = if accepted {
            lease.unwrap()
        } else {
            if let Some(l) = lease {
                l.revoke();
            }
            Rc::new(RevokedAccessibilityLease)
        };
        let (nodes, layouts) = (
            stored.nodes().to_vec(),
            stored.text_layouts().cloned().unwrap_or_default(),
        );
        let t_copy = diag.then(std::time::Instant::now);
        if diag {
            let mut timing = self.shared.ax_publish_timing.get();
            timing.node_count = nodes.len();
            timing.layout_count = layouts.len();
            if let (Some(a), Some(b), Some(c)) = (t0, t_validate, t_copy) {
                timing.validate_ns = b.duration_since(a).as_nanos() as u64;
                timing.copy_ns = c.duration_since(b).as_nanos() as u64;
            }
            self.shared.ax_publish_timing.set(timing);
        }
        *self.shared.content_geometry.borrow_mut() = Some(stored);
        let previous = self.shared.accessibility_nodes.replace(nodes);
        self.shared.accessibility_text_layouts.replace(layouts);
        self.view.accessibility_nodes_changed(&previous);
        accepted
    }
    pub fn accessibility_geometry_lease(
        &self,
    ) -> Option<Rc<dyn crate::accessibility::AccessibilityGeometryLease>> {
        if self.shared.is_inactive_surface() {
            return None;
        }
        self.shared
            .content_geometry
            .borrow()
            .as_ref()
            .filter(|p| p.is_current())
            .cloned()
    }
    pub fn set_accessibility_nodes(&self, nodes: Vec<crate::accessibility::AccessibilityNode>) {
        if self.shared.content_geometry.borrow().is_some() {
            return;
        }
        if self.shared.is_inactive_surface() {
            return;
        }
        let nodes = crate::accessibility::accept_accessibility_nodes(nodes);
        if *self.shared.accessibility_nodes.borrow() == nodes {
            return;
        }
        let previous = self.shared.accessibility_nodes.replace(nodes);
        self.view.accessibility_nodes_changed(&previous);
    }
    /// Replace per-owner shaped text layouts. Publish before the corresponding
    /// node snapshot so AX notifications observe matching text and geometry.
    /// This never changes keyboard focus, text selection, or IME ownership.
    /// Omitted keys are removed; invalid/duplicate keys fail closed as a batch.
    pub fn set_accessibility_text_layouts(
        &self,
        layouts: Vec<(
            crate::accessibility::AccessibilityKey,
            crate::accessibility::AccessibilityTextLayout,
        )>,
    ) {
        if self.shared.is_inactive_surface() {
            return;
        }
        if self.shared.content_geometry.borrow().is_some() {
            return;
        }
        let mut accepted = HashMap::new();
        for (key, layout) in layouts {
            if !layout.is_valid() || accepted.insert(key, layout).is_some() {
                accepted.clear();
                break;
            }
        }
        *self.shared.accessibility_text_layouts.borrow_mut() = accepted;
    }

    /// Owned readback of the accepted tree, after validation. Changing this
    /// copy never mutates native AX elements; publication still uses the setter.
    pub fn accessibility_nodes(&self) -> Vec<crate::accessibility::AccessibilityNode> {
        if self.shared.is_inactive_surface() {
            return Vec::new();
        }
        if let Some(p) = self.shared.content_geometry.borrow().as_ref() {
            return p.nodes().to_vec();
        }
        self.shared.accessibility_nodes.borrow().clone()
    }

    pub fn clipboard_text(&self) -> Option<String> {
        read_clipboard_text()
    }
    pub fn set_clipboard_text(&self, text: &str) {
        let _ = write_clipboard_text(text);
    }

    fn new(shared: Rc<Shared>) -> Window {
        let o = shared
            .objects()
            .expect("事件在窗口创建之前被投递，这是平台层的 bug");
        Window {
            window: o.window.clone(),
            view: o.view.clone(),
            shared,
        }
    }

    /// 请求在下一个显示周期重绘。同一周期内多次调用合并为一次 `Event::Redraw`。
    /// 在处理 `Redraw` 的过程中调用，表示“下一帧还要画”。
    pub fn request_redraw(&self) {
        self.shared.request_redraw();
    }

    pub fn redraw_generation(&self) -> u64 {
        self.shared.redraw_generation()
    }

    pub fn satisfy_pending_redraw(&self, generation: u64) {
        self.shared.satisfy_pending_redraw(generation);
    }

    /// 打开或关闭持续动画模式。
    ///
    /// 开着的时候，显示链接（`CADisplayLink`，随窗口所在屏幕的刷新率，ProMotion 上最高 120Hz）
    /// 每次刷新回调一次，平台层投递一个 [`Event::AnimationFrame`]；引擎在里面推进动画并画一帧。
    /// 关掉之后链接暂停，不再有任何回调，进程回到按需状态（空闲 0 CPU）。
    /// 重复设置同一个值无效果。
    ///
    /// 返回设置之后动画模式是否真的开着：需要 macOS 14（`NSView.displayLink(target:selector:)`），
    /// 系统不支持时开不起来，返回 false。关闭永远返回 false。
    pub fn set_animating(&self, animating: bool) -> bool {
        if self.shared.is_inactive_surface() {
            return false;
        }
        if self.shared.animating.get() == animating {
            return animating;
        }
        let on = animating && self.view.set_display_link_running(true);
        if !animating {
            self.view.set_display_link_running(false);
        }
        self.shared.animating.set(on);
        on
    }

    /// Live resize needs immediate geometry redraws even when animation is on.
    pub fn is_live_resizing(&self) -> bool {
        self.view.is_live_resizing()
    }

    /// 持续动画模式现在是否开着。
    pub fn is_animating(&self) -> bool {
        self.shared.animating.get()
    }

    /// 显示链接回调被调用的总次数（含动画模式关着时的，理论上关着时不增加），诊断用。
    pub fn display_link_callbacks(&self) -> u64 {
        self.shared.link_callbacks.get()
    }

    /// 作为 `AnimationFrame` 投递给引擎的次数，诊断用。
    pub fn animation_frame_count(&self) -> u64 {
        self.shared.animation_frames.get()
    }

    pub fn set_title(&self, title: &str) {
        let title = NSString::from_str(title);
        if self.window.title() == title {
            return;
        }
        self.window.setTitle(&title);
        // Title layout can reset the native buttons while its frame callbacks
        // are still active. Correct the final geometry after that layout returns.
        self.shared.align_toolbar_controls();
    }

    /// 视图尺寸，单位 pt。
    pub fn size(&self) -> Size {
        self.view.size_points()
    }

    /// Current native window-button bounds in this content view's coordinate
    /// space. Only visible buttons overlapping extended content participate.
    fn titlebar_controls_bounds(&self) -> Option<objc2_foundation::NSRect> {
        let size = self.size();
        let mut bounds: Option<objc2_foundation::NSRect> = None;
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = self.window.standardWindowButton(kind) {
                if button.isHiddenOrHasHiddenAncestor() {
                    continue;
                }
                let mut rect = self
                    .view
                    .convertRect_fromView(button.bounds(), Some(&button));
                // During a shrink AppKit can deliver the only redraw before the
                // titlebar's parent has moved to the new top edge. The button
                // still has the correct x, but its converted y is above the
                // view. Reserve its measured width at the unified row's target
                // center, just as align_toolbar_controls will place it.
                if rect.origin.y + rect.size.height <= 0.
                    && let Some(center) = self.shared.toolbar_control_center()
                {
                    rect.origin.y = center - rect.size.height * 0.5;
                }
                let right = rect.origin.x + rect.size.width;
                let bottom = rect.origin.y + rect.size.height;
                if right > 0.
                    && rect.origin.x < size.width
                    && bottom > 0.
                    && rect.origin.y < size.height
                {
                    bounds = Some(match bounds {
                        None => rect,
                        Some(previous) => {
                            let x = previous.origin.x.min(rect.origin.x);
                            let y = previous.origin.y.min(rect.origin.y);
                            objc2_foundation::NSRect::new(
                                objc2_foundation::NSPoint::new(x, y),
                                NSSize::new(
                                    (previous.origin.x + previous.size.width).max(right) - x,
                                    (previous.origin.y + previous.size.height).max(bottom) - y,
                                ),
                            )
                        }
                    });
                }
            }
        }
        bounds
    }

    /// Native unified-titlebar exclusion in this view's top-left point space.
    /// Height follows AppKit layout; the leading extent follows visible traffic
    /// lights instead of hard-coded window-control coordinates.
    pub fn titlebar_safe_area(&self) -> (f64, f64) {
        let size = self.size();
        let bounds = self.titlebar_controls_bounds();
        let size_height = if size.height.is_finite() {
            size.height.max(0.)
        } else {
            0.
        };
        let size_width = if size.width.is_finite() {
            size.width.max(0.)
        } else {
            0.
        };
        let height = self
            .titlebar_content_height()
            .max(bounds.map_or(0., |r| (r.origin.y + r.size.height).clamp(0., size_height)));
        let leading = bounds.map_or(0., |r| (r.origin.x + r.size.width).clamp(0., size_width));
        (height, leading)
    }

    /// Distance from the content edge to the first visible traffic light.
    /// Unlike the safe-area extent, this excludes the buttons themselves.
    pub fn titlebar_control_edge_inset(&self) -> Option<f64> {
        self.titlebar_controls_bounds().map(|r| r.origin.x.max(0.))
    }

    /// Vertical alignment reference for controls in the native window toolbar,
    /// in top-left content-view points. AppKit's toolbar allocation need not be
    /// symmetric around its traffic lights. None means native buttons do not
    /// overlap this content view (ordinary content or hidden/fullscreen chrome).
    /// Inline View toolbars continue to use their own arranged center.
    pub fn titlebar_control_center_y(&self) -> Option<f64> {
        self.titlebar_controls_bounds()
            .map(|r| r.origin.y + r.size.height * 0.5)
    }

    /// Align genuine native traffic lights vertically with a measured Toolbar
    /// row. Supply the shared Toolbar measurement, never a separately tuned
    /// button size. Horizontal positions, size, hierarchy and actions stay native.
    /// Applied at native window update and preserved across button frame changes.
    /// Ordinary or fullscreen chrome is left to AppKit. At very small text sizes, native button height is the floor;
    /// use the returned center to position the natural Toolbar row.
    pub fn set_toolbar_row_height(&self, height: f64) -> Option<f64> {
        if !height.is_finite() || height <= 0. {
            return self
                .shared
                .toolbar_control_center()
                .or_else(|| self.titlebar_control_center_y());
        }
        self.shared.toolbar_row_height.set(Some(height));
        if !self
            .window
            .styleMask()
            .contains(objc2_app_kit::NSWindowStyleMask::FullSizeContentView)
            || self
                .window
                .styleMask()
                .contains(objc2_app_kit::NSWindowStyleMask::FullScreen)
        {
            return None;
        }
        // A native relayout may temporarily reset button origins. Keep the
        // Toolbar on its measured target while native callbacks restore controls.
        self.shared.toolbar_control_center()
    }

    /// `backingScaleFactor`。
    pub fn scale(&self) -> f64 {
        self.view.scale_factor()
    }

    /// drawable 的像素尺寸，等于 `size() * scale()` 取整（与 `Resized` 里的值一致）。
    pub fn drawable_size(&self) -> (u32, u32) {
        self.view.drawable_size_px()
    }

    /// 指向 CAMetalLayer 的原始指针，供渲染层创建 wgpu surface。
    ///
    /// 指针在窗口存活期间有效。CAMetalLayer 由视图持有，渲染层不要 release 它。
    pub fn metal_layer(&self) -> NonNull<c_void> {
        let layer = self.view.metal_layer();
        let ptr: *const AnyObject = Retained::as_ptr(&layer).cast();
        NonNull::new(ptr.cast_mut().cast::<c_void>()).expect("Retained 不会是空指针")
    }

    /// Height of native titlebar/toolbar chrome overlapping this content view,
    /// in logical points. Ordinary non-extended content returns zero. Query the
    /// current window geometry; do not hardcode an OS-specific toolbar height.
    pub fn titlebar_content_height(&self) -> f64 {
        let layout = self
            .view
            .convertRect_fromView(self.window.contentLayoutRect(), None);
        let height = layout.origin.y;
        if height.is_finite() {
            height.clamp(0., self.size().height.max(0.))
        } else {
            0.
        }
    }

    /// Hand an eligible titlebar press to AppKit. May be called synchronously
    /// on down or after a component offers an unhandled drag. Cancel the old
    /// component interaction first: AppKit may not deliver a matching mouse-up.
    pub fn begin_titlebar_drag(&self) {
        let _ = self.try_begin_titlebar_drag();
    }

    /// Consume an offered native double-down as standard Zoom/restore.
    /// Unlike dragging, this discrete action does not require the physical
    /// button to remain held. The original current-window double-down must
    /// still be live (mouse-up, focus loss and close clear it), and is consumed
    /// once. Call synchronously only after component propagation and cancel.
    /// The accepted zoom starts after the current handler is returned, allowing
    /// native resize callbacks to redraw throughout the animation.
    pub fn try_titlebar_double_click(&self) -> bool {
        if !self.is_active() {
            return false;
        }
        let Some(origin) = self.shared.titlebar_drag_origin.borrow().clone() else {
            return false;
        };
        if origin.r#type() != NSEventType::LeftMouseDown
            || origin.windowNumber() != self.window.windowNumber()
            || origin.clickCount() != 2
        {
            return false;
        }
        self.shared.titlebar_drag_origin.borrow_mut().take();
        self.shared.pending_titlebar_zoom.set(true);
        true
    }

    /// Same handoff with an explicit result. Uses the retained original native
    /// down, never the dragged event, and consumes that origin at most once.
    /// An offered native double-down invokes AppKit zoom/restore instead of
    /// dragging. Call only after the component's bubbling decision and cancel.
    pub fn try_begin_titlebar_drag(&self) -> bool {
        let Some(current) = self.window.currentEvent() else {
            return false;
        };
        if !self.is_active()
            || !matches!(
                current.r#type(),
                NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged
            )
            || current.windowNumber() != self.window.windowNumber()
            || NSEvent::pressedMouseButtons() & 1 == 0
        {
            return false;
        }
        let Some(origin) = self.shared.titlebar_drag_origin.borrow_mut().take() else {
            return false;
        };
        if origin.r#type() != NSEventType::LeftMouseDown
            || origin.windowNumber() != self.window.windowNumber()
        {
            return false;
        }
        if current.r#type() == NSEventType::LeftMouseDown && origin.clickCount() == 2 {
            // Same native standard-frame action as the window Zoom control;
            // AppKit keeps the pre-zoom frame and current-screen constraints.
            self.shared.pending_titlebar_zoom.set(true);
        } else {
            self.window.performWindowDragWithEvent(&origin);
        }
        true
    }

    /// 关闭窗口。不经过 `CloseRequested`，直接关。
    pub fn close(&self) {
        self.window.close();
    }

    /// 改变内容区尺寸，单位 pt。会同步引发 `Resized` 与 `Redraw`（排队，在当前 `handle` 返回后投递）。
    pub fn set_content_size(&self, size: Size) {
        self.window
            .setContentSize(NSSize::new(size.width, size.height));
    }

    pub fn update_menu_titles(&self, bar: &crate::menu::MenuBar) {
        self.update_menu_titles_with_file_items(bar, &[]);
    }

    pub fn update_menu_titles_with_file_items(
        &self,
        bar: &crate::menu::MenuBar,
        file_items: &[crate::menu::MenuItem],
    ) {
        crate::menu_build::update_titles(self.shared.mtm, bar, file_items);
    }

    /// 修改菜单项的勾选状态。命令不存在时返回 false。
    pub fn set_command_checked(&self, command: CommandId, checked: bool) -> bool {
        crate::menu_build::set_command_checked(self.shared.mtm, command, checked)
    }

    /// 读取菜单项的勾选状态，命令不存在时返回 `None`。
    pub fn is_command_checked(&self, command: CommandId) -> Option<bool> {
        crate::menu_build::is_command_checked(self.shared.mtm, command)
    }

    /// 启动时窗口摆放的选择结果：选了哪块屏幕、为什么，以及当时看到的全部屏幕。
    /// 位置由 autosave 恢复时为 `None`。
    pub fn placement_report(&self) -> Option<PlacementReport> {
        self.shared.placement.borrow().clone()
    }

    /// 窗口当前所在屏幕的信息。
    pub fn screen_info(&self) -> Option<ScreenInfo> {
        crate::screens::current(&self.window)
    }

    /// Current outer NSWindow frame in global AppKit points (bottom-left origin).
    /// Diagnostic only; this does not move or resize the window.
    pub fn native_window_frame(&self) -> crate::placement::Rect {
        crate::screens::rect(self.window.frame())
    }

    /// Current NSScreenNumber / CGDirectDisplayID, if AppKit has a screen.
    pub fn native_screen_id(&self) -> Option<u32> {
        self.window
            .screen()
            .and_then(|screen| crate::screens::display_id(&screen))
    }

    /// `NSWindow.windowNumber`，仅用于诊断（例如 `screencapture -l`）。
    pub fn native_window_number(&self) -> isize {
        self.window.windowNumber()
    }

    /// 已经投递的 `Redraw` 数量，仅用于诊断。
    pub fn redraw_count(&self) -> u64 {
        self.shared.redraw_count.get()
    }

    /// Perform native macOS haptic feedback for subtle tactile detents or alignments.
    pub fn perform_haptic_feedback(&self, pattern: crate::HapticFeedbackPattern) {
        if self.shared.is_inactive_surface() {
            return;
        }
        use objc2_app_kit::NSHapticFeedbackPerformer;
        objc2_app_kit::NSHapticFeedbackManager::defaultPerformer()
            .performFeedbackPattern_performanceTime(
                native_haptic_pattern(pattern),
                objc2_app_kit::NSHapticFeedbackPerformanceTime::Default,
            );
    }

    /// Read the current macOS system accent color (`NSColor::controlAccentColor`)
    /// resolved under this window view's effective appearance in encoded sRGB.
    pub fn system_accent_color(&self) -> Option<crate::Rgba> {
        crate::appearance::control_accent_color_for_view(&self.view)
    }

    /// Opt in to (or disable) native macOS `NSVisualEffectView` vibrancy backing.
    ///
    /// Automatically degrades to a strictly opaque window and backing layer whenever
    /// the OS Reduce Transparency preference is enabled.
    pub fn set_vibrancy(&self, vibrancy: Option<crate::WindowVibrancy>) {
        self.shared.requested_vibrancy.set(vibrancy);
        let reduce = self
            .shared
            .last_reduce_transparency
            .get()
            .unwrap_or_else(crate::appearance::reduce_transparency);
        self.shared.apply_vibrancy(reduce);
    }

    /// Return the requested opt-in vibrancy configuration for this window.
    pub fn vibrancy(&self) -> Option<crate::WindowVibrancy> {
        self.shared.requested_vibrancy.get()
    }

    /// Return the effective vibrancy state after applying Reduce Transparency.
    pub fn effective_vibrancy(&self) -> crate::ResolvedVibrancy {
        let reduce = self
            .shared
            .last_reduce_transparency
            .get()
            .unwrap_or_else(crate::appearance::reduce_transparency);
        crate::config::WindowVibrancy::resolve(self.shared.requested_vibrancy.get(), reduce)
    }

    /// Re-apply `CAMetalLayer.opaque` to match the effective vibrancy state after
    /// renderer surface configuration.
    pub fn sync_vibrancy_layer(&self) {
        self.view.sync_layer_opacity();
    }
}

fn native_vibrancy_material(
    material: crate::VibrancyMaterial,
) -> objc2_app_kit::NSVisualEffectMaterial {
    use objc2_app_kit::NSVisualEffectMaterial;
    match material {
        crate::VibrancyMaterial::Sidebar => NSVisualEffectMaterial::Sidebar,
        crate::VibrancyMaterial::Popover => NSVisualEffectMaterial::Popover,
        crate::VibrancyMaterial::UnderWindowBackground => {
            NSVisualEffectMaterial::UnderWindowBackground
        }
        crate::VibrancyMaterial::HeaderView => NSVisualEffectMaterial::HeaderView,
    }
}

fn native_vibrancy_blending_mode(
    mode: crate::VibrancyBlendingMode,
) -> objc2_app_kit::NSVisualEffectBlendingMode {
    use objc2_app_kit::NSVisualEffectBlendingMode;
    match mode {
        crate::VibrancyBlendingMode::BehindWindow => NSVisualEffectBlendingMode::BehindWindow,
        crate::VibrancyBlendingMode::WithinWindow => NSVisualEffectBlendingMode::WithinWindow,
    }
}

fn native_haptic_pattern(
    pattern: crate::HapticFeedbackPattern,
) -> objc2_app_kit::NSHapticFeedbackPattern {
    match pattern {
        crate::HapticFeedbackPattern::Generic => objc2_app_kit::NSHapticFeedbackPattern::Generic,
        crate::HapticFeedbackPattern::Alignment => {
            objc2_app_kit::NSHapticFeedbackPattern::Alignment
        }
        crate::HapticFeedbackPattern::LevelChange => {
            objc2_app_kit::NSHapticFeedbackPattern::LevelChange
        }
    }
}

struct DispatchGuard<'a>(&'a Cell<bool>);

impl Drop for DispatchGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

struct HandlerGuard<'a> {
    slot: &'a RefCell<Option<Box<dyn WindowHandler>>>,
    closed: &'a Cell<bool>,
    handler: Option<Box<dyn WindowHandler>>,
}

impl Drop for HandlerGuard<'_> {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.take() {
            if self.closed.get() {
                drop(handler);
            } else {
                *self.slot.borrow_mut() = Some(handler);
            }
        }
    }
}

#[derive(Debug)]
struct RevokedAccessibilityLease;

impl crate::accessibility::AccessibilityGeometryLease for RevokedAccessibilityLease {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn is_current(&self) -> bool {
        false
    }
    fn is_valid(&self) -> bool {
        false
    }
    fn revoke(&self) {}
    fn nodes(&self) -> &[crate::accessibility::AccessibilityNode] {
        &[]
    }
    fn text_layouts(
        &self,
    ) -> Option<
        &HashMap<
            crate::accessibility::AccessibilityKey,
            crate::accessibility::AccessibilityTextLayout,
        >,
    > {
        None
    }
    fn is_structural_only(&self, _key: crate::accessibility::AccessibilityKey) -> bool {
        false
    }
    fn contains(
        &self,
        _key: crate::accessibility::AccessibilityKey,
        _point: crate::event::Point,
    ) -> bool {
        false
    }
    fn hit_test(
        &self,
        _point: crate::event::Point,
    ) -> Option<crate::accessibility::AccessibilityKey> {
        None
    }
    fn frame_for_range(
        &self,
        _key: crate::accessibility::AccessibilityKey,
        _range: std::ops::Range<usize>,
    ) -> Option<crate::placement::Rect> {
        None
    }
    fn authorizes_target(&self, _target: crate::accessibility::AccessibilityKey) -> bool {
        false
    }
}

/// Read UTF-8 text from the active clipboard (isolated selftest board under `TEKES_SELFTEST=text`).
pub fn read_clipboard_text() -> Option<String> {
    use objc2_app_kit::NSPasteboardTypeString;
    text_pasteboard()
        .stringForType(unsafe { NSPasteboardTypeString })
        .map(|s| s.to_string())
}

/// Write UTF-8 text to the active clipboard (isolated selftest board under `TEKES_SELFTEST=text`).
/// Returns `Err` if AppKit rejects the write so callers can surface error feedback.
pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    use objc2_app_kit::NSPasteboardTypeString;
    let pasteboard = text_pasteboard();
    pasteboard.clearContents();
    if pasteboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString }) {
        Ok(())
    } else {
        Err("Failed to write text to clipboard".to_owned())
    }
}

pub(crate) fn text_pasteboard() -> Retained<objc2_app_kit::NSPasteboard> {
    static SELFTEST_TEXT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *SELFTEST_TEXT.get_or_init(|| {
        cfg!(feature = "selftest") && std::env::var("TEKES_SELFTEST").as_deref() == Ok("text")
    }) {
        // Native text smoke tests must not replace the user's general clipboard.
        objc2_app_kit::NSPasteboard::pasteboardWithName(&NSString::from_str(&format!(
            "TekesUI.TextSelftest.{}",
            std::process::id()
        )))
    } else {
        objc2_app_kit::NSPasteboard::generalPasteboard()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct DummyHandler(std::sync::Arc<AtomicUsize>);
    impl WindowHandler for DummyHandler {
        fn handle(&mut self, _event: Event, _window: &mut Window) {}
    }
    impl Drop for DummyHandler {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn dispatch_and_handler_guards_restore_state_on_panic() {
        let dispatching = Cell::new(true);
        let closed = Cell::new(false);
        let drops = std::sync::Arc::new(AtomicUsize::new(0));
        let slot: RefCell<Option<Box<dyn WindowHandler>>> =
            RefCell::new(Some(Box::new(DummyHandler(drops.clone()))));

        let result = catch_unwind(AssertUnwindSafe(|| {
            let _dispatch = DispatchGuard(&dispatching);
            let handler = slot.borrow_mut().take().unwrap();
            let _handler_guard = HandlerGuard {
                slot: &slot,
                closed: &closed,
                handler: Some(handler),
            };
            panic!("simulated callback unwind");
        }));
        assert!(result.is_err());
        assert!(!dispatching.get());
        assert!(slot.borrow().is_some());
        assert_eq!(drops.load(Ordering::Relaxed), 0);

        // When closed before unwinding, the handler is dropped instead of restored.
        dispatching.set(true);
        closed.set(true);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _dispatch = DispatchGuard(&dispatching);
            let handler = slot.borrow_mut().take().unwrap();
            let _handler_guard = HandlerGuard {
                slot: &slot,
                closed: &closed,
                handler: Some(handler),
            };
            panic!("simulated unwind after close");
        }));
        assert!(result.is_err());
        assert!(!dispatching.get());
        assert!(slot.borrow().is_none());
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn redraw_generation_clears_only_satisfied_requests_and_deduplicates_scheduling() {
        let pending = Cell::new(false);
        let scheduled = Cell::new(false);
        let generation = Cell::new(0_u64);

        // First invalidation schedules one runloop callback and sets generation=1.
        assert!(begin_redraw_request(&pending, &scheduled, &generation));
        assert!(pending.get());
        assert!(scheduled.get());
        assert_eq!(generation.get(), 1);

        // Coalesced second invalidation before callback runs increments generation without rescheduling.
        assert!(!begin_redraw_request(&pending, &scheduled, &generation));
        assert!(pending.get());
        assert_eq!(generation.get(), 2);

        // Synchronous draw capturing gen=2 clears pending cleanly (Case A: no trailing redraw).
        let captured = generation.get();
        finish_redraw_request(&pending, &generation, captured);
        assert!(!pending.get());

        // Case B: a new invalidation after capture increments generation=3, preserving pending.
        let captured_before_invalidation = generation.get();
        assert!(!begin_redraw_request(&pending, &scheduled, &generation));
        finish_redraw_request(&pending, &generation, captured_before_invalidation);
        assert!(pending.get());
        assert_eq!(generation.get(), 3);
    }

    #[test]
    fn native_haptic_pattern_maps_all_variants() {
        assert_eq!(
            native_haptic_pattern(crate::HapticFeedbackPattern::Generic).0,
            0
        );
        assert_eq!(
            native_haptic_pattern(crate::HapticFeedbackPattern::Alignment).0,
            1
        );
        assert_eq!(
            native_haptic_pattern(crate::HapticFeedbackPattern::LevelChange).0,
            2
        );
    }

    #[test]
    fn native_vibrancy_mappings_match_appkit_constants() {
        use objc2_app_kit::{NSVisualEffectBlendingMode, NSVisualEffectMaterial};
        assert_eq!(
            native_vibrancy_material(crate::VibrancyMaterial::Sidebar),
            NSVisualEffectMaterial::Sidebar
        );
        assert_eq!(
            native_vibrancy_material(crate::VibrancyMaterial::Popover),
            NSVisualEffectMaterial::Popover
        );
        assert_eq!(
            native_vibrancy_material(crate::VibrancyMaterial::UnderWindowBackground),
            NSVisualEffectMaterial::UnderWindowBackground
        );
        assert_eq!(
            native_vibrancy_material(crate::VibrancyMaterial::HeaderView),
            NSVisualEffectMaterial::HeaderView
        );
        assert_eq!(
            native_vibrancy_blending_mode(crate::VibrancyBlendingMode::BehindWindow),
            NSVisualEffectBlendingMode::BehindWindow
        );
        assert_eq!(
            native_vibrancy_blending_mode(crate::VibrancyBlendingMode::WithinWindow),
            NSVisualEffectBlendingMode::WithinWindow
        );
    }
}
