//! 自测脚本支持，仅供示例和 Gallery 的自测模式使用，不属于边界 API。
//!
//! 后台线程按时间表向主队列投递步骤，步骤在主线程里直接操作 AppKit，
//! 与 osascript / 真实输入走同一批 AppKit 入口，不合成全局鼠标事件。
//! 只在自测模式下使用：空闲行为不受影响。

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::Duration;

use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSWindow,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSSize, NSString};

unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
}

/// Populate only this process's private text-test pasteboard. Each file and
/// the optional PNG are separate items so one paste can deliver the whole batch.
pub fn set_test_attachments(paths: &[std::path::PathBuf], png: &[u8]) -> Result<(), String> {
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{
        NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardWriting,
    };
    use objc2_foundation::{NSArray, NSData, NSURL};

    if std::env::var("TEKES_SELFTEST").as_deref() != Ok("text") {
        return Err("Attachment setup requires TEKES_SELFTEST=text".into());
    }
    objc2::rc::autoreleasepool(|_| {
        let board = crate::shared::text_pasteboard();
        // text_pasteboard caches its first environment decision. Verify the actual
        // destination before clearing anything, even if the environment changed.
        if board.name().to_string() != format!("TekesUI.TextSelftest.{}", std::process::id()) {
            return Err("Refusing to replace a non-test pasteboard".into());
        }
        let mut objects = Vec::new();
        for path in paths {
            let path = NSString::from_str(path.to_str().ok_or("Non-UTF-8 test file path")?);
            let url = NSURL::fileURLWithPath_isDirectory(&path, false)
                .absoluteString()
                .ok_or("Invalid test file URL")?;
            let item = NSPasteboardItem::new();
            // SAFETY: immutable AppKit type constant.
            if !item.setString_forType(&url, unsafe { NSPasteboardTypeFileURL }) {
                return Err("Failed to stage a test file URL".into());
            }
            objects.push(ProtocolObject::<dyn NSPasteboardWriting>::from_retained(
                item,
            ));
        }
        if !png.is_empty() {
            let item = NSPasteboardItem::new();
            // SAFETY: immutable AppKit type constant.
            if !item.setData_forType(&NSData::with_bytes(png), unsafe { NSPasteboardTypePNG }) {
                return Err("Failed to stage a test PNG".into());
            }
            objects.push(ProtocolObject::<dyn NSPasteboardWriting>::from_retained(
                item,
            ));
        }
        if objects.is_empty() {
            return Err("No test attachments supplied".into());
        }
        let items = NSArray::from_retained_slice(&objects);
        board.clearContents();
        if !board.writeObjects(&items) {
            return Err("Failed to write test attachments to the private pasteboard".into());
        }
        Ok(())
    })
}

/// Synchronously invoked main-thread callback for native acceptance assertions or on-disk test setup.
#[derive(Clone)]
pub struct SelftestHook(pub Arc<dyn Fn() + Send + Sync>);

impl std::fmt::Debug for SelftestHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SelftestHook(..)")
    }
}

/// Read-only snapshot of a published macOS accessibility node in content-view coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct PublishedNodeSnapshot {
    pub label: String,
    pub role: crate::AccessibilityRole,
    pub enabled: bool,
    pub selected: bool,
    pub frame: crate::placement::Rect,
}

type PublishedNodesCallback = dyn Fn(&[PublishedNodeSnapshot]) + Send + Sync;

/// Synchronously invoked main-thread callback inspecting published macOS accessibility nodes.
#[derive(Clone)]
pub struct PublishedNodesHook(pub Arc<PublishedNodesCallback>);

impl std::fmt::Debug for PublishedNodesHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PublishedNodesHook(..)")
    }
}

/// 一个自测步骤。
#[derive(Clone, Debug)]
pub enum Action {
    /// 改内容区尺寸，单位 pt。
    Resize {
        w: f64,
        h: f64,
    },
    /// Synthetic public AppKit live-resize callbacks; not a physical drag.
    BeginLiveResize,
    EndLiveResize,
    /// Enable presented receipts and reset the interval baseline.
    FrameMark(&'static str),
    /// Require real presented frames since the last mark, then reset it.
    FrameExpect {
        label: &'static str,
        min: u64,
        max: u64,
    },
    Miniaturize,
    Deminiaturize,
    /// 用 `screencapture -o -l <窗口号> -x <path>` 截取窗口（设备像素，不含阴影）。
    /// 截图在单独的线程里做，不阻塞主线程。
    Capture {
        path: String,
    },
    /// 只打一行日志，用来在日志里标记阶段。
    Log(String),
    /// Wake a benchmark's receipt poll independently of display-link callbacks.
    WakeRedraw,
    /// `performClose`：走 `CloseRequested` 路径。
    Close,
    /// 触发菜单项（`tag` 是 `CommandId` 的值）：与点菜单走同一个 `sendAction`，
    /// 菜单里没有这个命令时只打日志。
    MenuCommand(u32),
    /// 合成一个窗口内的鼠标移动（不带按键），坐标是内容区的 pt，左上角为原点。
    /// 事件直接送给内容视图的 `mouseMoved:`，和 NSTrackingArea 的路径一致；不产生全局鼠标事件。
    MouseMove {
        x: f64,
        y: f64,
    },
    /// 合成鼠标移出内容区（`mouseExited:`）。
    MouseExit,
    /// Text-service bridge smoke tests; preedit is synthetic, not a physical IME session.
    Text(String),
    Preedit(String),
    /// Exact UTF-16 ranges through NSTextInputClient, not a physical IME.
    TextRange {
        text: String,
        replacement: Option<std::ops::Range<usize>>,
    },
    PreeditRange {
        text: String,
        selection: std::ops::Range<usize>,
        replacement: Option<std::ops::Range<usize>>,
    },
    Unmark,
    ExpectTextState {
        text: String,
        selection: std::ops::Range<usize>,
        marked: Option<std::ops::Range<usize>>,
        query: std::ops::Range<usize>,
        actual: std::ops::Range<usize>,
    },
    ExpectNoText,
    ExpectTextRect {
        range: std::ops::Range<usize>,
        actual: std::ops::Range<usize>,
        nonzero_width: bool,
    },
    /// Invoke the real NSAccessibility selectors on a published native element.
    AXSelect {
        component: u64,
        range: std::ops::Range<usize>,
    },
    /// Invoke the published element's actual accessibilityPerformPress selector.
    AXPress {
        component: u64,
    },
    /// Invoke the original owner's actual accessibilityPerformShowMenu selector.
    /// This is native AX dispatch evidence, not VoiceOver listening evidence.
    AXShowMenu {
        component: u64,
    },
    /// Invoke the native selector for a full projected key, including remote parts.
    AXPressKey {
        key: crate::AccessibilityKey,
    },
    AXReplace {
        component: u64,
        text: String,
    },
    ExpectAXText {
        component: u64,
        text: String,
        selection: std::ops::Range<usize>,
        selected: String,
        query: std::ops::Range<usize>,
        substring: Option<String>,
    },
    /// Read AppKit's advertised legacy AX attributes for a real published owner.
    /// This audits protocol reachability, not VoiceOver speech or interaction.
    AuditAXText(u64),
    ExpectAXMissing(u64),
    /// Compare actual native menu roles/frames/state to the published SDK nodes.
    AuditAXMenu {
        component: u64,
    },
    TextCommand(&'static str),
    ExpectText {
        text: String,
        marked: bool,
    },
    TypeAscii(String),
    /// 合成一次左键单击（按下加抬起），经 `NSApplication.sendEvent`。
    Click {
        x: f64,
        y: f64,
    },
    /// A real local mouse down/up at the current published node's frame center.
    /// Labels must be unique in this fixed review window; no hidden trigger.
    ClickPublished {
        label: &'static str,
        secondary: bool,
    },
    /// Native window key input with retained modifier metadata, not a menu equivalent.
    KeyCharactersModified {
        key_code: u16,
        chars: &'static str,
        modifiers: crate::Modifiers,
    },
    /// 合成一次按键（按下加抬起），无修饰键。`key_code` 是虚拟键码（↑ 126、↓ 125）。
    Key {
        key_code: u16,
    },
    /// Send a native key with its real character value through the input context.
    KeyCharacters {
        key_code: u16,
        chars: &'static str,
    },
    /// Send a line-based scroll-wheel NSEvent to this window at content coordinates.
    ScrollWheel {
        x: f64,
        y: f64,
        delta_x: i32,
        delta_y: i32,
    },
    /// 只改这一个窗口的外观（深色或跟随系统），不碰系统设置；
    /// 内容视图的 `effectiveAppearance` 随之变化，平台层会投递 `SystemAppearanceChanged`。
    /// `false` restores system appearance. For a fixed theme use [`Action::fixed_window_theme`].
    WindowDark(bool),
    /// Force Aqua on this selftest window only, independent of system appearance.
    WindowLight,
    /// 合成一个本地 keyDown（不是全局 CGEvent），交给 `NSApp.mainMenu.performKeyEquivalent:`，
    /// 走菜单快捷键匹配；日志里打印是否被菜单接住。这条路径不经过系统全局热键，
    /// 所以只能证明菜单项配置正确，不能证明系统没有拦截。
    KeyEquivalent {
        chars: &'static str,
        key_code: u16,
        control: bool,
        alt: bool,
        shift: bool,
        command: bool,
    },
    /// 触发 `⌘Q` / `App → Quit`（`NSApp.terminate:`）。
    Quit,
    /// Synthetic AppKit app hide (`NSApp.hide:`), triggering `applicationDidResignActive:`.
    HideApp,
    /// Synthetic AppKit app unhide/reactivation (`unhide:` + `activateIgnoringOtherApps:` + `makeKeyAndOrderFront:`).
    ActivateApp,
    /// 触发 Dock 重开（`applicationShouldHandleReopen:hasVisibleWindows:`）。
    Reopen,
    /// Record the primary window's redraw and animation-frame counts under `label`.
    RedrawMark(&'static str),
    /// Assert live lifecycle, File menu state, and dormant redraw invariants on the main thread.
    ExpectLifecycle {
        label: &'static str,
        primary_visible: Option<bool>,
        primary_dormant: Option<bool>,
        visible_windows: Option<usize>,
        close_menu_title: Option<&'static str>,
        close_menu_enabled: Option<bool>,
        new_window_enabled: Option<bool>,
        redraws_delta_zero_since: Option<&'static str>,
    },
    /// Run a synchronous host hook on the main thread.
    Hook(SelftestHook),
    /// Perform native `accessibilityPerformPress` on the uniquely published AX node with `label`.
    AXPressPublished {
        label: &'static str,
    },
    /// Assert whether a published AX node with `label` is currently present (uniquely non-empty) or absent.
    ExpectPublishedLabel {
        label: &'static str,
        present: bool,
    },
    /// Invoke a read-only callback with a snapshot of currently published AX nodes on the main thread.
    InspectPublishedNodes(PublishedNodesHook),
}

impl Action {
    /// Pin a test window to the requested theme regardless of macOS appearance.
    pub fn fixed_window_theme(is_dark: bool) -> Self {
        if is_dark {
            Self::WindowDark(true)
        } else {
            Self::WindowLight
        }
    }
}

const THEME_MISMATCH: &str = "SELFTEST_WINDOW_THEME_MISMATCH";

fn check_theme_match(expected: bool, actual: Option<bool>) -> Result<(), String> {
    if actual == Some(expected) {
        Ok(())
    } else {
        Err(format!(
            "{THEME_MISMATCH}: expected_dark={expected} effective_dark={actual:?}"
        ))
    }
}

fn check_window_theme(w: &NSWindow, stage: &str) -> Result<(), String> {
    let number = w.windowNumber();
    let Some(dark) = find_shared_for_window(number).and_then(|s| s.expected_window_dark.get())
    else {
        return Ok(());
    };
    let actual = w
        .contentView()
        .and_then(|view| crate::appearance::effective_dark(&view));
    check_theme_match(dark, actual).map_err(|err| format!("{err} window={number} {stage}"))?;
    let theme = if dark { "dark" } else { "light" };
    eprintln!("SELFTEST WINDOW_THEME window={number} effective={theme} {stage}");
    Ok(())
}

fn apply_window_theme(w: &NSWindow, action: &Action) -> Result<(), String> {
    let number = w.windowNumber();
    let shared = find_shared_for_window(number)
        .ok_or_else(|| format!("{THEME_MISMATCH}: window={number} unavailable"))?;
    let expected = match action {
        Action::WindowLight => Some(false),
        Action::WindowDark(true) => Some(true),
        Action::WindowDark(false) => None,
        _ => unreachable!(),
    };
    let appearance = expected
        .map(|dark| {
            // SAFETY: both names are process-lifetime AppKit constants.
            let name = unsafe {
                if dark {
                    NSAppearanceNameDarkAqua
                } else {
                    NSAppearanceNameAqua
                }
            };
            NSAppearance::appearanceNamed(name)
                .ok_or_else(|| format!("{THEME_MISMATCH}: missing AppKit appearance {name}"))
        })
        .transpose()?;
    w.setAppearance(appearance.as_deref());
    shared.expected_window_dark.set(expected);
    check_window_theme(w, "applied")
}

fn fail_legacy_script(err: String) -> ! {
    eprintln!("SELFTEST STEP_FAILED {err}");
    std::process::exit(2);
}

/// 内容区坐标（左上角原点）→ 窗口坐标（左下角原点）。
fn win_point(w: &NSWindow, x: f64, y_top: f64) -> NSPoint {
    let h = w
        .contentView()
        .map(|v| v.frame().size.height)
        .unwrap_or(0.0);
    NSPoint::new(x, h - y_top)
}

fn mouse_event(
    w: &NSWindow,
    ty: NSEventType,
    x: f64,
    y: f64,
    count: isize,
) -> Option<objc2::rc::Retained<NSEvent>> {
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        ty,
        win_point(w, x, y),
        NSEventModifierFlags::empty(),
        0.0,
        w.windowNumber(),
        None,
        0,
        count,
        1.0,
    )
}

fn key_event(
    w: &NSWindow,
    ty: NSEventType,
    key_code: u16,
    chars: &str,
) -> Option<objc2::rc::Retained<NSEvent>> {
    let s = NSString::from_str(chars);
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        ty,
        NSPoint::new(0.0, 0.0),
        NSEventModifierFlags::empty(),
        0.0,
        w.windowNumber(),
        None,
        &s,
        &s,
        false,
        key_code,
    )
}

thread_local! {
    static FRAME_MARK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static REDRAW_MARKS: std::cell::RefCell<std::collections::HashMap<&'static str, (u64, u64)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn active_selftest_window(app: &NSApplication) -> Option<objc2::rc::Retained<NSWindow>> {
    if let Some(key) = app.keyWindow()
        && key.isVisible()
    {
        return Some(key);
    }
    for win in app.orderedWindows().iter() {
        if win.isVisible() {
            return Some(win);
        }
    }
    for win in app.windows().iter() {
        if win.isVisible() || win.isMiniaturized() {
            return Some(win);
        }
    }
    app.windows().firstObject()
}

extern "C" fn run_step(ctx: *mut c_void) {
    crate::ffi_boundary("selftest::run_step", || {
        // SAFETY: ctx 是 run_script 里 Box::into_raw 出来的 Action，每个只消费一次。
        let action = *unsafe { Box::from_raw(ctx.cast::<Action>()) };
        objc2::rc::autoreleasepool(|_| run_step_inner(action));
    });
}

fn run_step_inner(action: Action) {
    let mtm = MainThreadMarker::new().expect("主队列上必是主线程");
    let app = NSApplication::sharedApplication(mtm);
    eprintln!("selftest: {action:?}");
    match action {
        Action::Log(msg) => {
            if msg == "drain-app-runloop"
                && let Some(ev) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                    NSEventType::ApplicationDefined,
                    NSPoint::ZERO,
                    NSEventModifierFlags::empty(),
                    0.0,
                    0,
                    None,
                    0,
                    0,
                    0,
                )
            {
                app.postEvent_atStart(&ev, false);
            }
            return;
        }
        Action::Hook(hook) => {
            (hook.0)();
            return;
        }
        Action::Quit => {
            app.terminate(None);
            return;
        }
        Action::HideApp => {
            app.hide(None);
            return;
        }
        Action::ActivateApp => {
            app.unhide(None);
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            if let Some(win) = active_selftest_window(&app) {
                win.makeKeyAndOrderFront(None);
            }
            return;
        }
        Action::Reopen => {
            use objc2_app_kit::NSApplicationDelegate;
            let has_visible = app.windows().iter().any(|win| win.isVisible());
            if let Some(delegate) = app.delegate() {
                let _ = delegate.applicationShouldHandleReopen_hasVisibleWindows(&app, has_visible);
            } else {
                eprintln!("selftest: 没有 AppDelegate，跳过 Reopen");
            }
            return;
        }
        Action::RedrawMark(label) => {
            let counts = crate::app::primary_window_shared()
                .map_or((0, 0), |s| (s.redraw_count.get(), s.animation_frames.get()));
            REDRAW_MARKS.with(|marks| {
                marks.borrow_mut().insert(label, counts);
            });
            eprintln!(
                "redraw-mark {label}: redraws={} animation_frames={}",
                counts.0, counts.1
            );
            return;
        }
        Action::ExpectLifecycle {
            label,
            primary_visible,
            primary_dormant,
            visible_windows,
            close_menu_title,
            close_menu_enabled,
            new_window_enabled,
            redraws_delta_zero_since,
        } => {
            if let Err(err) = validate_expect_lifecycle(
                &app,
                mtm,
                label,
                primary_visible,
                primary_dormant,
                visible_windows,
                close_menu_title,
                close_menu_enabled,
                new_window_enabled,
                redraws_delta_zero_since,
            ) {
                panic!("{err}");
            }
            return;
        }
        Action::MenuCommand(tag) => {
            let mut found = false;
            if let Some(main) = app.mainMenu() {
                main.update();
                for top in main.itemArray().iter() {
                    let Some(sub) = top.submenu() else { continue };
                    for item in sub.itemArray().iter() {
                        if item.tag() == tag as isize
                            && let Some(action) = item.action()
                        {
                            // SAFETY: action/target 来自平台层自己建的菜单项。
                            unsafe {
                                app.sendAction_to_from(
                                    action,
                                    item.target().as_deref(),
                                    Some(&item),
                                );
                            }
                            found = true;
                        }
                    }
                }
            }
            if !found {
                eprintln!("selftest: 没有命令 {tag}");
            }
            return;
        }
        Action::KeyEquivalent {
            chars,
            key_code,
            control,
            alt,
            shift,
            command,
        } => {
            let mut flags = NSEventModifierFlags::empty();
            if control {
                flags |= NSEventModifierFlags::Control;
            }
            if alt {
                flags |= NSEventModifierFlags::Option;
            }
            if shift {
                flags |= NSEventModifierFlags::Shift;
            }
            if command {
                flags |= NSEventModifierFlags::Command;
            }
            let s = NSString::from_str(chars);
            let window_number = active_selftest_window(&app)
                .filter(|w| w.isVisible())
                .map_or(0, |w| w.windowNumber());
            let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown,
                NSPoint::new(0.0, 0.0),
                flags,
                0.0,
                window_number,
                None,
                &s,
                &s,
                false,
                key_code,
            );
            let handled = match (app.mainMenu(), e) {
                (Some(m), Some(e)) => m.performKeyEquivalent(&e),
                _ => false,
            };
            eprintln!(
                "selftest: 菜单快捷键 {chars:?} 修饰 C={control} O={alt} S={shift} D={command} -> handled={handled}"
            );
            return;
        }
        _ => {}
    }
    let Some(w) = active_selftest_window(&app) else {
        if matches!(action, Action::WindowLight | Action::WindowDark(_)) {
            fail_legacy_script(format!("{THEME_MISMATCH}: no window for {action:?}"));
        }
        eprintln!("selftest: 没有窗口，跳过 {action:?}");
        return;
    };
    match action {
        Action::AXSelect { .. }
        | Action::AXReplace { .. }
        | Action::AXPress { .. }
        | Action::AXShowMenu { .. }
        | Action::AXPressKey { .. }
        | Action::ExpectAXText { .. }
        | Action::AuditAXText(_)
        | Action::AuditAXMenu { .. }
        | Action::ExpectAXMissing(_) => {
            use objc2::{DefinedClass, msg_send};
            use objc2_foundation::NSRange;
            let content = w.contentView().expect("selftest content");
            let view = content
                .downcast_ref::<crate::view::TekesView>()
                .expect("TekesView");
            let key = match &action {
                Action::AXPressKey { key } => *key,
                Action::AXSelect { component, .. }
                | Action::AXReplace { component, .. }
                | Action::AXPress { component }
                | Action::AXShowMenu { component }
                | Action::ExpectAXText { component, .. }
                | Action::AuditAXText(component)
                | Action::AuditAXMenu { component }
                | Action::ExpectAXMissing(component) => crate::AccessibilityKey {
                    component: *component,
                    part: None,
                },
                _ => unreachable!(),
            };
            let component = key.component;
            let shared = view
                .ivars()
                .shared
                .upgrade()
                .expect("selftest view shared alive");
            let element = shared.accessibility_elements.borrow().get(&key).cloned();
            if matches!(action, Action::ExpectAXMissing(_)) {
                assert!(element.is_none(), "closed AX element remains published");
                eprintln!("SELFTEST PASS AX closed owner removed");
                return;
            }
            let element = element.unwrap_or_else(|| {
                let published: Vec<_> = shared
                    .accessibility_nodes
                    .borrow()
                    .iter()
                    .map(|n| (n.key, n.label.clone(), n.frame))
                    .collect();
                panic!("native accessibility element {key:?} missing; published={published:?}");
            });
            match action {
                Action::AXPress { component }
                | Action::AXPressKey {
                    key: crate::AccessibilityKey { component, .. },
                } => unsafe {
                    use objc2::{runtime::Bool, sel};
                    let allowed: Bool = msg_send![&*element, isAccessibilitySelectorAllowed:sel!(accessibilityPerformPress)];
                    assert!(
                        allowed.as_bool(),
                        "AXPress is not allowed for component {component}"
                    );
                    let pressed: bool = msg_send![&*element, accessibilityPerformPress];
                    assert!(
                        pressed,
                        "AXPress was not accepted for component {component}"
                    );
                    eprintln!(
                        "SELFTEST PASS AXPress component={component} part={:?}",
                        key.part
                    );
                },
                Action::AXShowMenu { component } => unsafe {
                    use objc2::{runtime::Bool, sel};
                    let allowed: Bool = msg_send![&*element, isAccessibilitySelectorAllowed:sel!(accessibilityPerformShowMenu)];
                    assert!(
                        allowed.as_bool(),
                        "AXShowMenu is not allowed for component {component}"
                    );
                    let shown: bool = msg_send![&*element, accessibilityPerformShowMenu];
                    assert!(
                        shown,
                        "AXShowMenu was not accepted for component {component}"
                    );
                    eprintln!(
                        "SELFTEST PASS AXShowMenu component={component}; not VoiceOver evidence"
                    );
                },
                Action::AuditAXMenu { component } => unsafe {
                    use objc2::{rc::Retained, sel};
                    use objc2_foundation::NSRect;
                    let nodes: Vec<_> = shared
                        .accessibility_nodes
                        .borrow()
                        .iter()
                        .filter(|node| node.key.component == component)
                        .cloned()
                        .collect();
                    assert!(!nodes.is_empty(), "published original menu nodes missing");
                    let mut checked = 0;
                    for node in nodes {
                        let native = shared
                            .accessibility_elements
                            .borrow()
                            .get(&node.key)
                            .cloned()
                            .expect("published original menu element");
                        let role: Retained<NSString> = msg_send![&*native, accessibilityRole];
                        let name: Retained<NSString> = msg_send![&*native, accessibilityLabel];
                        let enabled: bool = msg_send![&*native, isAccessibilityEnabled];
                        let selected: bool = msg_send![&*native, isAccessibilitySelected];
                        let frame: NSRect = msg_send![&*native, accessibilityFrame];
                        let local = NSRect::new(
                            NSPoint::new(node.frame.origin.x, node.frame.origin.y),
                            NSSize::new(node.frame.size.width, node.frame.size.height),
                        );
                        let expected = w.convertRectToScreen(view.convertRect_toView(local, None));
                        let expected_role = match node.role {
                            crate::AccessibilityRole::Menu => "AXMenu",
                            crate::AccessibilityRole::MenuItem => "AXMenuItem",
                            other => panic!("unexpected menu native role {other:?}"),
                        };
                        eprintln!(
                            "AX_MENU_NODE key={:?} role={} name={} enabled={} selected={} frame={:?} expected={:?}",
                            node.key, role, name, enabled, selected, frame, expected
                        );
                        assert_eq!(role.to_string(), expected_role);
                        assert_eq!(name.to_string(), node.label);
                        assert_eq!(enabled, node.enabled);
                        assert_eq!(selected, node.selected);
                        assert_eq!(frame, expected);
                        assert!(frame.size.width > 0. && frame.size.height > 0.);
                        if !node.enabled {
                            let allowed: objc2::runtime::Bool = msg_send![&*native,isAccessibilitySelectorAllowed:sel!(accessibilityPerformPress)];
                            let pressed: bool = msg_send![&*native, accessibilityPerformPress];
                            assert!(
                                !allowed.as_bool() && !pressed,
                                "disabled menu native Press must refuse"
                            );
                        }
                        checked += 1;
                    }
                    eprintln!(
                        "SELFTEST PASS AXMenu frame/role/state component={component} nodes={checked}; not VoiceOver evidence"
                    );
                },
                Action::AuditAXText(_) => unsafe {
                    use objc2::{rc::Retained, sel};
                    use objc2_foundation::{NSArray, NSAttributedString, NSValue};
                    let role: Retained<NSString> = msg_send![&*element, accessibilityRole];
                    let selected: NSRange = msg_send![&*element, accessibilitySelectedTextRange];
                    let selections: Option<Retained<NSArray<NSValue>>> =
                        msg_send![&*element, accessibilitySelectedTextRanges];
                    let selections = selections.expect("text selection array");
                    assert_eq!(selections.count(), 1);
                    assert_eq!(selections.firstObject().unwrap().rangeValue(), selected);
                    let visible: NSRange = msg_send![&*element, accessibilityVisibleCharacterRange];
                    assert_ne!(visible.location, isize::MAX as usize);
                    let first: NSRange = msg_send![&*element, accessibilityRangeForLine:0isize];
                    assert_eq!(first.location, 0);
                    let character: NSRange =
                        msg_send![&*element, accessibilityRangeForIndex:0isize];
                    assert_eq!(character.location, 0);
                    let fragment: Option<Retained<NSAttributedString>> =
                        msg_send![&*element, accessibilityAttributedStringForRange:character];
                    assert!(fragment.is_some());
                    let frame: objc2_foundation::NSRect =
                        msg_send![&*element, accessibilityFrameForRange:character];
                    assert!(frame.size.height > 0.);
                    for selector in [
                        sel!(accessibilityRangeForIndex:),
                        sel!(accessibilityRangeForPosition:),
                        sel!(accessibilityVisibleCharacterRange),
                        sel!(accessibilitySelectedTextRanges),
                        sel!(setAccessibilitySelectedTextRanges:),
                        sel!(setAccessibilityFocused:),
                    ] {
                        let allowed: objc2::runtime::Bool =
                            msg_send![&*element, isAccessibilitySelectorAllowed:selector];
                        assert!(allowed.as_bool(), "text selector blocked: {selector:?}");
                    }
                    let ax_window: Option<Retained<objc2::runtime::AnyObject>> =
                        msg_send![&*element, accessibilityWindow];
                    let ax_top: Option<Retained<objc2::runtime::AnyObject>> =
                        msg_send![&*element, accessibilityTopLevelUIElement];
                    let expected = (&*w as *const NSWindow).cast::<objc2::runtime::AnyObject>();
                    let window_matches = ax_window
                        .as_ref()
                        .is_some_and(|v| std::ptr::eq(&**v, expected));
                    let top_matches = ax_top
                        .as_ref()
                        .is_some_and(|v| std::ptr::eq(&**v, expected));
                    eprintln!(
                        "AX_WINDOW_RELATION component={component} window_matches={window_matches} top_matches={top_matches}"
                    );
                    let focused: bool = msg_send![&*element, isAccessibilityFocused];
                    eprintln!(
                        "AX_MODERN_PASS component={component} role={role} focused={focused} selected={selected:?} visible={visible:?} first={first:?} character={character:?} frame={frame:?}; not VoiceOver speech acceptance"
                    );
                },
                Action::AXSelect { range, .. } => unsafe {
                    let _: () = msg_send![&*element, setAccessibilitySelectedTextRange: NSRange::new(range.start, range.end - range.start)];
                },
                Action::AXReplace { text, .. } => unsafe {
                    let _: () = msg_send![&*element, setAccessibilitySelectedText: &*NSString::from_str(&text)];
                },
                Action::ExpectAXText {
                    text,
                    selection,
                    selected,
                    query,
                    substring,
                    ..
                } => unsafe {
                    let count: isize = msg_send![&*element, accessibilityNumberOfCharacters];
                    let actual: NSRange = msg_send![&*element, accessibilitySelectedTextRange];
                    let value: objc2::rc::Retained<NSString> =
                        msg_send![&*element, accessibilityValue];
                    let selected_text: Option<objc2::rc::Retained<NSString>> =
                        msg_send![&*element, accessibilitySelectedText];
                    let sub: Option<objc2::rc::Retained<NSString>> = msg_send![&*element, accessibilityStringForRange: NSRange::new(query.start, query.end - query.start)];
                    assert_eq!(count as usize, text.encode_utf16().count());
                    assert_eq!(value.to_string(), text);
                    assert_eq!(
                        actual,
                        NSRange::new(selection.start, selection.end - selection.start)
                    );
                    assert_eq!(selected_text.map(|s| s.to_string()), Some(selected));
                    assert_eq!(sub.map(|s| s.to_string()), substring);
                    eprintln!(
                        "SELFTEST PASS AX text={text:?} selection={selection:?} query={query:?}"
                    );
                },
                _ => unreachable!(),
            }
        }
        Action::Resize { w: nw, h: nh } => w.setContentSize(NSSize::new(nw, nh)),
        Action::BeginLiveResize => w
            .contentView()
            .expect("selftest view")
            .viewWillStartLiveResize(),
        Action::EndLiveResize => w
            .contentView()
            .expect("selftest view")
            .viewDidEndLiveResize(),
        Action::FrameMark(label) => {
            let view = w.contentView().expect("selftest view");
            let view = view
                .downcast_ref::<crate::view::TekesView>()
                .expect("TekesView");
            let count = view.selftest_presented_count();
            FRAME_MARK.with(|mark| mark.set(count));
            eprintln!("frame-mark {label}: presented={count}");
        }
        Action::FrameExpect { label, min, max } => {
            let view = w.contentView().expect("selftest view");
            let view = view
                .downcast_ref::<crate::view::TekesView>()
                .expect("TekesView");
            let count = view.selftest_presented_count();
            let delta = FRAME_MARK.with(|mark| count.saturating_sub(mark.replace(count)));
            eprintln!("frame-expect {label}: presented_delta={delta} required={min}..={max}");
            if !(min..=max).contains(&delta) {
                std::process::exit(2);
            }
        }
        Action::Miniaturize => w.miniaturize(None),
        Action::Deminiaturize => w.deminiaturize(None),
        Action::Log(_)
        | Action::Quit
        | Action::Reopen
        | Action::RedrawMark(_)
        | Action::ExpectLifecycle { .. }
        | Action::MenuCommand(_)
        | Action::KeyEquivalent { .. } => unreachable!(),
        Action::WakeRedraw => {
            if let Some(view) = w.contentView() {
                view.updateLayer();
            }
        }
        Action::TypeAscii(text) => {
            for c in text.chars() {
                let string = NSString::from_str(&c.to_string());
                if let Some(e)=NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(NSEventType::KeyDown,NSPoint::ZERO,NSEventModifierFlags::empty(),0.0,w.windowNumber(),None,&string,&string,false,0) {app.sendEvent(&e);}
            }
        }
        Action::Text(_)
        | Action::TextRange { .. }
        | Action::PreeditRange { .. }
        | Action::Unmark
        | Action::ExpectTextState { .. }
        | Action::ExpectNoText
        | Action::ExpectTextRect { .. }
        | Action::Preedit(_)
        | Action::TextCommand(_)
        | Action::ExpectText { .. } => {
            use objc2_app_kit::NSTextInputClient;
            use objc2_foundation::NSRange;
            let view = w.contentView().expect("selftest content view");
            let view = view
                .downcast_ref::<crate::view::TekesView>()
                .expect("TekesView");
            match action {
                Action::ExpectTextRect {
                    range,
                    actual,
                    nonzero_width,
                } => {
                    validate_expected_text_rect(view, &range, &actual, nonzero_width)
                        .unwrap_or_else(|e| panic!("{e}"));
                }
                Action::TextRange { text, replacement } => unsafe {
                    let range = replacement.map_or(NSRange::new(isize::MAX as usize, 0), |r| {
                        NSRange::new(r.start, r.end.saturating_sub(r.start))
                    });
                    view.insertText_replacementRange(&NSString::from_str(&text), range);
                },
                Action::PreeditRange {
                    text,
                    selection,
                    replacement,
                } => unsafe {
                    let range = replacement.map_or(NSRange::new(isize::MAX as usize, 0), |r| {
                        NSRange::new(r.start, r.end.saturating_sub(r.start))
                    });
                    view.setMarkedText_selectedRange_replacementRange(
                        &NSString::from_str(&text),
                        NSRange::new(
                            selection.start,
                            selection.end.saturating_sub(selection.start),
                        ),
                        range,
                    );
                },
                Action::Unmark => view.unmarkText(),
                Action::ExpectNoText => {
                    validate_expect_no_text(view).unwrap_or_else(|e| panic!("{e}"));
                }
                Action::ExpectTextState {
                    text,
                    selection,
                    marked,
                    query,
                    actual,
                } => {
                    validate_expected_text_state(view, &text, &selection, &marked, &query, &actual)
                        .unwrap_or_else(|e| panic!("{e}"));
                }
                Action::Text(text) => unsafe {
                    view.insertText_replacementRange(
                        &NSString::from_str(&text),
                        NSRange::new(isize::MAX as usize, 0),
                    );
                },
                Action::Preedit(text) => unsafe {
                    view.setMarkedText_selectedRange_replacementRange(
                        &NSString::from_str(&text),
                        NSRange::new(text.encode_utf16().count(), 0),
                        NSRange::new(isize::MAX as usize, 0),
                    );
                },
                Action::TextCommand(command) => unsafe {
                    view.doCommandBySelector(objc2::runtime::Sel::register(
                        std::ffi::CString::new(command).unwrap().as_c_str(),
                    ));
                },
                Action::ExpectText { text, marked } => {
                    let result = unsafe {
                        view.attributedSubstringForProposedRange_actualRange(
                            NSRange::new(0, usize::MAX),
                            std::ptr::null_mut(),
                        )
                    }
                    .map(|s| s.string().to_string());
                    if result.as_deref() != Some(text.as_str()) || view.hasMarkedText() != marked {
                        eprintln!(
                            "SELFTEST FAIL text={result:?} marked={}",
                            view.hasMarkedText()
                        );
                        std::process::exit(3);
                    }
                    let selected = view.selectedRange();
                    let rect = unsafe {
                        view.firstRectForCharacterRange_actualRange(selected, std::ptr::null_mut())
                    };
                    assert!(
                        rect.origin.x.is_finite()
                            && rect.origin.y.is_finite()
                            && rect.size.height > 0.0
                    );
                    eprintln!(
                        "SELFTEST PASS text query, selection {selected:?}, candidate rect {rect:?}"
                    );
                }
                _ => unreachable!(),
            }
        }
        Action::Close => w.performClose(None),
        Action::MouseMove { x, y } => {
            if let (Some(v), Some(e)) = (
                w.contentView(),
                mouse_event(&w, NSEventType::MouseMoved, x, y, 0),
            ) {
                v.mouseMoved(&e);
            }
        }
        Action::MouseExit => {
            // SAFETY: 不带用户数据（null 指针）。
            let e = unsafe {
                NSEvent::enterExitEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_trackingNumber_userData(
                    NSEventType::MouseExited,
                    win_point(&w, -1.0, -1.0),
                    NSEventModifierFlags::empty(),
                    0.0,
                    w.windowNumber(),
                    None,
                    0,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if let (Some(v), Some(e)) = (w.contentView(), e) {
                v.mouseExited(&e);
            }
        }
        Action::Click { x, y } => {
            for ty in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
                if let Some(e) = mouse_event(&w, ty, x, y, 1) {
                    app.sendEvent(&e);
                }
            }
        }
        Action::ClickPublished { label, secondary } => {
            use objc2::DefinedClass;
            let content = w.contentView().expect("review content view");
            let view = content
                .downcast_ref::<crate::view::TekesView>()
                .expect("review TekesView");
            let shared = view
                .ivars()
                .shared
                .upgrade()
                .expect("selftest view shared alive");
            dispatch_published_click_in_window(
                &app, &w, &shared, label, None, secondary, None, mtm,
            )
            .unwrap_or_else(|e| panic!("{e}"));
        }
        Action::AXPressPublished { label } => {
            use objc2::{DefinedClass, msg_send, runtime::Bool, sel};
            let content = w.contentView().expect("review content view");
            let view = content
                .downcast_ref::<crate::view::TekesView>()
                .expect("review TekesView");
            let shared = view
                .ivars()
                .shared
                .upgrade()
                .expect("selftest view shared alive");
            let node = find_unique_published_label(&shared, label).unwrap_or_else(|| {
                let published: Vec<_> = shared
                    .accessibility_nodes
                    .borrow()
                    .iter()
                    .map(|n| (n.key, n.label.clone(), n.role, n.enabled, n.frame))
                    .collect();
                panic!("published label `{label}` missing or not unique; published={published:?}");
            });
            let element = shared
                .accessibility_elements
                .borrow()
                .get(&node.key)
                .cloned()
                .unwrap_or_else(|| {
                    panic!(
                        "native accessibility element for `{label}` ({:?}) missing",
                        node.key
                    );
                });
            unsafe {
                let allowed: Bool = msg_send![
                    &*element,
                    isAccessibilitySelectorAllowed:sel!(accessibilityPerformPress)
                ];
                assert!(
                    allowed.as_bool(),
                    "AXPressPublished is not allowed for label `{label}` ({:?})",
                    node.key
                );
                let pressed: bool = msg_send![&*element, accessibilityPerformPress];
                assert!(
                    pressed,
                    "AXPressPublished was not accepted for label `{label}` ({:?})",
                    node.key
                );
            }
            eprintln!(
                "SELFTEST PASS AXPressPublished label={label} key={:?}; not VoiceOver evidence",
                node.key
            );
        }
        Action::ExpectPublishedLabel { label, present } => {
            use objc2::DefinedClass;
            let content = w.contentView().expect("review content view");
            let view = content
                .downcast_ref::<crate::view::TekesView>()
                .expect("review TekesView");
            let shared = view
                .ivars()
                .shared
                .upgrade()
                .expect("selftest view shared alive");
            if present {
                let node = find_unique_published_label(&shared, label).unwrap_or_else(|| {
                    let published: Vec<_> = shared
                        .accessibility_nodes
                        .borrow()
                        .iter()
                        .map(|n| (n.key, n.label.clone(), n.role, n.enabled, n.frame))
                        .collect();
                    panic!(
                        "expected published label `{label}` to be uniquely present (app_active={}, win_key={}, win_visible={}); published={published:?}",
                        app.isActive(),
                        w.isKeyWindow(),
                        w.isVisible(),
                    );
                });
                eprintln!(
                    "SELFTEST PASS ExpectPublishedLabel label={label} present=true key={:?}",
                    node.key
                );
            } else {
                let leaked: Vec<_> = shared
                    .accessibility_nodes
                    .borrow()
                    .iter()
                    .filter(|n| n.label == label)
                    .map(|n| (n.key, n.label.clone(), n.role, n.enabled, n.frame))
                    .collect();
                assert!(
                    leaked.is_empty(),
                    "expected label `{label}` to be absent from published AX nodes, found={leaked:?}"
                );
                eprintln!("SELFTEST PASS ExpectPublishedLabel label={label} present=false");
            }
        }
        Action::InspectPublishedNodes(hook) => {
            use objc2::DefinedClass;
            let content = w.contentView().expect("review content view");
            let view = content
                .downcast_ref::<crate::view::TekesView>()
                .expect("review TekesView");
            let shared = view
                .ivars()
                .shared
                .upgrade()
                .expect("selftest view shared alive");
            let snaps: Vec<PublishedNodeSnapshot> = shared
                .accessibility_nodes
                .borrow()
                .iter()
                .map(|n| PublishedNodeSnapshot {
                    label: n.label.clone(),
                    role: n.role,
                    enabled: n.enabled,
                    selected: n.selected,
                    frame: n.frame,
                })
                .collect();
            (hook.0)(&snaps);
        }
        Action::KeyCharactersModified {
            key_code,
            chars,
            modifiers,
        } => {
            let flags = NSEventModifierFlags::from_bits_retain(modifiers.to_ns_flags());
            let text = NSString::from_str(chars);
            eprintln!(
                "SELFTEST native modified key code={key_code} chars={chars:?} modifiers={modifiers:?}"
            );
            for ty in [NSEventType::KeyDown, NSEventType::KeyUp] {
                let event=NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(ty,NSPoint::ZERO,flags,0.,w.windowNumber(),None,&text,&text,false,key_code).expect("native review modified key");
                app.sendEvent(&event);
            }
        }
        Action::Key { key_code } | Action::KeyCharacters { key_code, .. } => {
            let chars = match action {
                Action::KeyCharacters { chars, .. } => chars,
                _ => "",
            };
            for ty in [NSEventType::KeyDown, NSEventType::KeyUp] {
                if let Some(e) = key_event(&w, ty, key_code, chars) {
                    app.sendEvent(&e);
                }
            }
        }
        Action::ScrollWheel {
            x,
            y,
            delta_x,
            delta_y,
        } => {
            use objc2_core_foundation::CGPoint;
            use objc2_core_graphics::{CGEvent, CGScrollEventUnit};
            let cg = CGEvent::new_scroll_wheel_event2(
                None,
                CGScrollEventUnit::Line,
                2,
                delta_y,
                delta_x,
                0,
            )
            .expect("create scroll-wheel event");
            let point = win_point(&w, x, y);
            let primary_height = objc2_app_kit::NSScreen::screens(mtm)
                .firstObject()
                .expect("primary display for scroll coordinate conversion")
                .frame()
                .size
                .height;
            // A synthesized NSEvent has no NSWindow, so sendEvent cannot hit-test
            // it. Supply window coordinates and call the real content view's
            // native scrollWheel: entry, which performs the original conversion
            // and dispatches Event::Scroll. Do not call the Rust host directly.
            CGEvent::set_location(Some(&cg), CGPoint::new(point.x, primary_height - point.y));
            let event = NSEvent::eventWithCGEvent(&cg).expect("wrap native scroll event");
            let actual = event.locationInWindow();
            assert!(
                (actual.x - point.x).abs() < 1e-6 && (actual.y - point.y).abs() < 1e-6,
                "native synthesized scroll must carry the requested window coordinates"
            );
            eprintln!(
                "SELFTEST native scroll window={} point={actual:?} delta=({}, {})",
                w.windowNumber(),
                event.scrollingDeltaX(),
                event.scrollingDeltaY(),
            );
            w.contentView()
                .expect("real native content view")
                .scrollWheel(&event);
        }
        Action::WindowLight | Action::WindowDark(_) => {
            if let Err(err) = apply_window_theme(&w, &action) {
                fail_legacy_script(err);
            }
        }
        Action::Capture { path } => {
            let number = w.windowNumber();
            std::thread::spawn(move || {
                run_screencapture_window(number, &path);
            });
        }
        Action::HideApp | Action::ActivateApp | Action::Hook(_) => unreachable!(),
    }
}

fn screencapture_dotfile(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with('.') {
        return None;
    }
    Some(path.with_file_name(format!(".{name}")))
}

fn png_has_iend(path: &std::path::Path) -> bool {
    const HEADER: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    const TRAILER: &[u8; 8] = b"IEND\xaeB`\x82";
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.len() >= 16 && &bytes[..8] == HEADER && &bytes[bytes.len() - 8..] == TRAILER
}

fn run_screencapture_window(window_number: isize, path: &str) {
    let dest = std::path::Path::new(path);
    let dot_path = screencapture_dotfile(dest);
    if let Some(dot) = &dot_path {
        let _ = std::fs::remove_file(dot);
    }
    let mut child = match std::process::Command::new("screencapture")
        .args(["-o", "-x", "-l", &window_number.to_string(), path])
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            eprintln!("selftest: screencapture spawn failed -> {path}: {err}");
            return;
        }
    };
    let start = std::time::Instant::now();
    let deadline = start + Duration::from_secs(6);
    let mut dot_complete_since: Option<std::time::Instant> = None;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                eprintln!("selftest: screencapture -> {path}: Ok({status})");
                return;
            }
            Ok(None) => {}
            Err(err) => {
                eprintln!("selftest: screencapture wait error -> {path}: {err}");
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
        if !dest.exists()
            && let Some(dot) = &dot_path
            && png_has_iend(dot)
        {
            let since = *dot_complete_since.get_or_insert_with(std::time::Instant::now);
            if since.elapsed() >= Duration::from_millis(350) {
                let _ = child.kill();
                let _ = child.wait();
                if !dest.exists() && dot.exists() {
                    match std::fs::rename(dot, dest) {
                        Ok(()) => {
                            eprintln!(
                                "selftest: screencapture metadata-stalled -> rescued {path} from dotfile"
                            );
                        }
                        Err(err) => {
                            eprintln!(
                                "selftest: screencapture rescue rename failed -> {path}: {err}"
                            );
                        }
                    }
                }
                return;
            }
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            eprintln!("selftest: screencapture timed out -> {path}");
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn dispatch_script_action(action: Action) {
    let ctx = Box::into_raw(Box::new(action)).cast::<c_void>();
    // SAFETY: the process-wide main queue delivers the box to run_step once.
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, run_step) };
}

fn capture_script_window(path: &str) -> Result<(), String> {
    // Resolve on the main queue after prior actions. Check the same window on
    // both sides of screencapture without blocking the AppKit run loop.
    let target = |number: Option<isize>, stage: &'static str| {
        let (send, receive) = std::sync::mpsc::channel();
        let context = format!("{stage} capture {path}");
        dispatch_script_action(Action::Hook(SelftestHook(Arc::new(move || {
            let app =
                NSApplication::sharedApplication(MainThreadMarker::new().expect("main queue"));
            let window = match number {
                Some(id) => find_window_by_number(&app, id),
                None => active_selftest_window(&app),
            };
            let result = window
                .ok_or_else(|| format!("{context}: missing window"))
                .and_then(|w| check_window_theme(&w, &context).map(|()| w.windowNumber()));
            let _ = send.send(result);
        }))));
        receive
            .recv_timeout(Duration::from_secs(5))
            .map_err(|err| format!("{stage} capture {path}: {err}"))?
    };
    let number = target(None, "before")?;
    run_screencapture_window(number, path);
    target(Some(number), "after").map(|_| ())
}

/// 在后台线程里按时间表执行步骤。截图尚未完成时，延迟后续操作，保持主线程响应。
pub fn run_script(steps: Vec<(u64, Action)>) {
    // The legacy runner also drives hover reviews. Scope continuity to
    // each hover sequence; intentional window transitions stay independent.
    std::thread::spawn(move || {
        let mut hover = None::<ActiveWindowGuard>;
        let mut last = 0;
        let mut capture_elapsed = Duration::ZERO;
        for (t, action) in steps {
            let delay = Duration::from_millis(t.saturating_sub(last));
            std::thread::sleep(delay.saturating_sub(capture_elapsed));
            last = t;
            capture_elapsed = Duration::ZERO;
            let moving = matches!(action, Action::MouseMove { .. } | Action::MouseExit);
            if moving || hover.is_some() {
                let guard = hover.get_or_insert_with(ActiveWindowGuard::new);
                let started = std::time::Instant::now();
                let result = if moving {
                    run_script_awaiting_published_with_guard(
                        vec![(0, action.clone())],
                        Duration::from_secs(5),
                        PublishedTimeoutBehavior::StopRunLoop,
                        guard.clone(),
                    )
                    .wait()
                } else if let Action::Capture { path } = &action {
                    let result = guard.capture(path);
                    capture_elapsed = started.elapsed();
                    result
                } else {
                    guard.check_from_worker("scripted hover")
                };
                if let Err(err) = result {
                    // Fire-and-forget scripts have no result receiver. Use the
                    // same failure exit as the existing script assertions.
                    fail_legacy_script(err);
                }
                if moving || matches!(action, Action::Capture { .. }) {
                    continue;
                }
                if !matches!(
                    action,
                    Action::WakeRedraw | Action::Log(_) | Action::Hook(_) | Action::MenuCommand(_)
                ) {
                    hover = None;
                }
            }
            if let Action::Capture { path } = action {
                let started = std::time::Instant::now();
                if let Err(err) = capture_script_window(&path) {
                    fail_legacy_script(err);
                }
                capture_elapsed = started.elapsed();
                continue;
            }
            if let Action::ExpectPublishedLabel { label, .. } = &action {
                let gate = PublishedWaitGate::new();
                let (complete, completed) = std::sync::mpsc::channel::<PublishedStepSignal>();
                let ctx = Box::into_raw(Box::new((
                    Arc::clone(&gate),
                    action.clone(),
                    None::<crate::AccessibilityKey>,
                    None::<isize>,
                    None::<ActiveWindowGuard>,
                    complete,
                )))
                .cast::<c_void>();
                // SAFETY: 主队列在进程生命周期内有效；await_published_step 消费 ctx。
                unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, await_published_step) };
                if matches!(
                    completed.recv_timeout(Duration::from_secs(5)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) && gate.try_timeout().is_ok()
                {
                    let expire_ctx = Box::into_raw(Box::new((Arc::clone(&gate), *label, false)))
                        .cast::<c_void>();
                    // SAFETY: expire_published_step cleans up PUBLISHED_STEP before run_step executes.
                    unsafe {
                        dispatch_async_f(
                            &raw const _dispatch_main_q,
                            expire_ctx,
                            expire_published_step,
                        );
                    }
                    dispatch_script_action(action);
                }
            } else {
                dispatch_script_action(action);
            }
        }
    });
}

fn find_unique_published_label(
    shared: &crate::shared::Shared,
    label: &str,
) -> Option<crate::accessibility::AccessibilityNode> {
    let nodes_ref = shared.accessibility_nodes.borrow();
    let mut matches: Vec<_> = nodes_ref
        .iter()
        .filter(|node| node.label == label)
        .collect();
    if matches.len() > 1 {
        let interactive: Vec<_> = matches
            .iter()
            .copied()
            .filter(|node| {
                !matches!(
                    node.role,
                    crate::AccessibilityRole::StaticText | crate::AccessibilityRole::Group
                )
            })
            .collect();
        if interactive.len() == 1 {
            matches = interactive;
        }
    }
    if matches.len() == 1 && matches[0].frame.size.width > 0. && matches[0].frame.size.height > 0. {
        Some(matches[0].clone())
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveTextTarget {
    window_number: isize,
    key: crate::AccessibilityKey,
    label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TextInputTargetSnapshot {
    app_active: bool,
    key_window_number: Option<isize>,
    target_window_number: Option<isize>,
    target_window_key: bool,
    target_window_visible: bool,
    first_responder_is_view: bool,
    has_active_text_input: bool,
    selected_range: objc2_foundation::NSRange,
    target_ax_present: bool,
    target_ax_focused: bool,
    target_ax_is_text_role: bool,
    focused_ax_summary: Vec<String>,
}

fn is_text_input_role(role: crate::AccessibilityRole) -> bool {
    matches!(
        role,
        crate::AccessibilityRole::TextField
            | crate::AccessibilityRole::TextArea
            | crate::AccessibilityRole::SearchField
    )
}

fn format_ns_range(range: objc2_foundation::NSRange) -> String {
    if range.location == isize::MAX as usize {
        "NSNotFound".to_owned()
    } else {
        format!(
            "{}..{}",
            range.location,
            range.location.saturating_add(range.length)
        )
    }
}

fn find_window_by_number(
    app: &NSApplication,
    window_number: isize,
) -> Option<objc2::rc::Retained<NSWindow>> {
    app.windows()
        .iter()
        .find(|w| w.windowNumber() == window_number)
}

fn snapshot_text_input_target(
    app: &NSApplication,
    window: Option<&NSWindow>,
    expected: Option<&ActiveTextTarget>,
) -> TextInputTargetSnapshot {
    use objc2::DefinedClass;
    use objc2_app_kit::NSTextInputClient;
    let app_active = app.isActive();
    let key_window_number = app.keyWindow().map(|k| k.windowNumber());
    let Some(w) = window else {
        return TextInputTargetSnapshot {
            app_active,
            key_window_number,
            target_window_number: expected.map(|t| t.window_number),
            target_window_key: false,
            target_window_visible: false,
            first_responder_is_view: false,
            has_active_text_input: false,
            selected_range: objc2_foundation::NSRange::new(isize::MAX as usize, 0),
            target_ax_present: false,
            target_ax_focused: false,
            target_ax_is_text_role: false,
            focused_ax_summary: Vec::new(),
        };
    };
    let target_window_number = Some(w.windowNumber());
    let target_window_key = w.isKeyWindow();
    let target_window_visible = w.isVisible();
    let Some(content) = w.contentView() else {
        return TextInputTargetSnapshot {
            app_active,
            key_window_number,
            target_window_number,
            target_window_key,
            target_window_visible,
            first_responder_is_view: false,
            has_active_text_input: false,
            selected_range: objc2_foundation::NSRange::new(isize::MAX as usize, 0),
            target_ax_present: false,
            target_ax_focused: false,
            target_ax_is_text_role: false,
            focused_ax_summary: Vec::new(),
        };
    };
    let Some(view) = content.downcast_ref::<crate::view::TekesView>() else {
        return TextInputTargetSnapshot {
            app_active,
            key_window_number,
            target_window_number,
            target_window_key,
            target_window_visible,
            first_responder_is_view: false,
            has_active_text_input: false,
            selected_range: objc2_foundation::NSRange::new(isize::MAX as usize, 0),
            target_ax_present: false,
            target_ax_focused: false,
            target_ax_is_text_role: false,
            focused_ax_summary: Vec::new(),
        };
    };
    let first_responder_is_view = w.firstResponder().as_ref().is_some_and(|r| {
        std::ptr::eq(
            (&**r as *const objc2_app_kit::NSResponder).cast::<c_void>(),
            (view as *const crate::view::TekesView).cast::<c_void>(),
        )
    });
    let selected_range = view.selectedRange();
    let (
        has_active_text_input,
        target_ax_present,
        target_ax_focused,
        target_ax_is_text_role,
        focused_ax_summary,
    ) = if let Some(shared) = view.ivars().shared.upgrade() {
        let has_text_input = shared.text_input.borrow().is_some();
        let nodes = shared.accessibility_nodes.borrow();
        let target_node = expected.and_then(|t| nodes.iter().find(|n| n.key == t.key));
        let present = target_node.is_some();
        let focused = target_node.is_some_and(|n| n.focused);
        let is_text = target_node.is_some_and(|n| is_text_input_role(n.role));
        let focused_summary = nodes
            .iter()
            .filter(|n| n.focused)
            .map(|n| format!("{:?}({:?}:{:?})", n.role, n.key, n.label))
            .collect();
        (has_text_input, present, focused, is_text, focused_summary)
    } else {
        (false, false, false, false, Vec::new())
    };
    TextInputTargetSnapshot {
        app_active,
        key_window_number,
        target_window_number,
        target_window_key,
        target_window_visible,
        first_responder_is_view,
        has_active_text_input,
        selected_range,
        target_ax_present,
        target_ax_focused,
        target_ax_is_text_role,
        focused_ax_summary,
    }
}

fn validate_text_input_target(
    step_name: &str,
    expected: Option<&ActiveTextTarget>,
    target_window: Option<isize>,
    snap: &TextInputTargetSnapshot,
) -> Result<(), String> {
    let expected_window = expected.map(|t| t.window_number).or(target_window);
    let mut reasons = Vec::new();
    if !snap.app_active {
        reasons.push("application is not active");
    }
    if !snap.target_window_visible {
        reasons.push("target window is not visible");
    }
    if !snap.target_window_key {
        reasons.push("target window is not keyWindow");
    }
    if let Some(exp_win) = expected_window {
        if snap.key_window_number != Some(exp_win) {
            reasons.push("keyWindow does not match target window");
        }
        if snap.target_window_number != Some(exp_win) {
            reasons.push("target window disappeared or changed");
        }
    } else if snap.key_window_number.is_none() {
        reasons.push("no keyWindow");
    }
    if !snap.first_responder_is_view {
        reasons.push("target TekesView is not window firstResponder");
    }
    if !snap.has_active_text_input {
        reasons.push("no active text_input owner");
    }
    if snap.selected_range.location == isize::MAX as usize {
        reasons.push("selectedRange is NSNotFound");
    }
    if expected.is_some() {
        if !snap.target_ax_present {
            reasons.push("expected text accessibility node is missing");
        } else if !snap.target_ax_is_text_role {
            reasons.push("expected accessibility node is not a text-input role");
        } else if !snap.target_ax_focused {
            reasons.push("expected composer accessibility node is not focused");
        }
    }
    if reasons.is_empty() {
        return Ok(());
    }
    let expected_desc = match expected {
        Some(t) => format!(
            "app_active=true window={} key={:?} label={:?} window_key=true first_responder=true active_text_input=true ax_focused=true",
            t.window_number, t.key, t.label
        ),
        None => format!(
            "app_active=true window={:?} window_key=true first_responder=true active_text_input=true",
            expected_window
        ),
    };
    let actual_desc = format!(
        "app_active={} key_window={:?} target_window={:?} window_key={} window_visible={} first_responder_is_view={} active_text_input={} selected_range={} target_ax_present={} target_ax_is_text_role={} target_ax_focused={} focused_ax={:?}",
        snap.app_active,
        snap.key_window_number,
        snap.target_window_number,
        snap.target_window_key,
        snap.target_window_visible,
        snap.first_responder_is_view,
        snap.has_active_text_input,
        format_ns_range(snap.selected_range),
        snap.target_ax_present,
        snap.target_ax_is_text_role,
        snap.target_ax_focused,
        snap.focused_ax_summary,
    );
    Err(format!(
        "{step_name} aborted due to focus/target loss ({}): expected [{expected_desc}], actual [{actual_desc}]",
        reasons.join("; ")
    ))
}

/// Stable machine-readable error code emitted when an opt-in active-window
/// guard detects focus loss, transient blur-and-return, key-window switch, or
/// window hide/close/retirement during a guarded interaction.
pub const ACTIVE_WINDOW_INTERRUPTED_CODE: &str = "SELFTEST_ACTIVE_WINDOW_INTERRUPTED";

/// A different pointer event entered the target view during a scripted hover.
pub const POINTER_INTERRUPTED_CODE: &str = "SELFTEST_POINTER_INTERRUPTED";

/// Both errors invalidate the sample. Neither is a successful test or an
/// instruction to retry. Keep the specific code in the failure report.
pub fn is_input_interrupted_error(error: &str) -> bool {
    is_active_window_interrupted_error(error) || error.contains(POINTER_INTERRUPTED_CODE)
}

/// Returns `true` when `error` reports an opt-in active-window interruption.
pub fn is_active_window_interrupted_error(error: &str) -> bool {
    error.contains(ACTIVE_WINDOW_INTERRUPTED_CODE)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveWindowLease {
    window_number: isize,
    focus_loss_epoch: u64,
    pointer_epoch: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveWindowSnapshot {
    window_number: Option<isize>,
    key_window_number: Option<isize>,
    process_id: u32,
    front_pid: Option<i32>,
    frontmost: bool,
    app_active: bool,
    window_key: bool,
    window_visible: bool,
    window_closed_or_dormant: bool,
    focus_loss_epoch: Option<u64>,
    pointer_epoch: Option<u64>,
}

/// Reusable opt-in active-window guard spanning one or more scripted calls.
/// Clone and pass the same guard into multiple
/// [`run_script_awaiting_published_with_guard`] calls (or call [`Self::check`]
/// inside `Action::Hook`) to keep one uninterrupted focus lease across steps.
#[derive(Clone, Debug, Default)]
pub struct ActiveWindowGuard {
    lease: Arc<std::sync::Mutex<Option<ActiveWindowLease>>>,
}

impl ActiveWindowGuard {
    /// Create an unarmed guard that binds to the active target window on the
    /// first guarded step.
    pub fn new() -> Self {
        Self::default()
    }

    /// Eagerly arm the guard on the main thread against the current active window.
    pub fn begin(step_name: &str) -> Result<Self, String> {
        let guard = Self::new();
        let mtm = MainThreadMarker::new().expect("main queue");
        let app = NSApplication::sharedApplication(mtm);
        guard.validate_or_arm(step_name, &app, None)?;
        Ok(guard)
    }

    /// Verify uninterrupted focus/window continuity on the main thread.
    /// Fails with [`ACTIVE_WINDOW_INTERRUPTED_CODE`] if not yet armed or after
    /// any blur (including transient blur-and-return) or window change.
    pub fn check(&self, step_name: &str) -> Result<(), String> {
        let lease = self.current_lease().ok_or_else(|| {
            format!("{ACTIVE_WINDOW_INTERRUPTED_CODE}: {step_name} checked before guard was armed")
        })?;
        let mtm = MainThreadMarker::new().expect("main queue");
        let app = NSApplication::sharedApplication(mtm);
        let snap = snapshot_active_window(&app, Some(lease.window_number));
        validate_active_window_snapshot(step_name, Some(lease), &snap)?;
        let window = find_window_by_number(&app, lease.window_number)
            .ok_or_else(|| format!("{ACTIVE_WINDOW_INTERRUPTED_CODE}: missing target window"))?;
        check_window_theme(&window, step_name)
    }

    /// Check from a coordinator thread while the AppKit loop is running.
    /// Do not hold a lock used by the UI. Unlike sampling the frontmost PID,
    /// epochs also detect transient loss and restoration between checkpoints.
    pub fn check_from_worker(&self, stage: &str) -> Result<(), String> {
        if MainThreadMarker::new().is_some() {
            return self.check(stage);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let guard = self.clone();
        let name = stage.to_owned();
        dispatch_script_action(Action::Hook(SelftestHook(Arc::new(move || {
            let _ = tx.send(guard.check(&name));
        }))));
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|err| format!("{stage}: main-thread input check failed: {err}"))?
    }

    /// Rate-limited checkpoint for domain-specific polling loops. Call with
    /// terminal=true before accepting a sample or reporting its timeout.
    pub fn poll_check(&self) -> impl FnMut(&str, bool) -> Result<(), String> + '_ {
        let mut last = std::time::Instant::now();
        move |stage, terminal| {
            if terminal || last.elapsed() >= Duration::from_millis(350) {
                self.check_from_worker(stage)?;
                last = std::time::Instant::now();
            }
            Ok(())
        }
    }

    fn end_hover(&self) {
        if let Some(lease) = self.lease.lock().expect("input lease").as_mut() {
            lease.pointer_epoch = None;
        }
    }

    fn dispatch_hover(&self, action: Action, lease: ActiveWindowLease) -> Result<(), String> {
        let shared = find_shared_for_window(lease.window_number)
            .ok_or_else(|| format!("{ACTIVE_WINDOW_INTERRUPTED_CODE}: hover target retired"))?;
        let before = shared.pointer_epoch.get();
        run_step_inner(action);
        let after = shared.pointer_epoch.get();
        if after == before {
            return Err(format!(
                "selftest: pointer event was not delivered to window {}",
                lease.window_number
            ));
        }
        self.lease
            .lock()
            .expect("input lease")
            .as_mut()
            .expect("armed")
            .pointer_epoch = Some(after);
        Ok(())
    }

    fn capture(&self, path: &str) -> Result<(), String> {
        self.check_from_worker(&format!("before capture {path}"))?;
        let lease = self.current_lease().expect("checked lease");
        run_screencapture_window(lease.window_number, path);
        self.check_from_worker(&format!("after capture {path}"))
    }

    /// On a worker thread, attempt one published click. Only a timeout
    /// looking up this exact label in the same active window is a miss.
    /// In particular, a failed dispatch must never count as proof of absence.
    pub fn try_click_published(
        &self,
        label: &'static str,
        timeout: Duration,
    ) -> Result<bool, String> {
        let result = run_script_awaiting_published_with_guard(
            vec![(
                0,
                Action::ClickPublished {
                    label,
                    secondary: false,
                },
            )],
            timeout,
            PublishedTimeoutBehavior::ContinueUntilScriptStops,
            self.clone(),
        )
        .wait();
        match result {
            Ok(()) => Ok(true),
            Err(err) if err == published_label_timeout(label, timeout) => {
                self.check_from_worker("published click lookup")?;
                Ok(false)
            }
            Err(err) => Err(err),
        }
    }

    fn current_lease(&self) -> Option<ActiveWindowLease> {
        self.lease.lock().ok().and_then(|g| *g)
    }

    fn validate_or_arm(
        &self,
        step_name: &str,
        app: &NSApplication,
        target_window: Option<isize>,
    ) -> Result<ActiveWindowLease, String> {
        let existing = self.current_lease();
        let lookup = existing.map(|l| l.window_number).or(target_window);
        let snap = snapshot_active_window(app, lookup);
        let lease = validate_active_window_snapshot(step_name, existing, &snap)?;
        if existing.is_none()
            && let Ok(mut slot) = self.lease.lock()
        {
            slot.get_or_insert(lease);
        }
        Ok(lease)
    }

    fn check_if_armed(&self, step_name: &str, app: &NSApplication) -> Result<(), String> {
        let Some(lease) = self.current_lease() else {
            return Ok(());
        };
        let snap = snapshot_active_window(app, Some(lease.window_number));
        validate_active_window_snapshot(step_name, Some(lease), &snap).map(|_| ())
    }
}

fn find_shared_for_window(window_number: isize) -> Option<std::rc::Rc<crate::shared::Shared>> {
    crate::app::windows().into_iter().find(|shared| {
        shared
            .objects()
            .is_some_and(|objects| objects.window.windowNumber() == window_number)
    })
}

fn snapshot_active_window(
    app: &NSApplication,
    target_window: Option<isize>,
) -> ActiveWindowSnapshot {
    let app_active = app.isActive();
    let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication();
    let front_pid = front.as_ref().map(|a| a.processIdentifier());
    let frontmost =
        front.as_ref() == Some(&objc2_app_kit::NSRunningApplication::currentApplication());
    let key_window_number = app.keyWindow().map(|w| w.windowNumber());
    let win = match target_window {
        Some(num) => find_window_by_number(app, num),
        None => active_selftest_window(app),
    };
    let Some(w) = win else {
        return ActiveWindowSnapshot {
            window_number: target_window,
            key_window_number,
            process_id: std::process::id(),
            front_pid,
            frontmost,
            app_active,
            window_key: false,
            window_visible: false,
            window_closed_or_dormant: true,
            focus_loss_epoch: None,
            pointer_epoch: None,
        };
    };
    let window_number = w.windowNumber();
    let (window_closed_or_dormant, focus_loss_epoch, pointer_epoch) =
        find_shared_for_window(window_number).map_or((false, None, None), |shared| {
            (
                shared.is_inactive_surface(),
                Some(shared.focus_loss_epoch.get()),
                Some(shared.pointer_epoch.get()),
            )
        });
    ActiveWindowSnapshot {
        window_number: Some(window_number),
        key_window_number,
        process_id: std::process::id(),
        front_pid,
        frontmost,
        app_active,
        window_key: w.isKeyWindow(),
        window_visible: w.isVisible(),
        window_closed_or_dormant,
        focus_loss_epoch,
        pointer_epoch,
    }
}

fn validate_active_window_snapshot(
    step_name: &str,
    lease: Option<ActiveWindowLease>,
    snap: &ActiveWindowSnapshot,
) -> Result<ActiveWindowLease, String> {
    let mut reasons = Vec::new();
    if !snap.app_active {
        reasons.push("application is not active");
    }
    if !snap.frontmost {
        reasons.push("application is not frontmost");
    }
    if snap.window_closed_or_dormant {
        reasons.push("target window is closed or dormant");
    }
    if !snap.window_visible {
        reasons.push("target window is not visible");
    }
    if !snap.window_key {
        reasons.push("target window is not keyWindow");
    }
    let expected_window = lease.map(|l| l.window_number).or(snap.window_number);
    match (expected_window, snap.window_number) {
        (Some(expected), Some(actual)) if expected == actual => {}
        (Some(_), _) => reasons.push("target window disappeared or changed"),
        (None, _) => reasons.push("no target window"),
    }
    if let Some(expected) = expected_window {
        if snap.key_window_number != Some(expected) {
            reasons.push("keyWindow does not match target window");
        }
    } else if snap.key_window_number.is_none() {
        reasons.push("no keyWindow");
    }
    let epoch = match (lease, snap.focus_loss_epoch) {
        (Some(expected), Some(actual)) => {
            if actual != expected.focus_loss_epoch {
                reasons.push("transient focus loss or close event occurred");
            }
            Some(expected.focus_loss_epoch)
        }
        (Some(expected), None) => {
            reasons.push("target window focus-loss epoch unavailable");
            Some(expected.focus_loss_epoch)
        }
        (None, Some(actual)) => Some(actual),
        (None, None) => {
            reasons.push("target window focus-loss epoch unavailable");
            None
        }
    };
    if reasons.is_empty()
        && let (Some(window_number), Some(focus_loss_epoch)) = (snap.window_number, epoch)
    {
        let pointer_epoch = lease.and_then(|l| l.pointer_epoch);
        if let Some(expected) = pointer_epoch
            && snap.pointer_epoch != Some(expected)
        {
            return Err(format!(
                "{POINTER_INTERRUPTED_CODE}: {step_name} window={window_number} expected pointer epoch={expected}, actual={:?}",
                snap.pointer_epoch
            ));
        }
        return Ok(ActiveWindowLease {
            window_number,
            focus_loss_epoch,
            pointer_epoch,
        });
    }
    Err(format!(
        "{ACTIVE_WINDOW_INTERRUPTED_CODE}: {step_name} interrupted ({}); expected [app_active=true frontmost=true window={expected_window:?} key_window={expected_window:?} window_key=true window_visible=true closed_or_dormant=false focus_loss_epoch={:?}], actual [app_active={} frontmost={} front_pid={:?} process_id={} window={:?} key_window={:?} window_key={} window_visible={} closed_or_dormant={} focus_loss_epoch={:?}]",
        reasons.join("; "),
        lease.map(|l| l.focus_loss_epoch),
        snap.app_active,
        snap.frontmost,
        snap.front_pid,
        snap.process_id,
        snap.window_number,
        snap.key_window_number,
        snap.window_key,
        snap.window_visible,
        snap.window_closed_or_dormant,
        snap.focus_loss_epoch,
    ))
}

fn step_arms_active_window_guard(action: &Action) -> bool {
    matches!(
        action,
        Action::ClickPublished { .. }
            | Action::MouseMove { .. }
            | Action::MouseExit
            | Action::Click { .. }
            | Action::ScrollWheel { .. }
            | Action::KeyCharactersModified { .. }
            | Action::ExpectPublishedLabel { .. }
            | Action::InspectPublishedNodes(_)
            | Action::WakeRedraw
            | Action::Key { .. }
            | Action::KeyCharacters { .. }
            | Action::AXPressPublished { .. }
    )
}

fn run_guarded_key_action(
    app: &NSApplication,
    action: &Action,
    guard: &ActiveWindowGuard,
    lease: ActiveWindowLease,
) -> Result<bool, String> {
    let (key_code, chars) = match action {
        Action::Key { key_code } => (*key_code, ""),
        Action::KeyCharacters { key_code, chars } => (*key_code, *chars),
        _ => return Ok(false),
    };
    eprintln!("selftest: {action:?}");
    let w = find_window_by_number(app, lease.window_number).ok_or_else(|| {
        format!(
            "{ACTIVE_WINDOW_INTERRUPTED_CODE}: target window {} disappeared before dispatch",
            lease.window_number
        )
    })?;
    for ty in [NSEventType::KeyDown, NSEventType::KeyUp] {
        let phase = if ty == NSEventType::KeyDown {
            "Key (KeyDown)"
        } else {
            "Key (KeyUp)"
        };
        guard.check_if_armed(phase, app)?;
        let e = key_event(&w, ty, key_code, chars)
            .ok_or_else(|| format!("failed to construct native key event for {phase}"))?;
        app.sendEvent(&e);
    }
    Ok(true)
}

/// A main-thread sample of the actual foreground owner and File > Close state.
/// Window numbers are local evidence only. Another instance can have the same bundle ID.
#[derive(Clone, Copy, Debug)]
pub struct PrimaryWindowActivity {
    pub process_id: u32,
    pub front_pid: Option<i32>,
    pub frontmost: bool,
    pub app_active: bool,
    pub primary_window: Option<isize>,
    pub key_window: Option<isize>,
    pub close_enabled: Option<bool>,
}

impl PrimaryWindowActivity {
    /// Read in a selftest hook. Refresh the menu before sampling, as AX may cache
    /// its enabled state from before a focus transition.
    pub fn capture() -> Self {
        let mtm = MainThreadMarker::new().expect("main queue");
        let app = NSApplication::sharedApplication(mtm);
        update_selftest_menus(&app);
        let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication();
        Self {
            process_id: std::process::id(),
            front_pid: front.as_ref().map(|app| app.processIdentifier()),
            frontmost: front.as_ref()
                == Some(&objc2_app_kit::NSRunningApplication::currentApplication()),
            app_active: app.isActive(),
            primary_window: crate::app::primary_window_shared()
                .and_then(|s| s.objects().map(|o| o.window.windowNumber())),
            key_window: app.keyWindow().map(|window| window.windowNumber()),
            close_enabled: crate::menu_build::find_action_item(
                mtm,
                crate::menu_build::close_shortcut_action(),
            )
            .map(|item| item.isEnabled()),
        }
    }

    pub fn primary_is_active(&self) -> bool {
        self.app_active
            && self.frontmost
            && self.primary_window.is_some()
            && self.primary_window == self.key_window
    }

    pub fn another_process_is_active(&self) -> bool {
        !self.app_active
            && !self.frontmost
            && self
                .front_pid
                .is_some_and(|pid| pid > 0 && pid != self.process_id as i32)
    }
}

fn update_selftest_menus(app: &NSApplication) {
    if let Some(main_menu) = app.mainMenu() {
        main_menu.update();
        for top in main_menu.itemArray().iter() {
            if let Some(sub) = top.submenu() {
                sub.update();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_expect_lifecycle(
    app: &NSApplication,
    mtm: MainThreadMarker,
    label: &'static str,
    primary_visible: Option<bool>,
    primary_dormant: Option<bool>,
    visible_windows: Option<usize>,
    close_menu_title: Option<&'static str>,
    close_menu_enabled: Option<bool>,
    new_window_enabled: Option<bool>,
    redraws_delta_zero_since: Option<&'static str>,
) -> Result<(), String> {
    update_selftest_menus(app);
    let primary = crate::app::primary_window_shared();
    if let Some(expected) = primary_visible {
        let actual = primary
            .as_ref()
            .and_then(|s| s.objects())
            .is_some_and(|o| o.window.isVisible());
        if actual != expected {
            return Err(format!(
                "ExpectLifecycle({label}) primary_visible mismatch: expected {expected}, actual {actual}"
            ));
        }
    }
    if let Some(expected) = primary_dormant {
        let actual = primary.as_ref().is_some_and(|s| s.dormant.get());
        if actual != expected {
            return Err(format!(
                "ExpectLifecycle({label}) primary_dormant mismatch: expected {expected}, actual {actual}"
            ));
        }
        if expected && let Some(s) = primary.as_ref() {
            if s.animating.get() {
                return Err(format!(
                    "ExpectLifecycle({label}) animating remained active while dormant"
                ));
            }
            if !s.accessibility_nodes.borrow().is_empty()
                || !s.accessibility_elements.borrow().is_empty()
            {
                return Err(format!(
                    "ExpectLifecycle({label}) AX publication remained active while dormant"
                ));
            }
            let native_count = crate::accessibility::native::elements_for_parent(s, None).count();
            if native_count != 0 {
                return Err(format!(
                    "ExpectLifecycle({label}) native AX elements remained active while dormant: count={native_count}"
                ));
            }
        }
    }
    if let Some(expected) = visible_windows {
        let actual = crate::app::windows()
            .iter()
            .filter(|s| {
                !s.is_inactive_surface() && s.objects().is_some_and(|o| o.window.isVisible())
            })
            .count();
        if actual != expected {
            return Err(format!(
                "ExpectLifecycle({label}) visible_windows mismatch: expected {expected}, actual {actual}"
            ));
        }
    }
    if close_menu_title.is_some() || close_menu_enabled.is_some() {
        let item =
            crate::menu_build::find_action_item(mtm, crate::menu_build::close_shortcut_action())
                .ok_or_else(|| format!("ExpectLifecycle({label}) missing File -> Close item"))?;
        if let Some(expected_title) = close_menu_title
            && item.title().to_string() != expected_title
        {
            return Err(format!(
                "ExpectLifecycle({label}) close_menu_title mismatch: expected {expected_title:?}, actual {:?}",
                item.title().to_string()
            ));
        }
        if let Some(expected_enabled) = close_menu_enabled
            && item.isEnabled() != expected_enabled
        {
            return Err(format!(
                "ExpectLifecycle({label}) close_menu_enabled mismatch: expected {expected_enabled}, actual {}",
                item.isEnabled()
            ));
        }
    }
    if let Some(expected_new_enabled) = new_window_enabled {
        let item = crate::menu_build::find_action_item(mtm, crate::menu_build::reopen_action())
            .ok_or_else(|| format!("ExpectLifecycle({label}) missing File -> New Window item"))?;
        if item.isEnabled() != expected_new_enabled {
            return Err(format!(
                "ExpectLifecycle({label}) new_window_enabled mismatch: expected {expected_new_enabled}, actual {}",
                item.isEnabled()
            ));
        }
    }
    if let Some(mark_label) = redraws_delta_zero_since {
        let prev = REDRAW_MARKS
            .with(|marks| marks.borrow().get(mark_label).copied())
            .ok_or_else(|| format!("ExpectLifecycle({label}) unknown RedrawMark {mark_label}"))?;
        let cur = primary
            .as_ref()
            .map_or((0, 0), |s| (s.redraw_count.get(), s.animation_frames.get()));
        if cur != prev {
            return Err(format!(
                "ExpectLifecycle({label}) redraw/animation count changed since {mark_label}: {prev:?} -> {cur:?}"
            ));
        }
    }
    eprintln!("lifecycle-expect {label}: ok");
    Ok(())
}

fn validate_expect_no_text(view: &crate::view::TekesView) -> Result<(), String> {
    use objc2_app_kit::NSTextInputClient;
    let range = view.selectedRange();
    if range.location != isize::MAX as usize {
        return Err(format!(
            "ExpectNoText failed: expected NSNotFound, actual selectedRange={}",
            format_ns_range(range)
        ));
    }
    if view.hasMarkedText() {
        return Err(format!(
            "ExpectNoText failed: expected no marked text, actual markedRange={}",
            format_ns_range(view.markedRange())
        ));
    }
    eprintln!("SELFTEST PASS closed text owner is unpublished");
    Ok(())
}

fn validate_expected_text_rect_values(
    range: &std::ops::Range<usize>,
    expected_actual: &std::ops::Range<usize>,
    nonzero_width: bool,
    covered: objc2_foundation::NSRange,
    rect: objc2_foundation::NSRect,
) -> Result<(), String> {
    let want_covered = objc2_foundation::NSRange::new(
        expected_actual.start,
        expected_actual.end - expected_actual.start,
    );
    if covered != want_covered {
        return Err(format!(
            "ExpectTextRect actual range mismatch for {range:?}: expected {expected_actual:?}, actual {}",
            format_ns_range(covered)
        ));
    }
    if !(rect.origin.x.is_finite() && rect.origin.y.is_finite() && rect.size.height > 0.) {
        return Err(format!(
            "ExpectTextRect invalid rect for {range:?}: {rect:?}"
        ));
    }
    if (rect.size.width > 0.) != nonzero_width {
        return Err(format!(
            "ExpectTextRect width expectation mismatch for {range:?}: expected nonzero_width={nonzero_width}, actual rect={rect:?}"
        ));
    }
    eprintln!("SELFTEST PASS native range rect={range:?} actual={expected_actual:?} rect={rect:?}");
    Ok(())
}

fn validate_expected_text_rect(
    view: &crate::view::TekesView,
    range: &std::ops::Range<usize>,
    expected_actual: &std::ops::Range<usize>,
    nonzero_width: bool,
) -> Result<(), String> {
    use objc2_app_kit::NSTextInputClient;
    use objc2_foundation::NSRange;
    let mut covered = NSRange::new(isize::MAX as usize, 0);
    let rect = unsafe {
        view.firstRectForCharacterRange_actualRange(
            NSRange::new(range.start, range.end - range.start),
            &mut covered,
        )
    };
    validate_expected_text_rect_values(range, expected_actual, nonzero_width, covered, rect)
}

#[allow(clippy::too_many_arguments)]
fn validate_expected_text_state_values(
    text: &str,
    selection: &std::ops::Range<usize>,
    marked: &Option<std::ops::Range<usize>>,
    query: &std::ops::Range<usize>,
    actual: &std::ops::Range<usize>,
    selected: objc2_foundation::NSRange,
    native_marked: objc2_foundation::NSRange,
    complete: Option<String>,
    partial: Option<String>,
    actual_range: objc2_foundation::NSRange,
    rect: objc2_foundation::NSRect,
    hit_index: usize,
) -> Result<(), String> {
    let want_selected =
        objc2_foundation::NSRange::new(selection.start, selection.end - selection.start);
    if selected != want_selected {
        return Err(format!(
            "ExpectTextState selection mismatch: expected {selection:?} (utf16), actual {}",
            format_ns_range(selected)
        ));
    }
    let want_marked = marked.as_ref().map_or(
        objc2_foundation::NSRange::new(isize::MAX as usize, 0),
        |r| objc2_foundation::NSRange::new(r.start, r.end - r.start),
    );
    if native_marked != want_marked {
        return Err(format!(
            "ExpectTextState markedRange mismatch: expected {marked:?}, actual {}",
            format_ns_range(native_marked)
        ));
    }
    let Some(complete_text) = complete else {
        return Err(format!(
            "ExpectTextState active text query returned nil: expected text {text:?}"
        ));
    };
    if complete_text != text {
        return Err(format!(
            "ExpectTextState text mismatch: expected {text:?}, actual {complete_text:?}"
        ));
    }
    let Some(partial_text) = partial else {
        return Err(format!(
            "ExpectTextState query slice {query:?} returned nil"
        ));
    };
    let want_actual = objc2_foundation::NSRange::new(actual.start, actual.end - actual.start);
    if actual_range != want_actual {
        return Err(format!(
            "ExpectTextState actual query range mismatch: expected {actual:?}, actual {}",
            format_ns_range(actual_range)
        ));
    }
    let expected_partial =
        String::from_utf16_lossy(&text.encode_utf16().collect::<Vec<_>>()[actual.clone()]);
    if partial_text != expected_partial {
        return Err(format!(
            "ExpectTextState slice mismatch: expected {expected_partial:?}, actual {partial_text:?}"
        ));
    }
    if !(rect.origin.x.is_finite() && rect.origin.y.is_finite() && rect.size.height > 0.) {
        return Err(format!("ExpectTextState candidate rect invalid: {rect:?}"));
    }
    let utf16_len = text.encode_utf16().count();
    if hit_index > utf16_len {
        return Err(format!(
            "ExpectTextState characterIndexForPoint out of bounds: {hit_index} > {utf16_len}"
        ));
    }
    eprintln!(
        "SELFTEST PASS exact UTF16 text={text:?} selection={selection:?} marked={marked:?} query={query:?} actual={actual:?} candidate={rect:?} hit={hit_index}"
    );
    Ok(())
}

fn validate_expected_text_state(
    view: &crate::view::TekesView,
    text: &str,
    selection: &std::ops::Range<usize>,
    marked: &Option<std::ops::Range<usize>>,
    query: &std::ops::Range<usize>,
    actual: &std::ops::Range<usize>,
) -> Result<(), String> {
    use objc2_app_kit::NSTextInputClient;
    use objc2_foundation::NSRange;
    let selected = view.selectedRange();
    let native_marked = view.markedRange();
    let complete = unsafe {
        view.attributedSubstringForProposedRange_actualRange(
            NSRange::new(0, usize::MAX),
            std::ptr::null_mut(),
        )
    }
    .map(|s| s.string().to_string());
    let mut actual_range = NSRange::new(0, 0);
    let partial = unsafe {
        view.attributedSubstringForProposedRange_actualRange(
            NSRange::new(query.start, query.end - query.start),
            &mut actual_range,
        )
    }
    .map(|s| s.string().to_string());
    let rect =
        unsafe { view.firstRectForCharacterRange_actualRange(selected, std::ptr::null_mut()) };
    let hit_index = view.characterIndexForPoint(NSPoint::new(
        rect.origin.x,
        rect.origin.y + rect.size.height * 0.5,
    ));
    validate_expected_text_state_values(
        text,
        selection,
        marked,
        query,
        actual,
        selected,
        native_marked,
        complete,
        partial,
        actual_range,
        rect,
        hit_index,
    )
}

fn dispatch_published_click_in_window(
    app: &NSApplication,
    w: &NSWindow,
    shared: &crate::shared::Shared,
    label: &str,
    expected_key: Option<crate::AccessibilityKey>,
    secondary: bool,
    focus_guard: Option<&ActiveWindowGuard>,
    mtm: MainThreadMarker,
) -> Result<(isize, Option<ActiveTextTarget>), String> {
    if let Some(guard) = focus_guard {
        guard.check_if_armed("ClickPublished", app)?;
        guard.end_hover();
    } else if !is_window_active_for_selftest(app, w) {
        return Err(format!(
            "published click aborted because window {} is inactive or not key for `{label}` (app_active={}, window_key={}, window_visible={})",
            w.windowNumber(),
            app.isActive(),
            w.isKeyWindow(),
            w.isVisible()
        ));
    }
    let Some(objects) = shared.objects() else {
        return Err(format!(
            "published click target window dropped before dispatch: {label}"
        ));
    };
    if objects.window.windowNumber() != w.windowNumber() {
        return Err(format!(
            "published click target window mismatch for `{label}`: expected {}, actual {}",
            w.windowNumber(),
            objects.window.windowNumber()
        ));
    }
    let node = find_unique_published_label(shared, label).ok_or_else(|| {
        format!("published click label must identify one current original node: {label}")
    })?;
    if let Some(key) = expected_key
        && node.key != key
    {
        return Err(format!(
            "published click key changed before dispatch for `{label}`: expected {key:?}, actual {:?}",
            node.key
        ));
    }
    let target_window = w.windowNumber();
    let text_target = (!secondary && is_text_input_role(node.role)).then(|| ActiveTextTarget {
        window_number: target_window,
        key: node.key,
        label: node.label.clone(),
    });
    let x = node.frame.origin.x + node.frame.size.width / 2.;
    let y = node.frame.origin.y + node.frame.size.height / 2.;
    eprintln!(
        "SELFTEST native pointer label={label} key={:?} window={target_window} secondary={secondary} x={x} y={y}",
        node.key,
    );
    let phases = if secondary {
        [NSEventType::RightMouseDown, NSEventType::RightMouseUp]
    } else {
        [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp]
    };
    for ty in phases {
        if let Some(guard) = focus_guard {
            let phase = match ty {
                NSEventType::LeftMouseDown => "ClickPublished (LeftMouseDown)",
                NSEventType::LeftMouseUp => "ClickPublished (LeftMouseUp)",
                NSEventType::RightMouseDown => "ClickPublished (RightMouseDown)",
                _ => "ClickPublished (RightMouseUp)",
            };
            guard.check_if_armed(phase, app)?;
        }
        let factory = mouse_event(w, ty, x, y, 1)
            .ok_or_else(|| format!("failed to build native mouse event for `{label}`"))?;
        eprintln!(
            "SELFTEST pointer factory type={:?} button={} window={} expected_secondary={secondary}",
            factory.r#type(),
            factory.buttonNumber(),
            factory.windowNumber()
        );
        if secondary {
            use objc2_core_foundation::CGPoint;
            use objc2_core_graphics::{CGEvent, CGEventField, CGEventType, CGMouseButton};
            let point = win_point(w, x, y);
            let primary_height = objc2_app_kit::NSScreen::screens(mtm)
                .firstObject()
                .ok_or_else(|| "missing primary display for secondary click".to_owned())?
                .frame()
                .size
                .height;
            let kind = if ty == NSEventType::RightMouseDown {
                CGEventType::RightMouseDown
            } else {
                CGEventType::RightMouseUp
            };
            let cg = CGEvent::new_mouse_event(
                None,
                kind,
                CGPoint::new(point.x, primary_height - point.y),
                CGMouseButton::Right,
            )
            .ok_or_else(|| format!("failed to construct coherent secondary event for `{label}`"))?;
            CGEvent::set_integer_value_field(Some(&cg), CGEventField::MouseEventClickState, 1);
            let event = NSEvent::eventWithCGEvent(&cg)
                .ok_or_else(|| format!("failed to wrap secondary event for `{label}`"))?;
            assert_eq!(event.r#type(), ty);
            assert_eq!(event.buttonNumber(), 1);
            assert_eq!(event.clickCount(), 1);
            assert_eq!(event.locationInWindow(), point);
            eprintln!(
                "SELFTEST coherent secondary type={:?} button={} window={} point={:?}; real NSView selector, not Rust dispatch",
                event.r#type(),
                event.buttonNumber(),
                event.windowNumber(),
                point
            );
            // As with the existing native scroll helper, a CG-backed
            // event has no NSWindow. Use the actual NSView native entry
            // with verified window coordinates; never the Rust host.
            if ty == NSEventType::RightMouseDown {
                objects.view.rightMouseDown(&event);
            } else {
                objects.view.rightMouseUp(&event);
            }
        } else {
            assert_eq!(factory.r#type(), ty);
            assert_eq!(factory.buttonNumber(), 0);
            app.sendEvent(&factory);
        }
    }
    Ok((target_window, text_target))
}

fn is_window_active_for_selftest(app: &NSApplication, window: &NSWindow) -> bool {
    app.isActive() && window.isKeyWindow() && window.isVisible()
}

fn stop_app_run_loop(app: &NSApplication) {
    app.stop(None);
    if let Some(ev) =
        NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            0.0,
            0,
            None,
            0,
            0,
            0,
        )
    {
        app.postEvent_atStart(&ev, false);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PublishedWaitPhase {
    Pending = 0,
    Claimed = 1,
    TimedOut = 2,
    Abandoned = 3,
}

impl PublishedWaitPhase {
    fn from_raw(raw: u8) -> Self {
        match raw {
            0 => Self::Pending,
            1 => Self::Claimed,
            2 => Self::TimedOut,
            _ => Self::Abandoned,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PublishedStepSignal {
    Executed {
        window_number: isize,
        text_target: Option<ActiveTextTarget>,
    },
    Failed(String),
    WindowClosed,
    NoWindow,
}

#[derive(Debug)]
struct PublishedWaitGate {
    id: u64,
    phase: AtomicU8,
}

static NEXT_PUBLISHED_WAIT_ID: AtomicU64 = AtomicU64::new(1);

impl PublishedWaitGate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            id: NEXT_PUBLISHED_WAIT_ID.fetch_add(1, Ordering::Relaxed),
            phase: AtomicU8::new(PublishedWaitPhase::Pending as u8),
        })
    }

    fn phase(&self) -> PublishedWaitPhase {
        PublishedWaitPhase::from_raw(self.phase.load(Ordering::Acquire))
    }

    fn transition(&self, next: PublishedWaitPhase) -> Result<(), PublishedWaitPhase> {
        self.phase
            .compare_exchange(
                PublishedWaitPhase::Pending as u8,
                next as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map(|_| ())
            .map_err(PublishedWaitPhase::from_raw)
    }

    fn try_claim(&self) -> bool {
        self.transition(PublishedWaitPhase::Claimed).is_ok()
    }

    fn try_timeout(&self) -> Result<(), PublishedWaitPhase> {
        self.transition(PublishedWaitPhase::TimedOut)
    }

    fn try_abandon(&self) -> Result<(), PublishedWaitPhase> {
        self.transition(PublishedWaitPhase::Abandoned)
    }
}

/// How [`run_script_awaiting_published_with_options`] behaves after a step times out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishedTimeoutBehavior {
    /// Expire and discard the timed-out wait on the main queue and immediately stop the app runloop.
    StopRunLoop,
    /// Expire and discard the timed-out wait, keep recording the failure, and continue remaining
    /// cleanup/probe steps in the script (e.g. reactivation + Quit) without dispatching the stale wait.
    ContinueUntilScriptStops,
}

/// Handle returned by [`run_script_awaiting_published_with_timeout`] /
/// [`run_script_awaiting_published_with_options`] so callers observe terminal timeout or abandonment errors cleanly after `App::run` returns.
#[derive(Debug)]
pub struct PublishedScriptHandle {
    thread: Option<std::thread::JoinHandle<Result<(), String>>>,
    failure: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    stop: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl PublishedScriptHandle {
    /// Wait for all scheduled steps to execute and return any recorded timeout,
    /// abandonment, or assertion error. Use while `App::run` is still active;
    /// use [`Self::finish`] after `App::run` exits to cancel pending delayed steps.
    pub fn wait(mut self) -> Result<(), String> {
        if let Some(handle) = self.thread.take() {
            match handle.join() {
                Ok(res) => return res,
                Err(_) => return Err("published selftest script thread panicked".to_owned()),
            }
        }
        match self.failure.lock().ok().and_then(|g| g.clone()) {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// Cancel any pending delayed steps, wait for the script thread to exit,
    /// and return any recorded timeout/abandonment error.
    pub fn finish(self) -> Result<(), String> {
        {
            let (lock, cv) = &*self.stop;
            if let Ok(mut stopped) = lock.lock() {
                *stopped = true;
                cv.notify_all();
            }
        }
        self.wait()
    }

    /// Take the most recent failure recorded by an awaited selftest script, if any.
    pub fn take_published_script_failure() -> Option<String> {
        LAST_PUBLISHED_SCRIPT_FAILURE
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }
}

static LAST_PUBLISHED_SCRIPT_FAILURE: std::sync::Mutex<Option<String>> =
    std::sync::Mutex::new(None);

fn record_published_script_failure(slot: &std::sync::Mutex<Option<String>>, message: &str) {
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(message.to_owned());
    }
    if let Ok(mut global) = LAST_PUBLISHED_SCRIPT_FAILURE.lock() {
        *global = Some(message.to_owned());
    }
}

// Only the explicitly opted-in script can leave one publication step waiting. This is
// selftest state, not a product action queue or a replacement accessibility tree.
struct PublishedStep {
    gate: Arc<PublishedWaitGate>,
    window: isize,
    action: Action,
    click_key: Option<crate::AccessibilityKey>,
    focus_guard: Option<ActiveWindowGuard>,
    complete: std::sync::mpsc::Sender<PublishedStepSignal>,
}
thread_local! {
    static PUBLISHED_STEP: std::cell::RefCell<Option<PublishedStep>> = const { std::cell::RefCell::new(None) };
}
type AwaitPublishedStepPayload = (
    Arc<PublishedWaitGate>,
    Action,
    Option<crate::AccessibilityKey>,
    Option<isize>,
    Option<ActiveWindowGuard>,
    std::sync::mpsc::Sender<PublishedStepSignal>,
);
extern "C" fn await_published_step(ctx: *mut c_void) {
    crate::ffi_boundary("selftest::await_published_step", || {
        // SAFETY: the opted-in script allocates one tuple for this main-queue call.
        let (gate, action, click_key, expected_window, focus_guard, complete) =
            *unsafe { Box::from_raw(ctx.cast::<AwaitPublishedStepPayload>()) };
        await_published_step_inner(
            gate,
            action,
            click_key,
            expected_window,
            focus_guard,
            complete,
        );
    });
}

extern "C" fn expire_published_step(ctx: *mut c_void) {
    crate::ffi_boundary("selftest::expire_published_step", || {
        // SAFETY: one boxed tuple allocated on timeout expiry for main-queue cleanup.
        let (gate, label, stop_loop) =
            *unsafe { Box::from_raw(ctx.cast::<(Arc<PublishedWaitGate>, &'static str, bool)>()) };
        objc2::rc::autoreleasepool(|_| {
            let app =
                NSApplication::sharedApplication(MainThreadMarker::new().expect("main queue"));
            let removed = PUBLISHED_STEP.with(|pending| {
                let mut slot = pending.borrow_mut();
                if slot.as_ref().is_some_and(|step| step.gate.id == gate.id) {
                    slot.take()
                } else {
                    None
                }
            });
            let (win_num, win_key, win_vis, matches) = if let Some(step) = &removed {
                let win = app
                    .windows()
                    .iter()
                    .find(|w| w.windowNumber() == step.window);
                let (key, vis) = win
                    .as_ref()
                    .map_or((false, false), |w| (w.isKeyWindow(), w.isVisible()));
                let matches = win
                    .and_then(|w| w.contentView())
                    .and_then(|v| {
                        v.downcast_ref::<crate::view::TekesView>().map(|tv| {
                            use objc2::DefinedClass;
                            tv.ivars().shared.upgrade().map_or(0, |s| {
                                s.accessibility_nodes
                                    .borrow()
                                    .iter()
                                    .filter(|n| n.label == label)
                                    .count()
                            })
                        })
                    })
                    .unwrap_or(0);
                (step.window, key, vis, matches)
            } else {
                (0, false, false, 0)
            };
            eprintln!(
                "SELFTEST CLICK_PUBLISHED_TIMEOUT id={} label={label} window={win_num} app_active={} window_key={win_key} window_visible={win_vis} published_matches={matches} terminal={:?}",
                gate.id,
                app.isActive(),
                gate.phase(),
            );
            if stop_loop {
                stop_app_run_loop(&app);
            }
        });
    });
}

fn await_published_step_inner(
    gate: Arc<PublishedWaitGate>,
    action: Action,
    click_key: Option<crate::AccessibilityKey>,
    expected_window: Option<isize>,
    focus_guard: Option<ActiveWindowGuard>,
    complete: std::sync::mpsc::Sender<PublishedStepSignal>,
) {
    use objc2::DefinedClass;
    let phase = gate.phase();
    if phase != PublishedWaitPhase::Pending {
        eprintln!(
            "SELFTEST PUBLISHED_STEP_EXPIRED_BEFORE_ARM id={} phase={phase:?}",
            gate.id
        );
        return;
    }
    match &action {
        Action::AXPressKey { key } => eprintln!("SELFTEST AX_WAIT key={key:?}"),
        Action::ExpectText { .. } => eprintln!("SELFTEST TEXT_GEOMETRY_WAIT"),
        Action::Click { .. } => {
            assert!(
                click_key.is_some(),
                "published click must name its original key"
            );
            eprintln!("SELFTEST CLICK_WAIT key={click_key:?}");
        }
        Action::ClickPublished { label, .. } => {
            eprintln!("SELFTEST CLICK_PUBLISHED_WAIT id={} label={label}", gate.id);
        }
        Action::ExpectPublishedLabel { label, present } => {
            eprintln!(
                "SELFTEST EXPECT_LABEL_WAIT id={} label={label} present={present}",
                gate.id
            );
        }
        _ => unreachable!(
            "only native AX, ClickPublished, ExpectPublishedLabel or text-query steps use the publication gate"
        ),
    }
    let app = NSApplication::sharedApplication(MainThreadMarker::new().expect("main queue"));
    let target_window_number = if let Some(guard) = &focus_guard {
        let step_name = match &action {
            Action::ClickPublished { label, .. } => format!("ClickPublished({label})"),
            Action::ExpectPublishedLabel { label, .. } => {
                format!("ExpectPublishedLabel({label})")
            }
            other => format!("{other:?}"),
        };
        match guard.validate_or_arm(&step_name, &app, expected_window) {
            Ok(lease) => lease.window_number,
            Err(err) => {
                let _ = gate.try_abandon();
                eprintln!(
                    "SELFTEST {} {err}",
                    if is_active_window_interrupted_error(&err) {
                        "ACTIVE_WINDOW_INTERRUPTED"
                    } else {
                        "POINTER_INTERRUPTED"
                    }
                );
                eprintln!("SELFTEST STEP_FAILED {err}");
                let _ = complete.send(PublishedStepSignal::Failed(err));
                return;
            }
        }
    } else {
        let Some(window) = active_selftest_window(&app) else {
            let _ = gate.try_abandon();
            eprintln!("SELFTEST PUBLISHED_STEP_NO_WINDOW id={}", gate.id);
            let _ = complete.send(PublishedStepSignal::NoWindow);
            return;
        };
        window.windowNumber()
    };
    let shared = find_shared_for_window(target_window_number).or_else(|| {
        let window = find_window_by_number(&app, target_window_number)?;
        let content = window.contentView()?;
        let view = content.downcast_ref::<crate::view::TekesView>()?;
        view.ivars().shared.upgrade()
    });
    if shared.is_none() {
        let _ = gate.try_abandon();
        if focus_guard.is_some() {
            let err = format!(
                "{ACTIVE_WINDOW_INTERRUPTED_CODE}: target window {target_window_number} shared state unavailable"
            );
            eprintln!(
                "SELFTEST {} {err}",
                if is_active_window_interrupted_error(&err) {
                    "ACTIVE_WINDOW_INTERRUPTED"
                } else {
                    "POINTER_INTERRUPTED"
                }
            );
            eprintln!("SELFTEST STEP_FAILED {err}");
            let _ = complete.send(PublishedStepSignal::Failed(err));
        } else {
            eprintln!(
                "SELFTEST PUBLISHED_STEP_NO_WINDOW id={} window={target_window_number}",
                gate.id
            );
            let _ = complete.send(PublishedStepSignal::NoWindow);
        }
        return;
    }
    PUBLISHED_STEP.with(|pending| {
        let mut pending = pending.borrow_mut();
        if let Some(prev) = pending.as_ref()
            && prev.gate.phase() != PublishedWaitPhase::Pending
        {
            pending.take();
        }
        assert!(pending.is_none(), "two selftest publication steps overlap");
        *pending = Some(PublishedStep {
            gate,
            window: target_window_number,
            action,
            click_key,
            focus_guard,
            complete,
        });
    });
    let gate_id = PUBLISHED_STEP.with(|p| p.borrow().as_ref().map(|s| s.gate.id));
    if let Some(shared) = shared {
        run_published_step(&shared);
        let still_waiting_label = PUBLISHED_STEP.with(|p| {
            p.borrow().as_ref().is_some_and(|s| {
                Some(s.gate.id) == gate_id
                    && matches!(s.action, Action::ExpectPublishedLabel { .. })
            })
        });
        if still_waiting_label {
            shared.request_redraw();
        }
    }
}
// Run after the real handler is restored and its queued events finish. Looking
// up the element and calling its original selector cannot then straddle another
// Host animation/layout callback. No borrow survives the native selector.
pub(crate) fn run_published_step(shared: &crate::shared::Shared) {
    let Some(objects) = shared.objects() else {
        return;
    };
    PUBLISHED_STEP.with(|pending| {
        let mut slot = pending.borrow_mut();
        if let Some(step) = slot.as_ref()
            && step.gate.phase() != PublishedWaitPhase::Pending
        {
            let stale = slot.take().unwrap();
            eprintln!(
                "SELFTEST PUBLISHED_STEP_DISCARDED_AFTER_TIMEOUT id={} window={} phase={:?}",
                stale.gate.id,
                stale.window,
                stale.gate.phase()
            );
        }
    });
    if shared.closed.get() {
        let closed_step = PUBLISHED_STEP.with(|pending| {
            let mut slot = pending.borrow_mut();
            if slot
                .as_ref()
                .is_some_and(|step| step.window == objects.window.windowNumber())
                && slot
                    .as_ref()
                    .is_some_and(|step| step.gate.try_abandon().is_ok())
            {
                slot.take()
            } else {
                None
            }
        });
        if let Some(step) = closed_step {
            if step.focus_guard.is_some() {
                let err = format!(
                    "{ACTIVE_WINDOW_INTERRUPTED_CODE}: target window {} closed while awaiting {:?}",
                    step.window, step.action
                );
                eprintln!(
                    "SELFTEST {} {err}",
                    if is_active_window_interrupted_error(&err) {
                        "ACTIVE_WINDOW_INTERRUPTED"
                    } else {
                        "POINTER_INTERRUPTED"
                    }
                );
                eprintln!("SELFTEST STEP_FAILED {err}");
                let _ = step.complete.send(PublishedStepSignal::Failed(err));
            } else {
                eprintln!(
                    "SELFTEST PUBLISHED_STEP_WINDOW_CLOSED id={} window={}",
                    step.gate.id, step.window
                );
                let _ = step.complete.send(PublishedStepSignal::WindowClosed);
            }
        }
        return;
    }
    let mtm = shared.mtm;
    let app = NSApplication::sharedApplication(mtm);
    let interrupted = PUBLISHED_STEP.with(|pending| {
        let mut slot = pending.borrow_mut();
        let Some(step) = slot.as_ref() else {
            return None;
        };
        if step.gate.phase() != PublishedWaitPhase::Pending {
            return None;
        }
        let Some(guard) = &step.focus_guard else {
            return None;
        };
        let step_name = match &step.action {
            Action::ClickPublished { label, .. } => format!("ClickPublished({label})"),
            Action::ExpectPublishedLabel { label, .. } => {
                format!("ExpectPublishedLabel({label})")
            }
            other => format!("{other:?}"),
        };
        let err = guard.check_if_armed(&step_name, &app).err()?;
        if !step.gate.try_claim() {
            return None;
        }
        let step = slot.take()?;
        Some((step, err))
    });
    if let Some((step, err)) = interrupted {
        eprintln!(
            "SELFTEST {} {err}",
            if is_active_window_interrupted_error(&err) {
                "ACTIVE_WINDOW_INTERRUPTED"
            } else {
                "POINTER_INTERRUPTED"
            }
        );
        eprintln!("SELFTEST STEP_FAILED {err}");
        let _ = step.complete.send(PublishedStepSignal::Failed(err));
        return;
    }
    enum ReadyDispatch {
        ClickPublished {
            step: PublishedStep,
            key: crate::AccessibilityKey,
        },
        Other(PublishedStep),
    }
    let ready = PUBLISHED_STEP.with(|pending| {
        let mut slot = pending.borrow_mut();
        let matched_key = slot.as_ref().and_then(|step| {
            let is_expect_label = matches!(step.action, Action::ExpectPublishedLabel { .. });
            let window_matches = step.window == objects.window.windowNumber()
                || (step.focus_guard.is_none()
                    && is_expect_label
                    && is_window_active_for_selftest(&app, &objects.window));
            if !window_matches || step.gate.phase() != PublishedWaitPhase::Pending {
                return None;
            }
            match &step.action {
                Action::AXPressKey { key } => shared
                    .accessibility_nodes
                    .borrow()
                    .iter()
                    .any(|node| node.key == *key)
                    .then_some(None),
                Action::Click { .. } => shared
                    .accessibility_nodes
                    .borrow()
                    .iter()
                    .any(|node| {
                        Some(node.key) == step.click_key
                            && node.frame.size.width > 0.
                            && node.frame.size.height > 0.
                    })
                    .then_some(None),
                Action::ClickPublished { label, .. } => {
                    if !is_window_active_for_selftest(&app, &objects.window) {
                        return None;
                    }
                    find_unique_published_label(shared, label).map(|node| Some(node.key))
                }
                Action::ExpectPublishedLabel { label, present } => {
                    if !is_window_active_for_selftest(&app, &objects.window) {
                        return None;
                    }
                    let nodes = shared.accessibility_nodes.borrow();
                    if nodes.is_empty() {
                        return None;
                    }
                    let ready = if *present {
                        drop(nodes);
                        find_unique_published_label(shared, label).is_some()
                    } else {
                        !nodes.iter().any(|node| node.label == *label)
                    };
                    ready.then_some(None)
                }
                // This observes the actual Window state. Keep the original
                // text/marked/firstRect assertions in run_step unchanged;
                // a wrong text value must still fail there immediately.
                Action::ExpectText { .. } => shared
                    .text_input
                    .borrow()
                    .as_ref()
                    .is_some_and(|state| {
                        state.caret_origin.x.is_finite()
                            && state.caret_origin.y.is_finite()
                            && state.caret_size.height.is_finite()
                            && state.caret_size.height > 0.
                    })
                    .then_some(None),
                _ => unreachable!(),
            }
        });
        let matched_key = matched_key?;
        let step = slot.take()?;
        if !step.gate.try_claim() {
            eprintln!(
                "SELFTEST PUBLISHED_STEP_DISCARDED_AFTER_TIMEOUT id={} window={} phase={:?}",
                step.gate.id,
                step.window,
                step.gate.phase()
            );
            return None;
        }
        Some(match matched_key {
            Some(key) => ReadyDispatch::ClickPublished { step, key },
            None => ReadyDispatch::Other(step),
        })
    });
    if let Some(ready) = ready {
        match ready {
            ReadyDispatch::ClickPublished { step, key } => {
                let Action::ClickPublished { label, secondary } = &step.action else {
                    unreachable!();
                };
                eprintln!(
                    "SELFTEST CLICK_PUBLISHED_READY id={} window={} key={key:?} label={label}",
                    step.gate.id, step.window
                );
                eprintln!("selftest: {:?}", step.action);
                match dispatch_published_click_in_window(
                    &app,
                    &objects.window,
                    shared,
                    label,
                    Some(key),
                    *secondary,
                    step.focus_guard.as_ref(),
                    mtm,
                ) {
                    Ok((window_number, text_target)) => {
                        let _ = step.complete.send(PublishedStepSignal::Executed {
                            window_number,
                            text_target,
                        });
                    }
                    Err(err) => {
                        let interrupted = is_input_interrupted_error(&err);
                        if interrupted {
                            eprintln!(
                                "SELFTEST {} {err}",
                                if is_active_window_interrupted_error(&err) {
                                    "ACTIVE_WINDOW_INTERRUPTED"
                                } else {
                                    "POINTER_INTERRUPTED"
                                }
                            );
                        }
                        eprintln!("SELFTEST STEP_FAILED {err}");
                        if !interrupted {
                            stop_app_run_loop(&app);
                        }
                        let _ = step.complete.send(PublishedStepSignal::Failed(err));
                    }
                }
            }
            ReadyDispatch::Other(step) => {
                match &step.action {
                    Action::AXPressKey { key } => eprintln!("SELFTEST AX_PUBLISHED key={key:?}"),
                    Action::ExpectPublishedLabel { label, present } => {
                        eprintln!(
                            "SELFTEST EXPECT_LABEL_PUBLISHED label={label} present={present}"
                        );
                    }
                    Action::ExpectText { .. } => eprintln!("SELFTEST TEXT_GEOMETRY_PUBLISHED"),
                    Action::Click { .. } => {
                        eprintln!("SELFTEST CLICK_PUBLISHED key={:?}", step.click_key)
                    }
                    _ => unreachable!(),
                }
                let win_num = objects.window.windowNumber();
                run_step(Box::into_raw(Box::new(step.action)).cast::<c_void>());
                let _ = step.complete.send(PublishedStepSignal::Executed {
                    window_number: win_num,
                    text_target: None,
                });
            }
        }
    }
}

struct CheckedStepPayload {
    gate: Arc<PublishedWaitGate>,
    step_desc: String,
    target_window: Option<isize>,
    expected_text_target: Option<ActiveTextTarget>,
    focus_guard: Option<ActiveWindowGuard>,
    action: Action,
    complete: std::sync::mpsc::Sender<Result<(), String>>,
}

extern "C" fn expire_checked_step(ctx: *mut c_void) {
    crate::ffi_boundary("selftest::expire_checked_step", || {
        // SAFETY: one boxed tuple allocated on checked-step timeout for main-queue teardown.
        let (gate, step_desc, stop_loop) =
            *unsafe { Box::from_raw(ctx.cast::<(Arc<PublishedWaitGate>, String, bool)>()) };
        objc2::rc::autoreleasepool(|_| {
            let app =
                NSApplication::sharedApplication(MainThreadMarker::new().expect("main queue"));
            eprintln!(
                "SELFTEST CHECKED_STEP_TIMEOUT id={} step={} app_active={} stop_loop={} terminal={:?}",
                gate.id,
                step_desc,
                app.isActive(),
                stop_loop,
                gate.phase(),
            );
            if stop_loop {
                stop_app_run_loop(&app);
            }
        });
    });
}

extern "C" fn run_checked_step(ctx: *mut c_void) {
    crate::ffi_boundary("selftest::run_checked_step", || {
        // SAFETY: one boxed CheckedStepPayload allocated in run_script_awaiting_published_with_options.
        let payload = *unsafe { Box::from_raw(ctx.cast::<CheckedStepPayload>()) };
        objc2::rc::autoreleasepool(|_| {
            if !payload.gate.try_claim() {
                eprintln!(
                    "SELFTEST CHECKED_STEP_SKIPPED_AFTER_TIMEOUT id={} phase={:?} step={}",
                    payload.gate.id,
                    payload.gate.phase(),
                    payload.step_desc
                );
                return;
            }
            let mtm = MainThreadMarker::new().expect("main queue");
            let app = NSApplication::sharedApplication(mtm);
            if matches!(payload.action, Action::Quit) {
                eprintln!("selftest: {:?}", payload.action);
                let _ = payload.complete.send(Ok(()));
                app.terminate(None);
                return;
            }
            match run_step_checked_inner(
                payload.action,
                payload.target_window,
                payload.expected_text_target.as_ref(),
                payload.focus_guard.as_ref(),
            ) {
                Ok(()) => {
                    let _ = payload.complete.send(Ok(()));
                }
                Err(err) => {
                    let interrupted = is_input_interrupted_error(&err);
                    if interrupted {
                        eprintln!(
                            "SELFTEST {} {err}",
                            if is_active_window_interrupted_error(&err) {
                                "ACTIVE_WINDOW_INTERRUPTED"
                            } else {
                                "POINTER_INTERRUPTED"
                            }
                        );
                    }
                    eprintln!("SELFTEST STEP_FAILED {err}");
                    if !interrupted {
                        stop_app_run_loop(&app);
                    }
                    let _ = payload.complete.send(Err(err));
                }
            }
        });
    });
}

fn resolve_target_view_for_text(
    app: &NSApplication,
    expected_window: Option<isize>,
    expected_text_target: Option<&ActiveTextTarget>,
) -> Option<(objc2::rc::Retained<NSWindow>, TextInputTargetSnapshot)> {
    let target_win_num = expected_text_target
        .map(|t| t.window_number)
        .or(expected_window);
    let win = match target_win_num {
        Some(num) => find_window_by_number(app, num),
        None => active_selftest_window(app),
    };
    let snap = snapshot_text_input_target(app, win.as_deref(), expected_text_target);
    win.map(|w| (w, snap))
}

fn with_checked_text_view<R>(
    app: &NSApplication,
    step_name: &str,
    expected_window: Option<isize>,
    expected_text_target: Option<&ActiveTextTarget>,
    extra_expectation: &str,
    f: impl FnOnce(&NSWindow, &crate::view::TekesView) -> Result<R, String>,
) -> Result<R, String> {
    let target_win_num = expected_text_target
        .map(|t| t.window_number)
        .or(expected_window);
    let win = match resolve_target_view_for_text(app, expected_window, expected_text_target) {
        Some((w, snap)) => {
            validate_text_input_target(step_name, expected_text_target, target_win_num, &snap)
                .map_err(|e| format!("{e}{extra_expectation}"))?;
            w
        }
        None => {
            let snap = snapshot_text_input_target(app, None, expected_text_target);
            validate_text_input_target(step_name, expected_text_target, target_win_num, &snap)
                .map_err(|e| format!("{e}{extra_expectation}"))?;
            unreachable!("snapshot without window must always fail validation")
        }
    };
    let content = win
        .contentView()
        .ok_or_else(|| format!("{step_name}: missing target window contentView"))?;
    let view = content
        .downcast_ref::<crate::view::TekesView>()
        .ok_or_else(|| format!("{step_name}: target contentView is not TekesView"))?;
    f(&win, view)
}

fn run_step_checked_inner(
    action: Action,
    expected_window: Option<isize>,
    expected_text_target: Option<&ActiveTextTarget>,
    focus_guard: Option<&ActiveWindowGuard>,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().expect("main queue");
    let app = NSApplication::sharedApplication(mtm);
    let step_desc = format!("{action:?}");
    let active_lease = if let Some(guard) = focus_guard {
        if guard.current_lease().is_some() {
            Some(guard.validate_or_arm(&step_desc, &app, None)?)
        } else if step_arms_active_window_guard(&action) {
            Some(guard.validate_or_arm(&step_desc, &app, expected_window)?)
        } else {
            None
        }
    } else {
        None
    };
    if let (Some(guard), Some(lease)) = (focus_guard, active_lease) {
        match action {
            Action::MouseMove { .. } | Action::MouseExit => {
                return guard.dispatch_hover(action, lease);
            }
            Action::Click { .. } | Action::Resize { .. } | Action::ScrollWheel { .. } => {
                guard.end_hover()
            }
            _ => {}
        }
    }
    let effective_window = active_lease.map(|l| l.window_number).or(expected_window);
    if matches!(
        action,
        Action::ExpectLifecycle { .. }
            | Action::TypeAscii(_)
            | Action::Text(_)
            | Action::TextRange { .. }
            | Action::Preedit(_)
            | Action::PreeditRange { .. }
            | Action::Unmark
            | Action::TextCommand(_)
            | Action::ExpectTextState { .. }
            | Action::ExpectTextRect { .. }
            | Action::ExpectText { .. }
            | Action::ExpectNoText
    ) {
        eprintln!("selftest: {action:?}");
    }
    if let (Some(guard), Some(lease)) = (focus_guard, active_lease)
        && run_guarded_key_action(&app, &action, guard, lease)?
    {
        return Ok(());
    }
    match action {
        Action::ExpectLifecycle {
            label,
            primary_visible,
            primary_dormant,
            visible_windows,
            close_menu_title,
            close_menu_enabled,
            new_window_enabled,
            redraws_delta_zero_since,
        } => validate_expect_lifecycle(
            &app,
            mtm,
            label,
            primary_visible,
            primary_dormant,
            visible_windows,
            close_menu_title,
            close_menu_enabled,
            new_window_enabled,
            redraws_delta_zero_since,
        ),
        Action::TypeAscii(text) => with_checked_text_view(
            &app,
            "TypeAscii",
            effective_window,
            expected_text_target,
            &format!("; pending_text={text:?}"),
            |w, _| {
                for c in text.chars() {
                    if let Some(guard) = focus_guard {
                        guard.check_if_armed("TypeAscii", &app)?;
                    }
                    let string = NSString::from_str(&c.to_string());
                    if let Some(e) = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                        NSEventType::KeyDown,
                        NSPoint::ZERO,
                        NSEventModifierFlags::empty(),
                        0.0,
                        w.windowNumber(),
                        None,
                        &string,
                        &string,
                        false,
                        0,
                    ) {
                        app.sendEvent(&e);
                    }
                }
                eprintln!(
                    "SELFTEST TEXT_DISPATCHED step=TypeAscii window={} len={}",
                    w.windowNumber(),
                    text.len()
                );
                Ok(())
            },
        ),
        Action::Text(text) => {
            use objc2_app_kit::NSTextInputClient;
            use objc2_foundation::NSRange;
            with_checked_text_view(
                &app,
                "Text",
                effective_window,
                expected_text_target,
                &format!("; pending_text={text:?}"),
                |w, view| {
                    unsafe {
                        view.insertText_replacementRange(
                            &NSString::from_str(&text),
                            NSRange::new(isize::MAX as usize, 0),
                        );
                    }
                    eprintln!(
                        "SELFTEST TEXT_DISPATCHED step=Text window={} len={}",
                        w.windowNumber(),
                        text.len()
                    );
                    Ok(())
                },
            )
        }
        Action::TextRange { text, replacement } => {
            use objc2_app_kit::NSTextInputClient;
            use objc2_foundation::NSRange;
            with_checked_text_view(
                &app,
                "TextRange",
                effective_window,
                expected_text_target,
                &format!("; pending_text={text:?} replacement={replacement:?}"),
                |w, view| {
                    let range = replacement.map_or(NSRange::new(isize::MAX as usize, 0), |r| {
                        NSRange::new(r.start, r.end.saturating_sub(r.start))
                    });
                    unsafe {
                        view.insertText_replacementRange(&NSString::from_str(&text), range);
                    }
                    eprintln!(
                        "SELFTEST TEXT_DISPATCHED step=TextRange window={} len={}",
                        w.windowNumber(),
                        text.len()
                    );
                    Ok(())
                },
            )
        }
        Action::Preedit(text) => {
            use objc2_app_kit::NSTextInputClient;
            use objc2_foundation::NSRange;
            with_checked_text_view(
                &app,
                "Preedit",
                effective_window,
                expected_text_target,
                &format!("; pending_preedit={text:?}"),
                |w, view| {
                    unsafe {
                        view.setMarkedText_selectedRange_replacementRange(
                            &NSString::from_str(&text),
                            NSRange::new(text.encode_utf16().count(), 0),
                            NSRange::new(isize::MAX as usize, 0),
                        );
                    }
                    eprintln!(
                        "SELFTEST TEXT_DISPATCHED step=Preedit window={} len={}",
                        w.windowNumber(),
                        text.len()
                    );
                    Ok(())
                },
            )
        }
        Action::PreeditRange {
            text,
            selection,
            replacement,
        } => {
            use objc2_app_kit::NSTextInputClient;
            use objc2_foundation::NSRange;
            with_checked_text_view(
                &app,
                "PreeditRange",
                effective_window,
                expected_text_target,
                &format!("; pending_preedit={text:?} selection={selection:?}"),
                |w, view| {
                    let range = replacement.map_or(NSRange::new(isize::MAX as usize, 0), |r| {
                        NSRange::new(r.start, r.end.saturating_sub(r.start))
                    });
                    unsafe {
                        view.setMarkedText_selectedRange_replacementRange(
                            &NSString::from_str(&text),
                            NSRange::new(
                                selection.start,
                                selection.end.saturating_sub(selection.start),
                            ),
                            range,
                        );
                    }
                    eprintln!(
                        "SELFTEST TEXT_DISPATCHED step=PreeditRange window={} len={}",
                        w.windowNumber(),
                        text.len()
                    );
                    Ok(())
                },
            )
        }
        Action::Unmark => {
            use objc2_app_kit::NSTextInputClient;
            with_checked_text_view(
                &app,
                "Unmark",
                effective_window,
                expected_text_target,
                "",
                |w, view| {
                    view.unmarkText();
                    eprintln!(
                        "SELFTEST TEXT_DISPATCHED step=Unmark window={}",
                        w.windowNumber()
                    );
                    Ok(())
                },
            )
        }
        Action::TextCommand(command) => {
            use objc2_app_kit::NSTextInputClient;
            with_checked_text_view(
                &app,
                "TextCommand",
                effective_window,
                expected_text_target,
                &format!("; command={command:?}"),
                |w, view| {
                    let cstr = std::ffi::CString::new(command)
                        .map_err(|_| format!("TextCommand contains interior NUL: {command:?}"))?;
                    unsafe {
                        view.doCommandBySelector(objc2::runtime::Sel::register(cstr.as_c_str()));
                    }
                    eprintln!(
                        "SELFTEST TEXT_DISPATCHED step=TextCommand window={} command={command}",
                        w.windowNumber()
                    );
                    Ok(())
                },
            )
        }
        Action::ExpectTextState {
            text,
            selection,
            marked,
            query,
            actual,
        } => with_checked_text_view(
            &app,
            "ExpectTextState",
            effective_window,
            expected_text_target,
            &format!(
                "; expected_text={text:?} expected_selection={selection:?} expected_marked={marked:?}"
            ),
            |_, view| {
                validate_expected_text_state(view, &text, &selection, &marked, &query, &actual)
            },
        ),
        Action::ExpectTextRect {
            range,
            actual,
            nonzero_width,
        } => with_checked_text_view(
            &app,
            "ExpectTextRect",
            effective_window,
            expected_text_target,
            &format!(
                "; expected_range={range:?} expected_actual={actual:?} nonzero_width={nonzero_width}"
            ),
            |_, view| validate_expected_text_rect(view, &range, &actual, nonzero_width),
        ),
        Action::ExpectText { text, marked } => {
            use objc2_app_kit::NSTextInputClient;
            use objc2_foundation::NSRange;
            with_checked_text_view(
                &app,
                "ExpectText",
                effective_window,
                expected_text_target,
                &format!("; expected_text={text:?} expected_marked={marked}"),
                |_, view| {
                    let result = unsafe {
                        view.attributedSubstringForProposedRange_actualRange(
                            NSRange::new(0, usize::MAX),
                            std::ptr::null_mut(),
                        )
                    }
                    .map(|s| s.string().to_string());
                    let has_marked = view.hasMarkedText();
                    if result.as_deref() != Some(text.as_str()) || has_marked != marked {
                        return Err(format!(
                            "ExpectText mismatch: expected text={text:?} marked={marked}, actual text={result:?} marked={has_marked}"
                        ));
                    }
                    let selected = view.selectedRange();
                    let rect = unsafe {
                        view.firstRectForCharacterRange_actualRange(selected, std::ptr::null_mut())
                    };
                    if !(rect.origin.x.is_finite()
                        && rect.origin.y.is_finite()
                        && rect.size.height > 0.0)
                    {
                        return Err(format!(
                            "ExpectText invalid candidate rect for selection {}: {rect:?}",
                            format_ns_range(selected)
                        ));
                    }
                    eprintln!(
                        "SELFTEST PASS text query, selection {selected:?}, candidate rect {rect:?}"
                    );
                    Ok(())
                },
            )
        }
        Action::ExpectNoText => {
            let win_num = expected_text_target
                .map(|t| t.window_number)
                .or(effective_window);
            let w = match win_num {
                Some(num) => find_window_by_number(&app, num),
                None => active_selftest_window(&app),
            }
            .ok_or_else(|| "ExpectNoText: target window missing".to_owned())?;
            let content = w
                .contentView()
                .ok_or_else(|| "ExpectNoText: missing contentView".to_owned())?;
            let view = content
                .downcast_ref::<crate::view::TekesView>()
                .ok_or_else(|| "ExpectNoText: contentView is not TekesView".to_owned())?;
            validate_expect_no_text(view)
        }
        Action::WindowLight | Action::WindowDark(_) => {
            let window = match effective_window {
                Some(id) => find_window_by_number(&app, id),
                None => active_selftest_window(&app),
            }
            .ok_or_else(|| format!("{THEME_MISMATCH}: no window for {action:?}"))?;
            apply_window_theme(&window, &action)
        }
        other => {
            run_step_inner(other);
            Ok(())
        }
    }
}
/// Like [`run_script`], except `Action::ClickPublished` awaits active-window unique visible
/// accessibility publication of `label` (bounded by a 15s deadline) before clicking, and every
/// scripted input/assertion step runs checked on the main thread, reporting any focus loss,
/// assertion mismatch, timeout, or window closure in [`PublishedScriptHandle`] and stopping the
/// runloop cleanly without panics or `SIGABRT`.
pub fn run_script_awaiting_published(steps: Vec<(u64, Action)>) {
    let _ = run_script_awaiting_published_with_timeout(steps, Duration::from_secs(15));
}

/// Like [`run_script_awaiting_published`] with an explicit wait timeout and a handle reporting
/// whether all published steps executed cleanly or hit a terminal timeout / focus loss / mismatch.
pub fn run_script_awaiting_published_with_timeout(
    steps: Vec<(u64, Action)>,
    timeout: Duration,
) -> PublishedScriptHandle {
    run_script_awaiting_published_with_options(
        steps,
        timeout,
        PublishedTimeoutBehavior::StopRunLoop,
    )
}

/// Like [`run_script_awaiting_published_with_timeout`] with selectable post-timeout behavior.
pub fn run_script_awaiting_published_with_options(
    steps: Vec<(u64, Action)>,
    timeout: Duration,
    on_timeout: PublishedTimeoutBehavior,
) -> PublishedScriptHandle {
    run_script_awaiting_published_inner(steps, timeout, on_timeout, None, false)
}

/// Like [`run_script_awaiting_published_with_options`] with a reusable opt-in
/// [`ActiveWindowGuard`]. Pass clones of the same guard across multiple calls
/// to preserve one uninterrupted active-window lease (detecting sustained blur,
/// transient blur-and-return, key-window switch, or window close/dormancy)
/// across guarded steps. MouseMove and MouseExit also track intervening pointer
/// events until another scripted pointer action or resize. Captures use the
/// leased window and validate both ends of the capture. On focus loss, returns
/// [`ACTIVE_WINDOW_INTERRUPTED_CODE`], sends no further events, never retries,
/// and leaves the AppKit runloop alive for caller diagnostics and clean exit.
pub fn run_script_awaiting_published_with_guard(
    steps: Vec<(u64, Action)>,
    timeout: Duration,
    on_timeout: PublishedTimeoutBehavior,
    guard: ActiveWindowGuard,
) -> PublishedScriptHandle {
    run_script_awaiting_published_inner(steps, timeout, on_timeout, Some(guard), false)
}

fn published_label_timeout(label: &str, timeout: Duration) -> String {
    format!(
        "timed out after {timeout:?} waiting for active-window published accessibility node `{label}`"
    )
}

/// Run a single-window scenario, stopping its event loop on failure so the
/// coordinator can collect the error via PublishedScriptHandle::finish.
/// Use separate guards instead for intentional window/lifecycle transitions.
pub fn run_single_window_script(
    steps: Vec<(u64, Action)>,
    timeout: Duration,
) -> PublishedScriptHandle {
    run_script_awaiting_published_inner(
        steps,
        timeout,
        PublishedTimeoutBehavior::StopRunLoop,
        Some(ActiveWindowGuard::new()),
        true,
    )
}

fn run_script_awaiting_published_inner(
    steps: Vec<(u64, Action)>,
    timeout: Duration,
    on_timeout: PublishedTimeoutBehavior,
    focus_guard: Option<ActiveWindowGuard>,
    stop_on_failure: bool,
) -> PublishedScriptHandle {
    if let Ok(mut global) = LAST_PUBLISHED_SCRIPT_FAILURE.lock() {
        *global = None;
    }
    let failure = std::sync::Arc::new(std::sync::Mutex::new(None));
    let failure_bg = std::sync::Arc::clone(&failure);
    let stop = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let stop_bg = std::sync::Arc::clone(&stop);
    let thread = std::thread::spawn(move || {
        let mut last = 0u64;
        let mut capture_elapsed = Duration::ZERO;
        let mut recorded_err: Option<String> = None;
        let mut target_window: Option<isize> = None;
        let mut active_text_target: Option<ActiveTextTarget> = None;
        for (t, action) in steps {
            let delay =
                Duration::from_millis(t.saturating_sub(last)).saturating_sub(capture_elapsed);
            if !delay.is_zero() {
                let (lock, cv) = &*stop_bg;
                if let Ok(guard) = lock.lock() {
                    let guard = cv
                        .wait_timeout_while(guard, delay, |stopped| !*stopped)
                        .map(|(g, _)| g)
                        .unwrap_or_else(|e| e.into_inner().0);
                    if *guard {
                        break;
                    }
                }
            }
            last = t;
            capture_elapsed = Duration::ZERO;
            if let Action::Capture { path } = action {
                let started = std::time::Instant::now();
                let result = match &focus_guard {
                    Some(guard) if guard.current_lease().is_some() => guard.capture(&path),
                    _ => capture_script_window(&path),
                };
                if let Err(err) = result {
                    eprintln!("SELFTEST STEP_FAILED {err}");
                    record_published_script_failure(&failure_bg, &err);
                    recorded_err = Some(err);
                    break;
                }
                capture_elapsed = started.elapsed();
                continue;
            }
            let published_label = match &action {
                Action::ClickPublished { label, .. }
                | Action::ExpectPublishedLabel { label, .. } => Some(*label),
                _ => None,
            };
            let is_expect_label = matches!(action, Action::ExpectPublishedLabel { .. });
            if let Some(label) = published_label {
                let gate = PublishedWaitGate::new();
                let (complete, completed) = std::sync::mpsc::channel::<PublishedStepSignal>();
                let ctx = Box::into_raw(Box::new((
                    Arc::clone(&gate),
                    action.clone(),
                    None::<crate::AccessibilityKey>,
                    target_window,
                    focus_guard.clone(),
                    complete,
                )))
                .cast::<c_void>();
                // SAFETY: the main callback consumes this exact boxed tuple.
                unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, await_published_step) };
                match completed.recv_timeout(timeout) {
                    Ok(PublishedStepSignal::Executed {
                        window_number,
                        text_target,
                    }) => {
                        target_window = Some(window_number);
                        if !is_expect_label {
                            active_text_target = text_target;
                        }
                    }
                    Ok(PublishedStepSignal::Failed(msg)) => {
                        record_published_script_failure(&failure_bg, &msg);
                        recorded_err = Some(msg);
                        break;
                    }
                    Ok(PublishedStepSignal::WindowClosed) => {
                        let msg = format!(
                            "published accessibility node `{label}` wait abandoned: target window closed"
                        );
                        record_published_script_failure(&failure_bg, &msg);
                        recorded_err = Some(msg);
                        break;
                    }
                    Ok(PublishedStepSignal::NoWindow) => {
                        let msg = format!(
                            "published accessibility node `{label}` wait abandoned: no active window"
                        );
                        record_published_script_failure(&failure_bg, &msg);
                        recorded_err = Some(msg);
                        break;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        match gate.try_timeout() {
                            Ok(()) => {
                                let stop_loop = on_timeout == PublishedTimeoutBehavior::StopRunLoop;
                                let expire_ctx =
                                    Box::into_raw(Box::new((Arc::clone(&gate), label, stop_loop)))
                                        .cast::<c_void>();
                                // SAFETY: the main callback consumes this exact boxed tuple.
                                unsafe {
                                    dispatch_async_f(
                                        &raw const _dispatch_main_q,
                                        expire_ctx,
                                        expire_published_step,
                                    );
                                }
                                let msg = if matches!(
                                    action,
                                    Action::ExpectPublishedLabel { present: false, .. }
                                ) {
                                    format!(
                                        "timed out after {:?} waiting for active-window published accessibility node `{label}` to be absent",
                                        timeout
                                    )
                                } else {
                                    published_label_timeout(label, timeout)
                                };
                                eprintln!("SELFTEST CLICK_PUBLISHED_SCRIPT_ERROR {msg}");
                                record_published_script_failure(&failure_bg, &msg);
                                if recorded_err.is_none() {
                                    recorded_err = Some(msg);
                                }
                                if stop_loop {
                                    break;
                                }
                            }
                            Err(PublishedWaitPhase::Claimed) => match completed.recv() {
                                Ok(PublishedStepSignal::Executed {
                                    window_number,
                                    text_target,
                                }) => {
                                    target_window = Some(window_number);
                                    if !is_expect_label {
                                        active_text_target = text_target;
                                    }
                                }
                                Ok(PublishedStepSignal::Failed(msg)) => {
                                    record_published_script_failure(&failure_bg, &msg);
                                    recorded_err = Some(msg);
                                    break;
                                }
                                Ok(PublishedStepSignal::WindowClosed) => {
                                    let msg = format!(
                                        "published accessibility node `{label}` window closed during dispatch"
                                    );
                                    record_published_script_failure(&failure_bg, &msg);
                                    recorded_err = Some(msg);
                                    break;
                                }
                                Ok(PublishedStepSignal::NoWindow) | Err(_) => {
                                    let msg = format!(
                                        "published accessibility node `{label}` lost target window during dispatch"
                                    );
                                    record_published_script_failure(&failure_bg, &msg);
                                    recorded_err = Some(msg);
                                    break;
                                }
                            },
                            Err(PublishedWaitPhase::Abandoned | PublishedWaitPhase::TimedOut) => {
                                let msg = format!(
                                    "published accessibility node `{label}` wait abandoned before completion"
                                );
                                record_published_script_failure(&failure_bg, &msg);
                                recorded_err = Some(msg);
                                break;
                            }
                            Err(PublishedWaitPhase::Pending) => unreachable!(),
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        let msg = format!(
                            "published accessibility node `{label}` wait channel disconnected"
                        );
                        record_published_script_failure(&failure_bg, &msg);
                        recorded_err = Some(msg);
                        break;
                    }
                }
            } else {
                let gate = PublishedWaitGate::new();
                let (complete, completed) = std::sync::mpsc::channel::<Result<(), String>>();
                let step_desc = format!("{action:?}");
                let is_quit = matches!(action, Action::Quit);
                let ctx = Box::into_raw(Box::new(CheckedStepPayload {
                    gate: Arc::clone(&gate),
                    step_desc: step_desc.clone(),
                    target_window,
                    expected_text_target: active_text_target.clone(),
                    focus_guard: focus_guard.clone(),
                    action,
                    complete,
                }))
                .cast::<c_void>();
                // SAFETY: run_checked_step consumes CheckedStepPayload once on the main queue.
                unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, run_checked_step) };
                match completed.recv_timeout(timeout) {
                    Ok(Ok(())) => {}
                    Ok(Err(msg)) => {
                        record_published_script_failure(&failure_bg, &msg);
                        if recorded_err.is_none() {
                            recorded_err = Some(msg);
                        }
                        break;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => match gate.try_timeout() {
                        Ok(()) => {
                            let stop_loop =
                                on_timeout == PublishedTimeoutBehavior::StopRunLoop || is_quit;
                            let expire_ctx = Box::into_raw(Box::new((
                                Arc::clone(&gate),
                                step_desc.clone(),
                                stop_loop,
                            )))
                            .cast::<c_void>();
                            // SAFETY: expire_checked_step consumes this exact boxed tuple once.
                            unsafe {
                                dispatch_async_f(
                                    &raw const _dispatch_main_q,
                                    expire_ctx,
                                    expire_checked_step,
                                );
                            }
                            let msg =
                                format!("timed out after {:?} running step {step_desc}", timeout);
                            eprintln!("SELFTEST CHECKED_STEP_SCRIPT_ERROR {msg}");
                            record_published_script_failure(&failure_bg, &msg);
                            if recorded_err.is_none() {
                                recorded_err = Some(msg);
                            }
                            if stop_loop {
                                break;
                            }
                        }
                        Err(PublishedWaitPhase::Claimed) => match completed.recv() {
                            Ok(Ok(())) => {}
                            Ok(Err(msg)) => {
                                record_published_script_failure(&failure_bg, &msg);
                                if recorded_err.is_none() {
                                    recorded_err = Some(msg);
                                }
                                break;
                            }
                            Err(_) => {
                                let msg = format!(
                                    "step channel disconnected after execution started for {step_desc}"
                                );
                                record_published_script_failure(&failure_bg, &msg);
                                if recorded_err.is_none() {
                                    recorded_err = Some(msg);
                                }
                                break;
                            }
                        },
                        Err(PublishedWaitPhase::Abandoned | PublishedWaitPhase::TimedOut) => {
                            let msg =
                                format!("step `{step_desc}` wait abandoned before completion");
                            record_published_script_failure(&failure_bg, &msg);
                            if recorded_err.is_none() {
                                recorded_err = Some(msg);
                            }
                            break;
                        }
                        Err(PublishedWaitPhase::Pending) => unreachable!(),
                    },
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        let msg = format!("step channel disconnected for {step_desc}");
                        record_published_script_failure(&failure_bg, &msg);
                        if recorded_err.is_none() {
                            recorded_err = Some(msg);
                        }
                        break;
                    }
                }
            }
        }
        if stop_on_failure && recorded_err.is_some() {
            dispatch_script_action(Action::Hook(SelftestHook(Arc::new(|| {
                let app =
                    NSApplication::sharedApplication(MainThreadMarker::new().expect("main queue"));
                stop_app_run_loop(&app);
            }))));
        }
        match recorded_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    });
    PublishedScriptHandle {
        thread: Some(thread),
        failure,
        stop,
    }
}
/// Opt-in B2 script: retain the original actions, full AX key and delay deltas,
/// but await the actual native AX publication before invoking that selector and
/// a positive current native caret before the original ExpectText queries.
/// The one explicitly named click awaits its same published native key; the
/// original mouse events and authoritative Host hit checks are unchanged.
/// Later steps start only after the original native action executes. The ordinary
/// run_script contract is unchanged; no timer, polling loop or deadline is added.
pub fn run_script_published_state(
    steps: Vec<(u64, Action)>,
    published_click: Option<(u64, crate::AccessibilityKey)>,
) {
    std::thread::spawn(move || {
        let mut last = 0;
        for (t, action) in steps {
            std::thread::sleep(Duration::from_millis(t.saturating_sub(last)));
            last = t;
            let click_key = published_click
                .filter(|(at, _)| *at == t)
                .map(|(_, key)| key);
            assert!(click_key.is_none() || matches!(action, Action::Click { .. }));
            if click_key.is_some()
                || matches!(
                    action,
                    Action::AXPressKey { .. } | Action::ExpectText { .. }
                )
            {
                let gate = PublishedWaitGate::new();
                let (complete, completed) = std::sync::mpsc::channel::<PublishedStepSignal>();
                let ctx = Box::into_raw(Box::new((
                    gate,
                    action,
                    click_key,
                    None::<isize>,
                    None::<ActiveWindowGuard>,
                    complete,
                )))
                .cast::<c_void>();
                // SAFETY: the main callback consumes this exact boxed tuple.
                unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, await_published_step) };
                match completed.recv() {
                    Ok(PublishedStepSignal::Executed { .. }) => {}
                    Ok(PublishedStepSignal::Failed(err)) => {
                        panic!("publication step failed before completion: {err}");
                    }
                    Ok(PublishedStepSignal::WindowClosed | PublishedStepSignal::NoWindow)
                    | Err(_) => {
                        panic!("publication step abandoned before original action execution");
                    }
                }
            } else {
                let ctx = Box::into_raw(Box::new(action)).cast::<c_void>();
                // SAFETY: unchanged original main-queue Action ownership.
                unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, run_step) };
            }
        }
    });
}

/// Main-thread native-object contract only; creates no application or window.
/// Uses the actual cached AX element class and its existing stale-object fence.
#[doc(hidden)]
pub fn required_metadata_contract() -> usize {
    use crate::accessibility::NativeAccessibilityElement;
    use crate::shared::Shared;
    use crate::{
        AccessibilityKey, AccessibilityNode, AccessibilityRole, Event, Window, WindowHandler,
    };
    use objc2::{msg_send, sel};
    struct Noop;
    impl WindowHandler for Noop {
        fn handle(&mut self, _: Event, _: &mut Window) {}
    }
    let mtm = MainThreadMarker::new().expect("run the native object probe on main thread");
    let shared = Shared::new(mtm, Box::new(Noop));
    let key = AccessibilityKey {
        component: 7,
        part: None,
    };
    let mut node = AccessibilityNode {
        key,
        parent: None,
        role: AccessibilityRole::TextField,
        frame: crate::Rect {
            origin: crate::Point::default(),
            size: crate::Size {
                width: 100.,
                height: 32.,
            },
        },
        label: "Required metadata probe".into(),
        value: Some(String::new()),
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
    };
    let element = NativeAccessibilityElement::new(mtm, &shared, key);
    shared
        .accessibility_elements
        .borrow_mut()
        .insert(key, element.clone());
    let mut checks = 0;
    for role in [AccessibilityRole::TextField, AccessibilityRole::TextArea] {
        for required in [false, true] {
            for enabled in [false, true] {
                for readonly in [false, true] {
                    for invalid in [false, true] {
                        node.role = role;
                        node.required = required;
                        node.enabled = enabled;
                        node.read_only = readonly;
                        node.invalid = invalid;
                        *shared.accessibility_nodes.borrow_mut() = vec![node.clone()];
                        assert!(crate::accessibility::validate_accessibility_nodes(&[
                            node.clone()
                        ]));
                        let actual: bool = unsafe { msg_send![&*element, isAccessibilityRequired] };
                        assert_eq!(actual, required);
                        let readable: bool = unsafe {
                            msg_send![&*element,isAccessibilitySelectorAllowed:sel!(isAccessibilityRequired)]
                        };
                        assert!(readable);
                        let writable: bool = unsafe {
                            msg_send![&*element,isAccessibilitySelectorAllowed:sel!(setAccessibilityRequired:)]
                        };
                        assert!(!writable);
                        checks += 1;
                    }
                }
            }
        }
    }
    shared.accessibility_nodes.borrow_mut().clear();
    let absent: bool = unsafe { msg_send![&*element, isAccessibilityRequired] };
    assert!(!absent);
    checks += 1;
    node.required = true;
    *shared.accessibility_nodes.borrow_mut() = vec![node];
    let replacement = NativeAccessibilityElement::new(mtm, &shared, key);
    shared
        .accessibility_elements
        .borrow_mut()
        .insert(key, replacement.clone());
    let stale: bool = unsafe { msg_send![&*element, isAccessibilityRequired] };
    assert!(!stale);
    checks += 1;
    let current: bool = unsafe { msg_send![&*replacement, isAccessibilityRequired] };
    assert!(current);
    checks += 1;
    shared.closed.set(true);
    let closed: bool = unsafe { msg_send![&*replacement, isAccessibilityRequired] };
    assert!(!closed);
    checks += 1;
    checks
}

/// Main-thread Link role/action probe. No application, window, or desktop input.
#[doc(hidden)]
pub fn link_role_contract() -> usize {
    use crate::accessibility::NativeAccessibilityElement;
    use crate::shared::Shared;
    use crate::{
        AccessibilityKey, AccessibilityNode, AccessibilityRole, Event, Window, WindowHandler,
    };
    use objc2::rc::Retained;
    use objc2::{msg_send, sel};
    use objc2_foundation::NSString;
    struct Noop;
    impl WindowHandler for Noop {
        fn handle(&mut self, _: Event, _: &mut Window) {}
    }
    let mtm = MainThreadMarker::new().expect("main-thread Link probe");
    let shared = Shared::new(mtm, Box::new(Noop));
    let key = AccessibilityKey {
        component: 8,
        part: None,
    };
    let mut node = AccessibilityNode {
        key,
        parent: None,
        role: AccessibilityRole::Link,
        frame: crate::Rect {
            origin: crate::Point::default(),
            size: crate::Size {
                width: 100.,
                height: 32.,
            },
        },
        label: "Read documentation".into(),
        value: Some(String::new()),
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
    };

    let element = NativeAccessibilityElement::new(mtm, &shared, key);
    shared
        .accessibility_elements
        .borrow_mut()
        .insert(key, element.clone());
    let mut checks = 0;
    for enabled in [false, true] {
        node.enabled = enabled;
        *shared.accessibility_nodes.borrow_mut() = vec![node.clone()];
        assert!(crate::accessibility::validate_accessibility_nodes(&[
            node.clone()
        ]));
        let role: Retained<NSString> = unsafe { msg_send![&*element, accessibilityRole] };
        assert_eq!(role.to_string(), "AXLink");
        let allowed: bool = unsafe {
            msg_send![&*element, isAccessibilitySelectorAllowed:sel!(accessibilityPerformPress)]
        };
        assert_eq!(allowed, enabled);
        let focus_allowed: bool = unsafe {
            msg_send![&*element, isAccessibilitySelectorAllowed:sel!(setAccessibilityFocused:)]
        };
        assert_eq!(focus_allowed, enabled);
        let value_allowed: bool = unsafe {
            msg_send![&*element, isAccessibilitySelectorAllowed:sel!(setAccessibilityValue:)]
        };
        assert!(!value_allowed);
        // Enabled dispatch requires a real Window; covered by Gallery consumer tests.
        // This object-only probe must not create a window or invoke that dispatch.
        if !enabled {
            let press: bool = unsafe { msg_send![&*element, accessibilityPerformPress] };
            assert!(!press);
            unsafe {
                let _: () = msg_send![&*element, setAccessibilityFocused:true];
            }
        }
        checks += 1;
    }
    shared.accessibility_nodes.borrow_mut().clear();
    let absent: bool = unsafe { msg_send![&*element, accessibilityPerformPress] };
    assert!(!absent);
    let orphaned_parent: Option<Retained<objc2::runtime::AnyObject>> =
        unsafe { msg_send![&*element, accessibilityParent] };
    assert!(
        orphaned_parent.is_none(),
        "orphaned AX element must return nil parent, not NSNull"
    );
    checks += 1;
    *shared.accessibility_nodes.borrow_mut() = vec![node];
    let replacement = NativeAccessibilityElement::new(mtm, &shared, key);
    shared
        .accessibility_elements
        .borrow_mut()
        .insert(key, replacement.clone());
    let stale: bool = unsafe { msg_send![&*element, accessibilityPerformPress] };
    assert!(!stale);
    checks += 1;
    let current: Retained<NSString> = unsafe { msg_send![&*replacement, accessibilityRole] };
    assert_eq!(current.to_string(), "AXLink");
    let current_allowed: bool = unsafe {
        msg_send![&*replacement, isAccessibilitySelectorAllowed:sel!(accessibilityPerformPress)]
    };
    assert!(current_allowed);
    checks += 1;
    shared.closed.set(true);
    let closed: bool = unsafe { msg_send![&*replacement, accessibilityPerformPress] };
    assert!(!closed);
    checks + 1
}

/// Hidden native-object contract for content accessibility publication, reuse,
/// `accessibilityParent` nil return, `accessibilityHitTest:` fallback, and `None` release.
pub fn content_accessibility_publication_contract(
    first: std::rc::Rc<dyn crate::accessibility::AccessibilityGeometryLease>,
    make_second: impl FnOnce() -> std::rc::Rc<dyn crate::accessibility::AccessibilityGeometryLease>
    + 'static,
) -> usize {
    use crate::accessibility::AccessibilityGeometryLease;
    use crate::shared::{Objects, Shared};
    use crate::view::TekesView;
    use crate::{
        AccessibilityKey, AccessibilityNode, AccessibilityRole, Event, Point, Rect, Size, Window,
        WindowHandler,
    };
    use objc2::rc::Retained;
    use objc2::{MainThreadOnly, msg_send};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use std::cell::Cell;
    use std::rc::Rc;

    let mtm = MainThreadMarker::new().expect("main-thread publication probe");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);

    let key = first.nodes()[0].key;
    let checks = Rc::new(Cell::new(0usize));
    let checks_cb = checks.clone();
    struct Probe<F>(
        Rc<Cell<usize>>,
        Option<Rc<dyn AccessibilityGeometryLease>>,
        Option<F>,
        AccessibilityKey,
    );
    impl<F: FnOnce() -> Rc<dyn AccessibilityGeometryLease> + 'static> WindowHandler for Probe<F> {
        fn handle(&mut self, event: Event, window: &mut Window) {
            match event {
                Event::Created => {
                    let first = self.1.take().unwrap();
                    assert!(window.set_accessibility_geometry_lease(Some(first)));
                    self.0.set(self.0.get() + 1);
                }
                Event::Command(crate::CommandId(1)) => {
                    let second = (self.2.take().unwrap())();
                    assert_eq!(second.nodes()[0].key, self.3);
                    assert!(window.set_accessibility_geometry_lease(Some(second)));
                    self.0.set(self.0.get() + 1);
                }
                Event::Command(crate::CommandId(2)) => {
                    assert!(!window.set_accessibility_geometry_lease(None));
                    window.set_accessibility_nodes(vec![AccessibilityNode {
                        key: AccessibilityKey {
                            component: 77,
                            part: None,
                        },
                        parent: None,
                        role: AccessibilityRole::Button,
                        frame: Rect {
                            origin: Point { x: 10.0, y: 10.0 },
                            size: Size {
                                width: 80.0,
                                height: 24.0,
                            },
                        },
                        label: "Fallback".into(),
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
                    }]);
                    self.0.set(self.0.get() + 1);
                }
                _ => {}
            }
        }
    }

    let shared = Shared::new(
        mtm,
        Box::new(Probe(checks_cb, Some(first), Some(make_second), key)),
    );
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(320.0, 200.0));
    let nswin = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { nswin.setReleasedWhenClosed(false) };
    let view = TekesView::new(mtm, shared.clone(), rect);
    nswin.setContentView(Some(&view));
    shared.set_objects(Objects {
        window: nswin.clone(),
        view: view.clone(),
    });
    shared.ready.set(true);

    shared.dispatch(Event::Created);
    let first_elem = shared
        .accessibility_elements
        .borrow()
        .get(&key)
        .unwrap()
        .clone();
    let first_ptr = Retained::as_ptr(&first_elem);

    // Edit publication with same key must reuse the exact NativeAccessibilityElement pointer.
    shared.dispatch(Event::Command(crate::CommandId(1)));
    let second_elem = shared
        .accessibility_elements
        .borrow()
        .get(&key)
        .unwrap()
        .clone();
    assert_eq!(
        Retained::as_ptr(&second_elem),
        first_ptr,
        "surviving AccessibilityKey must reuse the same NativeAccessibilityElement"
    );

    // Hit-test miss on TekesView must fall back to super (view itself) rather than returning nil.
    let miss_screen = nswin.convertPointToScreen(NSPoint::new(290.0, 190.0));
    let hit: Option<Retained<objc2::runtime::AnyObject>> =
        unsafe { msg_send![&*view, accessibilityHitTest: miss_screen] };
    assert!(
        hit.is_some(),
        "accessibilityHitTest: outside content nodes must fall back to super"
    );

    // Clearing publication with None must unblock plain set_accessibility_nodes.
    shared.dispatch(Event::Command(crate::CommandId(2)));
    assert!(shared.content_geometry.borrow().is_none());
    let fallback_nodes = shared.accessibility_nodes.borrow().clone();
    assert_eq!(fallback_nodes.len(), 1);
    assert_eq!(fallback_nodes[0].label, "Fallback");
    assert_eq!(fallback_nodes[0].key.component, 77);
    assert_eq!(checks.get(), 3);

    shared.finish();
    nswin.close();
    4
}

/// Hidden native-object contract only: no shown window, global input or drag.
#[doc(hidden)]
pub fn titlebar_contract() -> Vec<(bool, f64, f64)> {
    use crate::shared::{Objects, Shared};
    use crate::view::TekesView;
    use crate::{Event, Window, WindowHandler};
    use objc2::{DefinedClass, MainThreadOnly};
    use objc2_app_kit::{
        NSApplicationActivationPolicy, NSBackingStoreType, NSToolbar, NSWindowStyleMask,
        NSWindowTitleVisibility, NSWindowToolbarStyle,
    };
    use objc2_foundation::NSRect;
    use std::{cell::Cell, rc::Rc};
    struct Measure(Rc<Cell<f64>>, Rc<Cell<Option<f64>>>);
    impl WindowHandler for Measure {
        fn handle(&mut self, event: Event, window: &mut Window) {
            if event == Event::Created {
                let height = window.titlebar_content_height();
                self.0.set(height);
                let (safe_height, leading) = window.titlebar_safe_area();
                println!(
                    "TITLEBAR_NATIVE_SAFE_AREA content_height={height} reserved_height={safe_height} leading={leading}"
                );
                assert!(safe_height >= height && safe_height <= window.size().height);
                assert!(leading >= 0. && leading <= window.size().width);
                if height == 0. {
                    assert_eq!((safe_height, leading), (0., 0.));
                    assert_eq!(window.titlebar_control_center_y(), None);
                } else {
                    assert!(leading > 0.);
                    self.1.set(window.titlebar_control_center_y());
                }
            }
            if event == Event::Command(crate::CommandId(1000)) {
                window.set_cursor_regions(vec![
                    crate::CursorRegion {
                        origin: crate::Point { x: 180., y: 100. },
                        size: crate::Size {
                            width: 100.,
                            height: 100.,
                        },
                        icon: crate::CursorIcon::IBeam,
                    },
                    crate::CursorRegion {
                        origin: crate::Point { x: 180., y: 100. },
                        size: crate::Size {
                            width: 9.,
                            height: 100.,
                        },
                        icon: crate::CursorIcon::ResizeHorizontal,
                    },
                    crate::CursorRegion {
                        origin: crate::Point { x: 300., y: 200. },
                        size: crate::Size {
                            width: 100.,
                            height: 9.,
                        },
                        icon: crate::CursorIcon::ResizeVertical,
                    },
                ]);
            } else if event == Event::Command(crate::CommandId(1001)) {
                window.set_title("Titlebar contract A");
            } else if event == Event::Command(crate::CommandId(1002)) {
                window.set_title("Titlebar contract B");
            } else if event == Event::Command(crate::CommandId(1003)) {
                self.0.set(window.titlebar_safe_area().1);
            } else if let Event::Command(crate::CommandId(height)) = event {
                let center = window.set_toolbar_row_height(f64::from(height));
                self.1.set(center);
                for invalid in [f64::NAN, f64::INFINITY, -1., 0.] {
                    assert_eq!(window.set_toolbar_row_height(invalid), center);
                }
            }
            // A synthetic object callback is not a live native gesture.
            assert!(!window.try_begin_titlebar_drag());
        }
    }
    let mtm = MainThreadMarker::new().expect("main-thread native contract");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    let mut rows = vec![];
    for extended in [false, true] {
        let height = Rc::new(Cell::new(-1.));
        let center = Rc::new(Cell::new(None));
        let shared = Shared::new(mtm, Box::new(Measure(height.clone(), center.clone())));
        let rect = NSRect::new(NSPoint::new(0., 0.), NSSize::new(720., 480.));
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect,
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable
                    | if extended {
                        NSWindowStyleMask::FullSizeContentView
                    } else {
                        NSWindowStyleMask::empty()
                    },
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setAcceptsMouseMovedEvents(true);
        assert!(window.acceptsMouseMovedEvents());
        unsafe { window.setReleasedWhenClosed(false) };
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
        if extended {
            window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
            window.setTitlebarAppearsTransparent(true);
        }
        window.setToolbar(Some(&NSToolbar::initWithIdentifier(
            NSToolbar::alloc(mtm),
            &NSString::from_str("TekesUI.Titlebar.Contract"),
        )));
        let view = TekesView::new(mtm, shared.clone(), rect);
        window.setContentView(Some(&view));
        view.layoutSubtreeIfNeeded();
        shared.set_objects(Objects {
            window: window.clone(),
            view: view.clone(),
        });
        // Use the production delegate: update() must exercise the native
        // notification boundary, not call the alignment helper directly.
        let delegate = crate::app::AppDelegate::new(
            mtm,
            shared.clone(),
            Default::default(),
            Default::default(),
            Default::default(),
            Vec::new(),
            None,
        );
        window.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*delegate)));
        let original_posts: Vec<_> = [
            objc2_app_kit::NSWindowButton::CloseButton,
            objc2_app_kit::NSWindowButton::MiniaturizeButton,
            objc2_app_kit::NSWindowButton::ZoomButton,
        ]
        .into_iter()
        .filter_map(|kind| window.standardWindowButton(kind))
        .map(|button| {
            let posts = button.postsFrameChangedNotifications();
            (button, posts)
        })
        .collect();
        delegate.observe_toolbar_controls();
        shared.ready.set(true);
        shared.dispatch(Event::Created);
        if extended {
            let button = window
                .standardWindowButton(objc2_app_kit::NSWindowButton::CloseButton)
                .unwrap();
            let r = view.convertRect_fromView(button.bounds(), Some(&button));
            let expected_center = r.origin.y + r.size.height * 0.5;
            assert_eq!(center.get(), Some(expected_center));
            println!("TITLEBAR_NATIVE_CONTROL_CENTER y={expected_center}");
        }
        let expected = if extended {
            window.frame().size.height - window.contentLayoutRect().size.height
        } else {
            0.
        };
        assert!(
            (height.get() - expected).abs() < 0.001,
            "native content overlap"
        );
        assert!(!window.isVisible());
        rows.push((extended, height.get(), expected));
        if extended {
            // #513. During the resize redraw the content's top edge can move
            // before the native titlebar catches up. Reproduce that coordinate
            // conversion on genuine AppKit buttons, without moving the buttons.
            shared.dispatch(Event::Command(crate::CommandId(42)));
            shared.dispatch(Event::Command(crate::CommandId(1003)));
            let leading = height.get();
            let original = view.bounds().origin;
            view.setBoundsOrigin(NSPoint::new(original.x, original.y - 110.));
            let zoom = window
                .standardWindowButton(objc2_app_kit::NSWindowButton::ZoomButton)
                .unwrap();
            let r = view.convertRect_fromView(zoom.bounds(), Some(&zoom));
            assert!(r.origin.y + r.size.height < 0.);
            shared.dispatch(Event::Command(crate::CommandId(1003)));
            assert!(leading > 0.);
            assert_eq!(height.get(), leading);
            view.setBoundsOrigin(original);
        }
        // Public alignment API on original native objects. No windows shown.
        let originals: Vec<_> = [
            objc2_app_kit::NSWindowButton::CloseButton,
            objc2_app_kit::NSWindowButton::MiniaturizeButton,
            objc2_app_kit::NSWindowButton::ZoomButton,
        ]
        .into_iter()
        .filter_map(|kind| {
            window.standardWindowButton(kind).map(|button| {
                let frame = button.frame();
                (kind, button, frame)
            })
        })
        .collect();
        for row in [10, 42, 65, 84, 126] {
            shared.dispatch(Event::Command(crate::CommandId(row)));
            view.layoutSubtreeIfNeeded();
            window.setContentSize(NSSize::new(720. + f64::from(row), 480.));
            view.layoutSubtreeIfNeeded();
            window.update();
            if extended {
                // Capture reattachment was observed to reset these genuine
                // buttons by 5pt. Model that reset without a content resize or
                // new row measurement and require synchronous correction.
                for (_, button, _) in &originals {
                    let frame = button.frame();
                    button.setFrameOrigin(NSPoint::new(frame.origin.x, frame.origin.y - 5.));
                    assert_eq!(
                        button.frame(),
                        frame,
                        "native reset must be corrected synchronously before window.update"
                    );
                }
                // #288: real frame notifications left their sending button
                // 5pt low after the synchronous alignment returned. Exercise
                // the full native frame setter separately from setFrameOrigin;
                // keep dimensions fixed and do not pump/update before checking.
                for (kind, button, _) in &originals {
                    let frame = button.frame();
                    let mut reset = frame;
                    reset.origin.y -= 5.;
                    button.setFrame(reset);
                    assert_eq!(
                        button.frame(),
                        frame,
                        "full native frame reset must be corrected synchronously: row={row}, button={kind:?}"
                    );
                }
                let measured_center = center.get();
                shared.dispatch(Event::Command(crate::CommandId(row)));
                assert_eq!(
                    center.get(),
                    measured_center,
                    "native reset must not move Toolbar target"
                );
                window.update();
                if row == 42 {
                    // Real consumer API, not a synthetic button-frame reset:
                    // native title layout must leave the Toolbar controls aligned
                    // before set_title returns, including repeated titles.
                    let expected: Vec<_> = originals
                        .iter()
                        .map(|(_, button, _)| button.frame())
                        .collect();
                    let mut failures = Vec::new();
                    for (step, command) in [1001, 1001, 1002, 1002].into_iter().enumerate() {
                        shared.dispatch(Event::Command(crate::CommandId(command)));
                        let actual: Vec<_> = originals
                            .iter()
                            .map(|(_, button, _)| button.frame())
                            .collect();
                        let title = if command == 1001 {
                            "Titlebar contract A"
                        } else {
                            "Titlebar contract B"
                        };
                        assert_eq!(window.title().to_string(), title);
                        println!(
                            "TITLEBAR_TITLE_ALIGNMENT step={step} title={title:?} synchronous={} expected={expected:?} actual={actual:?}",
                            actual == expected,
                        );
                        if actual != expected {
                            failures.push((step, actual));
                        }
                        // Restore only after recording this call's result, so
                        // all four cases start aligned and failures remain visible.
                        window.update();
                    }
                    assert!(
                        failures.is_empty(),
                        "title update changed native controls: {failures:?}"
                    );
                }
            }
            for (kind, original, before) in &originals {
                let button = window.standardWindowButton(*kind).unwrap();
                assert!(std::ptr::eq(&*button, &**original));
                let after = button.frame();
                assert_eq!(after.origin.x, before.origin.x);
                assert_eq!(after.size, before.size);
                if extended {
                    let rect = view.convertRect_fromView(button.bounds(), Some(&button));
                    let expected = f64::from(row).max(before.size.height) * 0.5;
                    assert!((rect.origin.y + rect.size.height * 0.5 - expected).abs() < 0.001);
                    assert!(
                        button.visibleRect().size.height >= before.size.height - 0.001,
                        "native traffic light must remain visible at row {row}"
                    );
                    // NSView hitTest takes parent coordinates. The returned
                    // target must be the real original native NSButton.
                    let local = NSPoint::new(rect.origin.x + rect.size.width * 0.5, expected);
                    // SAFETY: the retained original view remains attached to its native window.
                    let parent = unsafe { view.superview() };
                    let point = view.convertPoint_toView(local, parent.as_deref());
                    let press =
                        mouse_event(&window, NSEventType::LeftMouseDown, local.x, local.y, 1)
                            .unwrap();
                    let hit = view
                        .toolbar_hit_target(point, Some(&press))
                        .expect("native button press target");
                    let movement =
                        mouse_event(&window, NSEventType::MouseMoved, local.x, local.y, 0).unwrap();
                    assert!(
                        view.toolbar_hit_target(point, Some(&movement)).is_none(),
                        "cursor routing must not cross back into the titlebar"
                    );
                    assert!(view.toolbar_hit_target(point, None).is_none());
                    let expected: &objc2_app_kit::NSView = &button;
                    assert!(std::ptr::eq(&*hit, expected));
                } else {
                    assert_eq!(after, *before);
                }
            }
        }
        println!(
            "TITLEBAR_ROW_ALIGNMENT extended={extended} rows=5 original_size_x_identity=true resized=true original_native_hit_targets=true"
        );
        shared.dispatch(Event::Command(crate::CommandId(1000)));
        for _ in 0..3 {
            view.updateTrackingAreas();
        }
        let areas = view.trackingAreas();
        assert!(areas.iter().any(|area| {
            area.options()
                .contains(objc2_app_kit::NSTrackingAreaOptions::MouseMoved)
        }));
        assert_eq!(
            areas
                .iter()
                .filter(|area| area
                    .options()
                    .contains(objc2_app_kit::NSTrackingAreaOptions::CursorUpdate))
                .count(),
            1,
            "single view-wide NSTrackingArea replaces per-region tracking area churn"
        );
        for (x, y, expected) in [
            (184., 150., Some(crate::CursorIcon::ResizeHorizontal)),
            (350., 204., Some(crate::CursorIcon::ResizeVertical)),
            (205., 150., Some(crate::CursorIcon::IBeam)),
            (500., 300., None),
        ] {
            let (icon, cursor) = view.cursor_for_point(crate::Point { x, y });
            assert_eq!(icon, expected);
            let event = mouse_event(&window, NSEventType::MouseMoved, x, y, 0).unwrap();
            view.mouseMoved(&event);
            assert!(
                std::ptr::eq(&*objc2_app_kit::NSCursor::currentCursor(), &*cursor),
                "mouseMoved updates native cursor directly"
            );
            view.cursorUpdate(&event);
            assert!(
                std::ptr::eq(&*objc2_app_kit::NSCursor::currentCursor(), &*cursor),
                "actual native cursor target"
            );
        }
        let (_, ibeam) = view.cursor_for_point(crate::Point { x: 205., y: 150. });
        assert!(std::ptr::eq(
            &*ibeam,
            &*objc2_app_kit::NSCursor::IBeamCursor()
        ));
        view.set_cursor_regions(Vec::new());
        assert_eq!(
            view.trackingAreas()
                .iter()
                .filter(|area| area
                    .options()
                    .contains(objc2_app_kit::NSTrackingAreaOptions::CursorUpdate))
                .count(),
            1
        );
        // Active scroll / animation defers cursor refresh while keeping
        // a single view-wide NSTrackingArea and accurate cursor_for_point.
        view.ivars().scrolling_active.set(true);
        view.set_cursor_regions(vec![crate::CursorRegion {
            origin: crate::Point { x: 180., y: 100. },
            size: crate::Size {
                width: 100.,
                height: 100.,
            },
            icon: crate::CursorIcon::IBeam,
        }]);
        assert_eq!(
            view.trackingAreas()
                .iter()
                .filter(|area| area
                    .options()
                    .contains(objc2_app_kit::NSTrackingAreaOptions::CursorUpdate))
                .count(),
            1,
            "single view-wide tracking area stays constant during scroll"
        );
        assert_eq!(
            view.cursor_for_point(crate::Point { x: 205., y: 150. }).0,
            Some(crate::CursorIcon::IBeam)
        );
        view.flush_cursor_tracking_if_needed();
        assert_eq!(
            view.trackingAreas()
                .iter()
                .filter(|area| area
                    .options()
                    .contains(objc2_app_kit::NSTrackingAreaOptions::CursorUpdate))
                .count(),
            1,
            "settling scroll keeps single view-wide tracking area"
        );
        shared.animating.set(true);
        view.set_cursor_regions(vec![crate::CursorRegion {
            origin: crate::Point { x: 200., y: 120. },
            size: crate::Size {
                width: 80.,
                height: 80.,
            },
            icon: crate::CursorIcon::IBeam,
        }]);
        assert_eq!(
            view.trackingAreas()
                .iter()
                .filter(|area| area
                    .options()
                    .contains(objc2_app_kit::NSTrackingAreaOptions::CursorUpdate))
                .count(),
            1,
            "active animation keeps single view-wide tracking area"
        );
        shared.animating.set(false);
        view.flush_cursor_tracking_if_needed();
        view.set_cursor_regions(Vec::new());
        assert_eq!(
            view.trackingAreas()
                .iter()
                .filter(|area| area
                    .options()
                    .contains(objc2_app_kit::NSTrackingAreaOptions::CursorUpdate))
                .count(),
            1
        );
        let event = mouse_event(&window, NSEventType::MouseMoved, 184., 150., 0).unwrap();
        view.cursorUpdate(&event);
        assert!(std::ptr::eq(
            &*objc2_app_kit::NSCursor::currentCursor(),
            &*objc2_app_kit::NSCursor::arrowCursor()
        ));
        println!(
            "NATIVE_CURSOR_CONTRACT extended={extended} single_tracking_area=1 rebuilds=0 native_ibeam_horizontal_vertical_and_arrow=true removed_region_restores_arrow=true mouse_moved_enabled=true"
        );
        let down = mouse_event(&window, NSEventType::LeftMouseDown, 100., 20., 1).unwrap();
        view.mouseDown(&down);
        assert!(shared.titlebar_drag_origin.borrow().is_some());
        let drag = mouse_event(&window, NSEventType::LeftMouseDragged, 110., 20., 1).unwrap();
        view.mouseDragged(&drag);
        assert_eq!(
            shared
                .titlebar_drag_origin
                .borrow()
                .as_ref()
                .unwrap()
                .r#type(),
            NSEventType::LeftMouseDown
        );
        let right = mouse_event(&window, NSEventType::RightMouseDown, 100., 20., 1).unwrap();
        view.rightMouseDown(&right);
        assert_eq!(
            shared
                .titlebar_drag_origin
                .borrow()
                .as_ref()
                .unwrap()
                .r#type(),
            NSEventType::LeftMouseDown
        );
        let up = mouse_event(&window, NSEventType::LeftMouseUp, 110., 20., 1).unwrap();
        view.mouseUp(&up);
        assert!(shared.titlebar_drag_origin.borrow().is_none());
        view.mouseDragged(&drag);
        assert!(shared.titlebar_drag_origin.borrow().is_none());
        view.mouseDown(&down);
        shared.dispatch(Event::Focus(false));
        assert!(shared.titlebar_drag_origin.borrow().is_none());
        view.mouseDown(&down);
        delegate.stop_observing_toolbar_controls();
        for (button, posts) in original_posts {
            assert_eq!(button.postsFrameChangedNotifications(), posts);
            let frame = button.frame();
            let reset = NSPoint::new(frame.origin.x, frame.origin.y - 5.);
            button.setFrameOrigin(reset);
            assert_eq!(
                button.frame().origin,
                reset,
                "detached observer must not correct button frames"
            );
        }
        shared.finish();
        assert!(shared.titlebar_drag_origin.borrow().is_none());
        window.close();
    }
    rows
}

/// Actual AppKit regression for re-presenting one live Exclusive cover. Only
/// this process's four temporary windows are shown, hidden and closed.
#[doc(hidden)]
pub fn exclusive_reentry_contract() {
    use crate::{App, AppConfig, Event, MenuBar, Window, WindowConfig, WindowHandler};
    use std::{cell::Cell, rc::Rc};
    struct Noop;
    impl WindowHandler for Noop {
        fn handle(&mut self, event: Event, window: &mut Window) {
            if event == Event::CloseRequested {
                window.close();
            }
        }
    }
    struct Probe {
        started: bool,
        complete: Rc<Cell<bool>>,
    }
    impl WindowHandler for Probe {
        fn handle(&mut self, event: Event, window: &mut Window) {
            if event == Event::CloseRequested {
                window.close();
                return;
            }
            if event != Event::Focus(true) || self.started {
                return;
            }
            let mtm = MainThreadMarker::new().expect("native focus callback is main-thread");
            let app = NSApplication::sharedApplication(mtm);
            // launch_window emits logical Focus before first presentation. Wait
            // for actual native activation instead of treating that as key focus.
            let Some(anchor_window) = app.keyWindow().filter(|w| {
                app.isRunning()
                    && app.isActive()
                    && w.windowNumber() == window.native_window_number()
            }) else {
                return;
            };
            self.started = true;
            assert!(app.isRunning() && app.isActive());
            assert_eq!(anchor_window.windowNumber(), window.native_window_number());
            let config = |name: &str| WindowConfig {
                title: format!("TekesUI Exclusive reentry {name}"),
                size: crate::Size {
                    width: 320.,
                    height: 200.,
                },
                ..Default::default()
            };
            let other = window.open_window(config("visible"), Noop);
            let hidden = window.open_window(config("originally-hidden"), Noop);
            let other_window = other.shared.objects().unwrap().window;
            let hidden_window = hidden.shared.objects().unwrap().window;
            hidden_window.orderOut(None);
            // Establish the real original key before opening Settings. No key
            // operation is performed by the test after closing the cover.
            anchor_window.makeKeyAndOrderFront(None);
            println!(
                "EXCLUSIVE_FOCUS stage=initial-anchor app_active={} app_running={} actual_key={:?} target={} target_key={}",
                app.isActive(),
                app.isRunning(),
                app.keyWindow().map(|w| w.windowNumber()),
                anchor_window.windowNumber(),
                anchor_window.isKeyWindow()
            );
            assert!(
                anchor_window.isKeyWindow(),
                "initial anchor must actually own native key focus"
            );
            assert!(anchor_window.isVisible() && other_window.isVisible());
            assert!(!hidden_window.isVisible());
            let cover = window.open_exclusive_window(config("cover"), Noop);
            let cover_window = cover.shared.objects().unwrap().window;
            assert_eq!(
                cover_window.frame(),
                anchor_window.frame(),
                "Settings starts at Main's exact frame"
            );
            assert!(
                cover_window.isKeyWindow(),
                "Exclusive cover must actually own native key focus"
            );
            assert!(cover_window.isVisible());
            assert!(!anchor_window.isVisible() && !other_window.isVisible());
            assert_eq!(cover.shared.exclusive_restore.borrow().len(), 2);
            assert!(
                cover
                    .shared
                    .exclusive_key
                    .borrow()
                    .as_ref()
                    .and_then(std::rc::Weak::upgrade)
                    .is_some_and(|saved| saved
                        .objects()
                        .is_some_and(|o| o.window.windowNumber() == window.native_window_number()))
            );
            // Re-show an already-recorded window to cover duplicate merging.
            other_window.orderFront(None);
            window.present_exclusive(&cover);
            assert_eq!(cover.shared.exclusive_restore.borrow().len(), 2);
            assert!(
                cover
                    .shared
                    .exclusive_key
                    .borrow()
                    .as_ref()
                    .and_then(std::rc::Weak::upgrade)
                    .is_some_and(|saved| saved
                        .objects()
                        .is_some_and(|o| o.window.windowNumber() == window.native_window_number()))
            );
            assert!(cover_window.isVisible());
            assert!(!anchor_window.isVisible() && !other_window.isVisible());
            assert!(!hidden_window.isVisible());
            let other_frame = other_window.frame();
            let mut moved = cover_window.frame();
            moved.origin.x += 40.;
            moved.origin.y += 20.;
            moved.size.width += 60.;
            moved.size.height += 30.;
            cover_window.setFrame_display(moved, true);
            cover_window.close();
            assert_eq!(
                anchor_window.frame(),
                moved,
                "Main returns at Settings' current frame"
            );
            assert_eq!(
                other_window.frame(),
                other_frame,
                "other restored windows keep their frame"
            );
            println!(
                "EXCLUSIVE_FOCUS stage=after-close app_active={} app_running={} actual_key={:?} target={} target_key={}",
                app.isActive(),
                app.isRunning(),
                app.keyWindow().map(|w| w.windowNumber()),
                anchor_window.windowNumber(),
                anchor_window.isKeyWindow()
            );
            assert!(cover.is_closed());
            // #423: retaining a closed handle and calling present_exclusive must not re-show it or hide anchor.
            window.present_exclusive(&cover);
            assert!(!cover_window.isVisible());
            assert!(anchor_window.isVisible() && other_window.isVisible());
            assert!(!hidden_window.isVisible());
            assert!(
                anchor_window.isKeyWindow(),
                "original key window must be restored"
            );
            assert!(cover.shared.exclusive_restore.borrow().is_empty());
            assert!(cover.shared.exclusive_key.borrow().is_none());
            for handle in [&other, &hidden] {
                handle.shared.objects().unwrap().window.close();
                handle.shared.finish();
            }
            cover.shared.finish();
            self.complete.set(true);
            window.close();
        }
    }
    let complete = Rc::new(Cell::new(false));
    // Reuse the existing selftest scheduler: if native activation never occurs,
    // close this probe's only window and fail after the normal run loop returns.
    run_script(vec![(5_000, Action::Close)]);
    App::new(AppConfig {
        name: Some("TekesUI Exclusive reentry regression".into()),
        quit_after_last_window_closed: true,
    })
    .run(
        WindowConfig {
            title: "TekesUI Exclusive reentry anchor".into(),
            size: crate::Size {
                width: 320.,
                height: 200.,
            },
            ..Default::default()
        },
        MenuBar::default(),
        Probe {
            started: false,
            complete: complete.clone(),
        },
    );
    assert!(
        complete.get(),
        "native application never completed the focused Exclusive scenario"
    );
    println!(
        "EXCLUSIVE_REENTRY_NATIVE_OK windows=4 repeated_present=2 restore_visible=2 restore_originally_hidden=0 original_focus=true"
    );
}

/// Issue #120 actual AppKit object mapping for image role and alternate text.
/// Creates one retained NSObject subclass, without an application or window.
pub fn image_role_contract() -> usize {
    use crate::accessibility::NativeAccessibilityElement;
    use crate::shared::Shared;
    use crate::{
        AccessibilityKey, AccessibilityNode, AccessibilityRole, Event, Window, WindowHandler,
    };
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2_foundation::NSString;

    struct Noop;
    impl WindowHandler for Noop {
        fn handle(&mut self, _: Event, _: &mut Window) {}
    }

    let mtm = MainThreadMarker::new().expect("Image probe main thread");
    let shared = Shared::new(mtm, Box::new(Noop));
    let key = AccessibilityKey {
        component: 120,
        part: None,
    };
    let element = NativeAccessibilityElement::new(mtm, &shared, key);
    shared
        .accessibility_elements
        .borrow_mut()
        .insert(key, element.clone());
    let node = AccessibilityNode {
        key,
        parent: None,
        role: AccessibilityRole::Image,
        frame: crate::Rect {
            origin: crate::Point::default(),
            size: crate::Size {
                width: 24.,
                height: 16.,
            },
        },
        label: "Alt text".into(),
        value: None,
        description: None,
        enabled: false,
        focused: false,
        selected: false,
        expanded: None,
        invalid: false,
        required: false,
        text_selection: None,
        read_only: false,
        can_show_menu: false,
    };
    assert!(crate::accessibility::validate_accessibility_nodes(
        std::slice::from_ref(&node)
    ));
    *shared.accessibility_nodes.borrow_mut() = vec![node];

    let role: Retained<NSString> = unsafe { msg_send![&*element, accessibilityRole] };
    assert_eq!(&*role, unsafe { objc2_app_kit::NSAccessibilityImageRole });
    let label: Retained<NSString> = unsafe { msg_send![&*element, accessibilityLabel] };
    assert_eq!(label.to_string(), "Alt text");
    let is_element: bool = unsafe { msg_send![&*element, isAccessibilityElement] };
    assert!(is_element);
    shared.finish();
    3
}

/// Issue #103 actual AppKit object mapping for the original Splitter role.
/// Queries a real NSObject subclass with a hidden real window dispatch owner.
/// Never shows or activates the window or asks VoiceOver to speak.
pub fn splitter_role_contract() -> usize {
    use crate::accessibility::NativeAccessibilityElement;
    use crate::shared::Shared;
    use crate::{
        AccessibilityAction, AccessibilityKey, AccessibilityNode, AccessibilityRange,
        AccessibilityRole, Event, Window, WindowHandler,
    };
    use objc2::rc::Retained;
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSNumber, NSString};

    struct Recorder(std::rc::Rc<std::cell::RefCell<Vec<Event>>>);
    impl WindowHandler for Recorder {
        fn handle(&mut self, event: Event, _: &mut Window) {
            self.0.borrow_mut().push(event);
        }
    }

    let mtm = MainThreadMarker::new().expect("Splitter probe main thread");
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let shared = Shared::new(mtm, Box::new(Recorder(events.clone())));
    // Enabled native actions use the production WindowHandler dispatch, which
    // requires actual Window objects. Preserve that dependency without taking
    // desktop focus; the old object-only fixture panicked before dispatch.
    use objc2::MainThreadOnly;
    use objc2_app_kit::{NSApplicationActivationPolicy, NSBackingStoreType, NSWindowStyleMask};
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    let rect = objc2_foundation::NSRect::new(NSPoint::new(0., 0.), NSSize::new(160., 80.));
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            NSWindowStyleMask::empty(),
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    let view = crate::view::TekesView::new(mtm, shared.clone(), rect);
    window.setContentView(Some(&view));
    shared.set_objects(crate::shared::Objects {
        window: window.clone(),
        view,
    });
    shared.ready.set(true);
    assert!(!window.isVisible());

    let key = AccessibilityKey {
        component: 103,
        part: Some(4),
    };
    let element = NativeAccessibilityElement::new(mtm, &shared, key);
    shared
        .accessibility_elements
        .borrow_mut()
        .insert(key, element.clone());
    let node = AccessibilityNode {
        key,
        parent: None,
        role: AccessibilityRole::Splitter(AccessibilityRange::new(0.1, 0.9).unwrap()),
        frame: crate::Rect {
            origin: crate::Point { x: 80.0, y: 8.0 },
            size: crate::Size {
                width: 1.0,
                height: 72.0,
            },
        },
        label: "Split pane divider".into(),
        value: Some("0.625".into()),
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
    };
    assert!(crate::accessibility::validate_accessibility_nodes(
        std::slice::from_ref(&node)
    ));
    *shared.accessibility_nodes.borrow_mut() = vec![node];

    let role: Retained<NSString> = unsafe { msg_send![&*element, accessibilityRole] };
    assert_eq!(&*role, unsafe {
        objc2_app_kit::NSAccessibilitySplitterRole
    });
    let label: Retained<NSString> = unsafe { msg_send![&*element, accessibilityLabel] };
    assert_eq!(label.to_string(), "Split pane divider");
    let value: Retained<NSNumber> = unsafe { msg_send![&*element, accessibilityValue] };
    assert!((value.as_f64() - 0.625).abs() < f64::EPSILON);
    let minimum: Option<Retained<NSNumber>> =
        unsafe { msg_send![&*element, accessibilityMinValue] };
    let maximum: Option<Retained<NSNumber>> =
        unsafe { msg_send![&*element, accessibilityMaxValue] };
    assert!((minimum.unwrap().as_f64() - 0.1).abs() < f64::EPSILON);
    assert!((maximum.unwrap().as_f64() - 0.9).abs() < f64::EPSILON);
    let is_element: bool = unsafe { msg_send![&*element, isAccessibilityElement] };
    assert!(is_element);
    let increment_allowed: bool = unsafe {
        msg_send![&*element, isAccessibilitySelectorAllowed: sel!(accessibilityPerformIncrement)]
    };
    assert!(increment_allowed);
    let decrement_allowed: bool = unsafe {
        msg_send![&*element, isAccessibilitySelectorAllowed: sel!(accessibilityPerformDecrement)]
    };
    assert!(decrement_allowed);
    let incremented: bool = unsafe { msg_send![&*element, accessibilityPerformIncrement] };
    let decremented: bool = unsafe { msg_send![&*element, accessibilityPerformDecrement] };
    assert!(incremented && decremented);
    assert_eq!(
        *events.borrow(),
        vec![
            Event::Accessibility {
                target: key,
                action: AccessibilityAction::Increment,
            },
            Event::Accessibility {
                target: key,
                action: AccessibilityAction::Decrement,
            },
        ],
        "native actions must dispatch the exact splitter key in order"
    );

    let setter_allowed: bool = unsafe {
        msg_send![&*element, isAccessibilitySelectorAllowed: sel!(setAccessibilityValue:)]
    };
    assert!(setter_allowed);
    let next_value = NSNumber::new_f64(0.75);
    let _: () = unsafe { msg_send![&*element, setAccessibilityValue: &*next_value] };
    assert_eq!(
        events.borrow().last(),
        Some(&Event::Accessibility {
            target: key,
            action: AccessibilityAction::SetValue("0.75".into()),
        })
    );
    assert_eq!(events.borrow().len(), 3);

    let mut disabled = shared.accessibility_nodes.borrow()[0].clone();
    disabled.enabled = false;
    *shared.accessibility_nodes.borrow_mut() = vec![disabled];
    let increment_allowed: bool = unsafe {
        msg_send![&*element, isAccessibilitySelectorAllowed: sel!(accessibilityPerformIncrement)]
    };
    assert!(!increment_allowed);
    let incremented: bool = unsafe { msg_send![&*element, accessibilityPerformIncrement] };
    assert!(!incremented);

    let mut read_only = shared.accessibility_nodes.borrow()[0].clone();
    read_only.enabled = true;
    read_only.read_only = true;
    *shared.accessibility_nodes.borrow_mut() = vec![read_only];
    let decrement_allowed: bool = unsafe {
        msg_send![&*element, isAccessibilitySelectorAllowed: sel!(accessibilityPerformDecrement)]
    };
    assert!(!decrement_allowed);
    let decremented: bool = unsafe { msg_send![&*element, accessibilityPerformDecrement] };
    assert!(!decremented);
    assert_eq!(events.borrow().len(), 3, "refused actions emit no events");
    shared.finish();
    18
}

#[path = "combo_native_contract.rs"]
mod combo_native_contract;
#[doc(hidden)]
pub use combo_native_contract::combo_text_role_contract;

/// No windows or desktop input: verify replacement keeps AppKit-owned objects.
#[doc(hidden)]
pub fn window_menu_replacement_contract() {
    use crate::{CommandId, Menu, MenuBar, MenuCommand, MenuItem};
    use objc2::{rc::Retained, runtime::AnyObject};
    use objc2_foundation::NSObject;
    let mtm = MainThreadMarker::new().expect("menu probe must run on main thread");
    let app = NSApplication::sharedApplication(mtm);
    let old_main = app.mainMenu();
    let old_windows = app.windowsMenu();
    let target = NSObject::new();
    let target: &AnyObject = target.as_ref();
    let bar = |id| MenuBar {
        menus: vec![Menu::new(
            "Engine",
            vec![MenuItem::Command(MenuCommand::new("Action", CommandId(id)))],
        )],
    };
    crate::menu_build::install(mtm, "Probe", &bar(41), &[], target, None);
    let main = app.mainMenu().unwrap();
    let application = main.itemAtIndex(0).unwrap();
    let native_about = application.submenu().unwrap().itemAtIndex(0).unwrap();
    assert_eq!(
        native_about.action(),
        Some(objc2::sel!(orderFrontStandardAboutPanel:))
    );
    assert!(native_about.target().is_none());
    let file_item = main.itemAtIndex(1).unwrap();
    assert_eq!(file_item.title().to_string(), "File");
    let edit_item = main.itemAtIndex(2).unwrap();
    assert_eq!(edit_item.title().to_string(), "Edit");
    let edit_actions: Vec<_> = edit_item
        .submenu()
        .unwrap()
        .itemArray()
        .iter()
        .filter(|item| !item.isSeparatorItem())
        .map(|item| (item.title().to_string(), item.action()))
        .collect();
    assert_eq!(
        edit_actions,
        vec![
            ("Undo".to_owned(), Some(objc2::sel!(undo:))),
            ("Redo".to_owned(), Some(objc2::sel!(redo:))),
            ("Cut".to_owned(), Some(objc2::sel!(cut:))),
            ("Copy".to_owned(), Some(objc2::sel!(copy:))),
            ("Paste".to_owned(), Some(objc2::sel!(paste:))),
            (
                "Paste and Match Style".to_owned(),
                Some(objc2::sel!(pasteAsPlainText:))
            ),
            ("Delete".to_owned(), Some(objc2::sel!(delete:))),
            ("Select All".to_owned(), Some(objc2::sel!(selectAll:))),
        ]
    );
    let window = main.itemAtIndex(4).unwrap();
    let window_menu = app.windowsMenu().unwrap();
    crate::menu_build::replace_engine_menus(mtm, &bar(42), &[], target).unwrap();
    assert_eq!(
        Retained::as_ptr(&main),
        Retained::as_ptr(&app.mainMenu().unwrap())
    );
    assert_eq!(
        Retained::as_ptr(&application),
        Retained::as_ptr(&main.itemAtIndex(0).unwrap())
    );
    assert_eq!(
        Retained::as_ptr(&file_item),
        Retained::as_ptr(&main.itemAtIndex(1).unwrap())
    );
    assert_eq!(
        Retained::as_ptr(&edit_item),
        Retained::as_ptr(&main.itemAtIndex(2).unwrap())
    );
    assert_eq!(
        Retained::as_ptr(&window),
        Retained::as_ptr(&main.itemAtIndex(4).unwrap())
    );
    assert_eq!(
        Retained::as_ptr(&window_menu),
        Retained::as_ptr(&app.windowsMenu().unwrap())
    );
    assert!(!crate::menu_build::set_command_checked(
        mtm,
        CommandId(41),
        true
    ));
    let command = main
        .itemAtIndex(3)
        .unwrap()
        .submenu()
        .unwrap()
        .itemAtIndex(0)
        .unwrap();
    assert_eq!(command.tag(), 42);
    assert_eq!(command.action(), Some(crate::menu_build::command_action()));
    assert_eq!(
        command
            .target()
            .as_deref()
            .map(|value| value as *const AnyObject),
        Some(target as *const AnyObject)
    );
    crate::menu_build::replace_engine_menus(mtm, &MenuBar::default(), &[], target).unwrap();
    assert_eq!(main.numberOfItems(), 4);
    assert_eq!(
        Retained::as_ptr(&window),
        Retained::as_ptr(&main.itemAtIndex(3).unwrap())
    );
    let about = MenuCommand::new("关于 Probe", CommandId(43));
    crate::menu_build::install(mtm, "Probe", &bar(41), &[], target, Some(&about));
    let main = app.mainMenu().unwrap();
    let menu = main.itemAtIndex(0).unwrap().submenu().unwrap();
    let item = menu.itemAtIndex(0).unwrap();
    assert_eq!(item.title().to_string(), "关于 Probe");
    assert_eq!(item.action(), Some(crate::menu_build::command_action()));
    assert_eq!(item.tag(), 43);
    assert!(crate::menu_build::replace_engine_menus(mtm, &bar(43), &[], target).is_err());
    assert!(crate::menu_build::set_command_checked(
        mtm,
        CommandId(41),
        true
    ));
    let mut settings = bar(42);
    settings.menus[0].application_menu = true;
    crate::menu_build::replace_engine_menus(mtm, &settings, &[], target).unwrap();
    assert_eq!(menu.itemAtIndex(2).unwrap().tag(), 42);
    // Explicit file_items populate the single standard File menu while custom
    // menus titled "File" / "文件" stay separate top-level menus.
    let custom_menus = MenuBar {
        menus: vec![
            Menu {
                title: "File".to_owned(),
                items: vec![MenuItem::Command(MenuCommand::new(
                    "Custom A",
                    CommandId(51),
                ))],
                application_menu: false,
            },
            Menu {
                title: "文件".to_owned(),
                items: vec![MenuItem::Command(MenuCommand::new(
                    "自定义 B",
                    CommandId(52),
                ))],
                application_menu: false,
            },
        ],
    };
    let file_items = vec![MenuItem::Command(MenuCommand::new("Save", CommandId(50)))];
    crate::menu_build::replace_engine_menus(mtm, &custom_menus, &file_items, target).unwrap();
    assert_eq!(main.itemAtIndex(1).unwrap().title().to_string(), "File");
    let std_file = main.itemAtIndex(1).unwrap().submenu().unwrap();
    assert!(
        std_file
            .itemArray()
            .iter()
            .any(|entry| entry.tag() == 50 && entry.title().to_string() == "Save")
    );
    assert_eq!(main.itemAtIndex(3).unwrap().title().to_string(), "File");
    assert_eq!(main.itemAtIndex(4).unwrap().title().to_string(), "文件");
    // Localized title update mutates only the explicit file item, not the standard File title.
    let zh_file_items = vec![MenuItem::Command(MenuCommand::new("保存", CommandId(50)))];
    crate::menu_build::update_titles(mtm, &custom_menus, &zh_file_items);
    assert_eq!(main.itemAtIndex(1).unwrap().title().to_string(), "File");
    assert!(
        std_file
            .itemArray()
            .iter()
            .any(|entry| entry.tag() == 50 && entry.title().to_string() == "保存")
    );
    assert_eq!(main.itemAtIndex(3).unwrap().title().to_string(), "File");
    crate::menu_build::replace_engine_menus(mtm, &MenuBar::default(), &[], target).unwrap();
    assert!(!std_file.itemArray().iter().any(|entry| entry.tag() == 50));
    assert_eq!(
        Retained::as_ptr(&item),
        Retained::as_ptr(&menu.itemAtIndex(0).unwrap())
    );
    assert_eq!(item.title().to_string(), "关于 Probe");
    assert_eq!(
        menu.itemArray()
            .iter()
            .filter(
                |entry| entry.action() == Some(crate::menu_build::command_action())
                    || entry.action() == Some(objc2::sel!(orderFrontStandardAboutPanel:))
            )
            .count(),
        1
    );
    assert!(item.target().is_some());
    crate::menu_build::detach_target(mtm, target);
    assert!(item.target().is_none());
    app.setMainMenu(old_main.as_deref());
    app.setWindowsMenu(old_windows.as_deref());
}

/// Real AppKit window/app lifecycle contract (`⌘W`, red close, Dock `Reopen`,
/// `⌘N`, auxiliary window focus isolation, dormant idle gating, and `⌘Q`).
#[doc(hidden)]
pub fn app_lifecycle_contract() {
    use crate::{
        AccessibilityKey, AccessibilityNode, AccessibilityRole, App, AppConfig, CommandId, Event,
        Menu, MenuBar, MenuCommand, MenuItem, Point, Rect, Size, WakeResult, Window, WindowConfig,
        WindowHandler, WindowWake,
    };
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    struct AuxHandler {
        closed: Rc<Cell<bool>>,
        dropped: Rc<Cell<usize>>,
    }
    impl Drop for AuxHandler {
        fn drop(&mut self) {
            self.dropped.set(self.dropped.get() + 1);
        }
    }
    impl WindowHandler for AuxHandler {
        fn handle(&mut self, event: Event, w: &mut Window) {
            if matches!(event, Event::CloseRequested) {
                self.closed.set(true);
                w.close();
            }
        }
    }

    struct PrimaryState {
        has_tab: Cell<bool>,
        allow_quit: Cell<bool>,
        close_shortcut_calls: Cell<usize>,
        close_requested_while_tab: Cell<usize>,
        quit_requested_calls: Cell<usize>,
        redraws_before_reopen: Cell<u64>,
        redraws_after_reopen: Cell<u64>,
        focus_events: RefCell<Vec<bool>>,
        wake_events: Arc<AtomicUsize>,
        dormant_ready: Arc<AtomicBool>,
        redraws_while_dormant: Cell<usize>,
        wake_slot: Arc<Mutex<Option<WindowWake>>>,
        aux_closed: Rc<Cell<bool>>,
        aux_drops: Rc<Cell<usize>>,
        aux_weak_window: RefCell<Option<objc2::rc::Weak<NSWindow>>>,
        aux_weak_view: RefCell<Option<objc2::rc::Weak<crate::view::TekesView>>>,
        primary_weak_window: RefCell<Option<objc2::rc::Weak<NSWindow>>>,
        primary_weak_view: RefCell<Option<objc2::rc::Weak<crate::view::TekesView>>>,
        script: RefCell<Option<Vec<(u64, Action)>>>,
        ax_verified_after_reopen: Cell<bool>,
        dropped: Cell<usize>,
    }

    struct PrimaryHandler {
        state: Rc<PrimaryState>,
    }
    impl Drop for PrimaryHandler {
        fn drop(&mut self) {
            self.state.dropped.set(self.state.dropped.get() + 1);
        }
    }
    impl PrimaryHandler {
        fn publish_ax(w: &Window) {
            let node = AccessibilityNode {
                key: AccessibilityKey {
                    component: 1,
                    part: None,
                },
                parent: None,
                role: AccessibilityRole::Button,
                frame: Rect {
                    origin: Point { x: 16., y: 16. },
                    size: Size {
                        width: 120.,
                        height: 36.,
                    },
                },
                label: "Lifecycle Button".into(),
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
            };
            w.set_accessibility_nodes(vec![node]);
        }
    }
    fn assert_rearm_enabled(expected: bool) {
        let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
        let menu = app
            .mainMenu()
            .unwrap()
            .itemAtIndex(3)
            .unwrap()
            .submenu()
            .unwrap();
        menu.update();
        let item = menu
            .itemArray()
            .iter()
            .find(|item| item.tag() == 9002)
            .unwrap();
        assert_eq!(item.isEnabled(), expected, "Re-arm Tab availability");
    }

    impl WindowHandler for PrimaryHandler {
        fn command_enabled(&self, id: CommandId) -> bool {
            id != CommandId(9002) || !self.state.has_tab.get()
        }

        fn allows_app_quit(&self) -> bool {
            self.state.allow_quit.get()
        }

        fn close_menu_title(&self) -> Option<&'static str> {
            self.state.has_tab.get().then_some("Close Tab")
        }

        fn handle_close_shortcut(&mut self, w: &mut Window) -> bool {
            self.state
                .close_shortcut_calls
                .set(self.state.close_shortcut_calls.get() + 1);
            if self.state.has_tab.get() {
                self.state.has_tab.set(false);
                w.request_redraw();
                true
            } else {
                false
            }
        }

        fn handle(&mut self, event: Event, w: &mut Window) {
            match event {
                Event::Created => {
                    w.set_new_window_command(Some(CommandId(9001)));
                    *self.state.wake_slot.lock().unwrap() = Some(w.wake_proxy());
                    Self::publish_ax(w);
                    w.set_animating(true);
                    if let Some(objects) =
                        crate::app::primary_window_shared().and_then(|s| s.objects())
                    {
                        *self.state.primary_weak_window.borrow_mut() =
                            Some(objc2::rc::Weak::from_retained(&objects.window));
                        *self.state.primary_weak_view.borrow_mut() =
                            Some(objc2::rc::Weak::from_retained(&objects.view));
                    }
                    if let Some(steps) = self.state.script.borrow_mut().take() {
                        run_script(steps);
                    }
                }
                Event::Redraw | Event::AnimationFrame(_) => {
                    let is_dormant =
                        crate::app::primary_window_shared().is_some_and(|s| s.dormant.get());
                    if is_dormant {
                        self.state
                            .redraws_while_dormant
                            .set(self.state.redraws_while_dormant.get() + 1);
                    } else if self.state.dormant_ready.load(Ordering::Acquire) {
                        self.state.redraws_after_reopen.set(w.redraw_count());
                        Self::publish_ax(w);
                    } else {
                        self.state.redraws_before_reopen.set(w.redraw_count());
                        Self::publish_ax(w);
                    }
                }
                Event::Wake => {
                    self.state.wake_events.fetch_add(1, Ordering::AcqRel);
                    Self::publish_ax(w);
                    w.request_redraw();
                }
                Event::Focus(focused) => {
                    self.state.focus_events.borrow_mut().push(focused);
                }
                Event::CloseRequested => {
                    if self.state.has_tab.get() {
                        self.state
                            .close_requested_while_tab
                            .set(self.state.close_requested_while_tab.get() + 1);
                    }
                    let arm_dormant_test = !self.state.has_tab.get()
                        && !self.state.dormant_ready.load(Ordering::Acquire);
                    w.close();
                    if arm_dormant_test {
                        self.state.dormant_ready.store(true, Ordering::Release);
                    }
                }
                Event::QuitRequested => {
                    self.state
                        .quit_requested_calls
                        .set(self.state.quit_requested_calls.get() + 1);
                }
                Event::Command(CommandId(9001)) => {
                    let handle = w.open_window(
                        WindowConfig {
                            title: "Lifecycle Auxiliary".into(),
                            size: Size {
                                width: 280.,
                                height: 180.,
                            },
                            ..Default::default()
                        },
                        AuxHandler {
                            closed: self.state.aux_closed.clone(),
                            dropped: self.state.aux_drops.clone(),
                        },
                    );
                    let objects = handle.shared.objects().expect("aux window objects");
                    *self.state.aux_weak_window.borrow_mut() =
                        Some(objc2::rc::Weak::from_retained(&objects.window));
                    *self.state.aux_weak_view.borrow_mut() =
                        Some(objc2::rc::Weak::from_retained(&objects.view));
                    drop(objects);
                    drop(handle);
                }
                Event::Command(CommandId(9002)) => {
                    assert!(
                        !self.state.has_tab.replace(true),
                        "disabled action delivered"
                    );
                    w.request_redraw();
                }
                Event::Command(CommandId(9003)) => {
                    self.state.allow_quit.set(true);
                }
                Event::Command(CommandId(9004)) => {
                    // Menu validation synchronously re-entering a handler
                    // must not enable commands against an incomplete state.
                    assert_rearm_enabled(false);
                    Self::publish_ax(w);
                    assert_eq!(
                        w.accessibility_nodes().len(),
                        1,
                        "reopened window must publish AX nodes again"
                    );
                    assert_eq!(
                        self.state.wake_events.load(Ordering::Acquire),
                        1,
                        "queued Wake must be delivered after Reopen"
                    );
                    self.state.ax_verified_after_reopen.set(true);
                }
                Event::Command(CommandId(9005)) => {
                    assert!(
                        self.state.aux_closed.get(),
                        "auxiliary window must close on ⌘W"
                    );
                    assert_eq!(
                        self.state.aux_drops.get(),
                        1,
                        "auxiliary handler must drop once on permanent close"
                    );
                    let w_ref = self.state.aux_weak_window.borrow();
                    let v_ref = self.state.aux_weak_view.borrow();
                    assert!(
                        w_ref.as_ref().expect("aux weak window").load().is_none(),
                        "closed auxiliary NSWindow must deallocate"
                    );
                    assert!(
                        v_ref.as_ref().expect("aux weak view").load().is_none(),
                        "closed auxiliary TekesView must deallocate"
                    );
                }
                _ => {}
            }
        }
    }

    let wake_events = Arc::new(AtomicUsize::new(0));
    let dormant_ready = Arc::new(AtomicBool::new(false));
    let wake_verified_dormant = Arc::new(AtomicBool::new(false));
    let wake_slot: Arc<Mutex<Option<WindowWake>>> = Arc::new(Mutex::new(None));

    let check_rearm = |enabled| {
        Action::Hook(SelftestHook(Arc::new(move || {
            assert_rearm_enabled(enabled)
        })))
    };
    let script = vec![
        (
            150,
            Action::ExpectLifecycle {
                label: "initial",
                primary_visible: Some(true),
                primary_dormant: Some(false),
                visible_windows: Some(1),
                close_menu_title: Some("Close Tab"),
                close_menu_enabled: Some(true),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        (
            260,
            Action::KeyEquivalent {
                chars: "w",
                key_code: 13,
                control: false,
                alt: false,
                shift: false,
                command: true,
            },
        ),
        (
            400,
            Action::ExpectLifecycle {
                label: "after_close_tab",
                primary_visible: Some(true),
                primary_dormant: Some(false),
                visible_windows: Some(1),
                close_menu_title: Some("Close Window"),
                close_menu_enabled: Some(true),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        (
            480,
            Action::KeyEquivalent {
                chars: "w",
                key_code: 13,
                control: false,
                alt: false,
                shift: false,
                command: true,
            },
        ),
        (600, Action::RedrawMark("dormant_start")),
        (
            920,
            Action::ExpectLifecycle {
                label: "while_dormant",
                primary_visible: Some(false),
                primary_dormant: Some(true),
                visible_windows: Some(0),
                close_menu_title: Some("Close Window"),
                close_menu_enabled: Some(false),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: Some("dormant_start"),
            },
        ),
        (960, Action::Reopen),
        (
            1120,
            Action::ExpectLifecycle {
                label: "after_dock_reopen",
                primary_visible: Some(true),
                primary_dormant: Some(false),
                visible_windows: Some(1),
                close_menu_title: Some("Close Window"),
                close_menu_enabled: Some(true),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        (1180, Action::MenuCommand(9004)),
        (1210, check_rearm(true)),
        (1240, Action::MenuCommand(9002)),
        (1270, check_rearm(false)),
        // Direct sendAction: bypasses AppKit validation.
        (1300, Action::MenuCommand(9002)),
        (
            1340,
            Action::ExpectLifecycle {
                label: "rearmed_tab",
                primary_visible: Some(true),
                primary_dormant: Some(false),
                visible_windows: Some(1),
                close_menu_title: Some("Close Tab"),
                close_menu_enabled: Some(true),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        (1420, Action::Close),
        (
            1540,
            Action::ExpectLifecycle {
                label: "after_red_close",
                primary_visible: Some(false),
                primary_dormant: Some(true),
                visible_windows: Some(0),
                close_menu_title: Some("Close Window"),
                close_menu_enabled: Some(false),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        (
            1600,
            Action::KeyEquivalent {
                chars: "n",
                key_code: 45,
                control: false,
                alt: false,
                shift: false,
                command: true,
            },
        ),
        (
            1760,
            Action::ExpectLifecycle {
                label: "after_cmd_n",
                primary_visible: Some(true),
                primary_dormant: Some(false),
                visible_windows: Some(1),
                close_menu_title: Some("Close Tab"),
                close_menu_enabled: Some(true),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        // The same standard shortcut that reopened the dormant main window
        // now routes to its registered command and creates an independent one.
        (
            1820,
            Action::KeyEquivalent {
                chars: "n",
                key_code: 45,
                control: false,
                alt: false,
                shift: false,
                command: true,
            },
        ),
        (
            1960,
            Action::ExpectLifecycle {
                label: "aux_open",
                primary_visible: Some(true),
                primary_dormant: Some(false),
                visible_windows: Some(2),
                close_menu_title: Some("Close Window"),
                close_menu_enabled: Some(true),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        // The auxiliary handler inherits default availability.
        (2000, check_rearm(true)),
        (
            2040,
            Action::KeyEquivalent {
                chars: "w",
                key_code: 13,
                control: false,
                alt: false,
                shift: false,
                command: true,
            },
        ),
        (
            2180,
            Action::ExpectLifecycle {
                label: "after_aux_cmd_w",
                primary_visible: Some(true),
                primary_dormant: Some(false),
                visible_windows: Some(1),
                close_menu_title: Some("Close Tab"),
                close_menu_enabled: Some(true),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        (2240, check_rearm(false)),
        (2600, Action::Log("drain-app-runloop".into())),
        (3100, Action::Log("drain-app-runloop".into())),
        (3200, Action::MenuCommand(9005)),
        (3260, Action::Quit),
        (
            3380,
            Action::ExpectLifecycle {
                label: "quit_blocked",
                primary_visible: Some(true),
                primary_dormant: Some(false),
                visible_windows: Some(1),
                close_menu_title: Some("Close Tab"),
                close_menu_enabled: Some(true),
                new_window_enabled: Some(true),
                redraws_delta_zero_since: None,
            },
        ),
        (3440, Action::MenuCommand(9003)),
        (3500, Action::Quit),
    ];

    let state = Rc::new(PrimaryState {
        has_tab: Cell::new(true),
        allow_quit: Cell::new(false),
        close_shortcut_calls: Cell::new(0),
        close_requested_while_tab: Cell::new(0),
        quit_requested_calls: Cell::new(0),
        redraws_before_reopen: Cell::new(0),
        redraws_after_reopen: Cell::new(0),
        focus_events: RefCell::new(Vec::new()),
        wake_events: wake_events.clone(),
        dormant_ready: dormant_ready.clone(),
        redraws_while_dormant: Cell::new(0),
        wake_slot: wake_slot.clone(),
        aux_closed: Rc::new(Cell::new(false)),
        aux_drops: Rc::new(Cell::new(0)),
        aux_weak_window: RefCell::new(None),
        aux_weak_view: RefCell::new(None),
        primary_weak_window: RefCell::new(None),
        primary_weak_view: RefCell::new(None),
        script: RefCell::new(Some(script)),
        ax_verified_after_reopen: Cell::new(false),
        dropped: Cell::new(0),
    });

    let wake_thread = {
        let dormant_ready = dormant_ready.clone();
        let wake_events = wake_events.clone();
        let wake_slot = wake_slot.clone();
        let wake_verified_dormant = wake_verified_dormant.clone();
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while !dormant_ready.load(Ordering::Acquire) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for dormant primary window"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_millis(120));
            assert_eq!(wake_events.load(Ordering::Acquire), 0);
            let wake = wake_slot
                .lock()
                .unwrap()
                .clone()
                .expect("primary Wake handle");
            assert_eq!(wake.wake(), WakeResult::Queued);
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(
                wake_events.load(Ordering::Acquire),
                0,
                "Wake while dormant must queue instead of dispatching immediately"
            );
            wake_verified_dormant.store(true, Ordering::Release);
        })
    };

    let menu_bar = MenuBar {
        menus: vec![Menu::new(
            "Lifecycle",
            vec![
                MenuItem::Command(MenuCommand::new("Open Aux", CommandId(9001))),
                MenuItem::Command(MenuCommand::new("Re-arm Tab", CommandId(9002))),
                MenuItem::Command(MenuCommand::new("Allow Quit", CommandId(9003))),
                MenuItem::Command(MenuCommand::new("Verify Aux Release", CommandId(9005))),
            ],
        )],
    };

    App::new(AppConfig {
        name: Some("TekesUI Lifecycle Probe".into()),
        quit_after_last_window_closed: false,
    })
    .with_about_command("About Lifecycle Probe", CommandId(9004))
    .run(
        WindowConfig {
            title: "TekesUI Lifecycle Primary".into(),
            size: Size {
                width: 420.,
                height: 280.,
            },
            ..Default::default()
        },
        menu_bar,
        PrimaryHandler {
            state: state.clone(),
        },
    );

    wake_thread.join().unwrap();
    assert!(wake_verified_dormant.load(Ordering::Acquire));
    assert_eq!(
        state.dropped.get(),
        1,
        "PrimaryHandler must drop once after App::run"
    );
    assert!(state.aux_closed.get(), "auxiliary window must close on ⌘W");
    assert_eq!(
        state.aux_drops.get(),
        1,
        "auxiliary handler must drop cleanly once"
    );
    objc2::rc::autoreleasepool(|_| {
        unsafe extern "C" {
            static kCFRunLoopDefaultMode: *const c_void;
            fn CFRunLoopRunInMode(
                mode: *const c_void,
                seconds: f64,
                return_after_source_handled: u8,
            ) -> i32;
        }
        unsafe {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, 0);
        }
    });
    assert!(
        state
            .primary_weak_window
            .borrow()
            .as_ref()
            .expect("primary weak window")
            .load()
            .is_none(),
        "primary NSWindow must deallocate after App::run"
    );
    if let Some(view) = state
        .primary_weak_view
        .borrow()
        .as_ref()
        .expect("primary weak view")
        .load()
    {
        let rc: usize = unsafe { objc2::msg_send![&*view, retainCount] };
        let has_win = view.window().is_some();
        let has_sup = unsafe { view.superview().is_some() };
        drop(view);
        panic!(
            "primary TekesView must deallocate after App::run (rc_after_load={rc}, has_window={has_win}, has_superview={has_sup})"
        );
    }
    assert!(
        state.ax_verified_after_reopen.get(),
        "reopened primary window must restore AX and Wake delivery"
    );
    assert_eq!(state.close_shortcut_calls.get(), 2);
    assert_eq!(state.close_requested_while_tab.get(), 1);
    assert_eq!(state.quit_requested_calls.get(), 1);
    assert_eq!(state.redraws_while_dormant.get(), 0);
    assert!(
        state.redraws_after_reopen.get() > state.redraws_before_reopen.get(),
        "reopened window must resume redraws"
    );
    assert!(state.focus_events.borrow().contains(&false));
    assert!(crate::app::windows().is_empty(), "all windows must retire");
    let wake = wake_slot.lock().unwrap().clone().unwrap();
    assert_eq!(wake.wake(), WakeResult::Closed);
    println!(
        "APP_LIFECYCLE_NATIVE_OK close_shortcuts={} red_close_preserves_tab={} wake_queued_and_delivered={} quit_blocked_then_exited=1 windows_remaining={}",
        state.close_shortcut_calls.get(),
        state.close_requested_while_tab.get(),
        wake_events.load(Ordering::Acquire),
        crate::app::windows().len()
    );
}

#[cfg(test)]
mod published_wait_tests {
    use super::*;

    #[test]
    fn published_wait_gate_timeout_prevents_late_claim_and_discards_without_click_or_panic() {
        let gate = PublishedWaitGate::new();
        assert_eq!(gate.phase(), PublishedWaitPhase::Pending);
        assert_eq!(gate.try_timeout(), Ok(()));
        assert_eq!(gate.phase(), PublishedWaitPhase::TimedOut);
        assert!(
            !gate.try_claim(),
            "timed-out step must never be claimed for late click"
        );

        let (tx, rx) = std::sync::mpsc::channel::<PublishedStepSignal>();
        drop(rx);
        PUBLISHED_STEP.with(|pending| {
            let mut slot = pending.borrow_mut();
            *slot = Some(PublishedStep {
                gate: Arc::clone(&gate),
                window: 42,
                action: Action::ClickPublished {
                    label: "Jump to latest",
                    secondary: false,
                },
                click_key: None,
                focus_guard: None,
                complete: tx,
            });
            if let Some(step) = slot.as_ref()
                && step.gate.phase() != PublishedWaitPhase::Pending
            {
                slot.take();
            }
            assert!(
                slot.is_none(),
                "stale timed-out wait must be pruned before arming or dispatching"
            );
        });
    }

    #[test]
    fn published_wait_gate_claim_wins_over_concurrent_timeout() {
        let gate = PublishedWaitGate::new();
        assert!(gate.try_claim());
        assert_eq!(gate.phase(), PublishedWaitPhase::Claimed);
        assert_eq!(gate.try_timeout(), Err(PublishedWaitPhase::Claimed));
        assert_eq!(gate.try_abandon(), Err(PublishedWaitPhase::Claimed));
    }

    #[test]
    fn published_wait_gate_window_close_abandons_pending_step() {
        let gate = PublishedWaitGate::new();
        assert_eq!(gate.try_abandon(), Ok(()));
        assert_eq!(gate.phase(), PublishedWaitPhase::Abandoned);
        assert!(!gate.try_claim());
        assert_eq!(gate.try_timeout(), Err(PublishedWaitPhase::Abandoned));
    }
}

#[cfg(test)]
mod text_focus_guard_tests {
    use super::*;
    use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize};

    fn focused_target() -> ActiveTextTarget {
        ActiveTextTarget {
            window_number: 128850,
            key: crate::AccessibilityKey {
                component: 75,
                part: None,
            },
            label: "输入消息".to_owned(),
        }
    }

    fn focused_snapshot(window_number: isize) -> TextInputTargetSnapshot {
        TextInputTargetSnapshot {
            app_active: true,
            key_window_number: Some(window_number),
            target_window_number: Some(window_number),
            target_window_key: true,
            target_window_visible: true,
            first_responder_is_view: true,
            has_active_text_input: true,
            selected_range: NSRange::new(27, 0),
            target_ax_present: true,
            target_ax_focused: true,
            target_ax_is_text_role: true,
            focused_ax_summary: vec![
                "TextArea(AccessibilityKey { component: 75, part: None }:\"输入消息\")".to_owned(),
            ],
        }
    }

    #[test]
    fn active_key_window_with_focused_composer_passes_target_and_state_validation() {
        let target = focused_target();
        let snap = focused_snapshot(target.window_number);
        assert_eq!(
            validate_text_input_target(
                "ExpectTextState",
                Some(&target),
                Some(target.window_number),
                &snap
            ),
            Ok(())
        );
        let text = "draft-preserved-across-swap";
        let len = text.encode_utf16().count();
        assert_eq!(
            validate_expected_text_state_values(
                text,
                &(len..len),
                &None,
                &(0..len),
                &(0..len),
                NSRange::new(len, 0),
                NSRange::new(isize::MAX as usize, 0),
                Some(text.to_owned()),
                Some(text.to_owned()),
                NSRange::new(0, len),
                NSRect::new(NSPoint::new(100.0, 20.0), NSSize::new(0.0, 16.0)),
                len,
            ),
            Ok(())
        );
    }

    #[test]
    fn external_focus_steal_with_nsnotfound_fails_with_expected_and_actual_state() {
        let target = focused_target();
        let mut snap = focused_snapshot(target.window_number);
        snap.app_active = false;
        snap.key_window_number = None;
        snap.target_window_key = false;
        snap.has_active_text_input = false;
        snap.selected_range = NSRange::new(isize::MAX as usize, 0);
        snap.target_ax_focused = false;
        snap.focused_ax_summary.clear();

        let err = validate_text_input_target(
            "ExpectTextState",
            Some(&target),
            Some(target.window_number),
            &snap,
        )
        .expect_err("focus loss must fail instead of treating NSNotFound as pass");
        assert!(err.contains("ExpectTextState"));
        assert!(err.contains("application is not active"));
        assert!(err.contains("selectedRange is NSNotFound"));
        assert!(err.contains("window=128850"));
        assert!(err.contains("输入消息"));
    }

    #[test]
    fn wrong_key_window_fails_target_validation() {
        let target = focused_target();
        let mut snap = focused_snapshot(target.window_number);
        snap.key_window_number = Some(999_999);
        snap.target_window_key = false;
        let err =
            validate_text_input_target("Text", Some(&target), Some(target.window_number), &snap)
                .expect_err("other key window must reject scripted input");
        assert!(err.contains("keyWindow does not match target window"));
    }

    #[test]
    fn active_window_with_unfocused_composer_or_missing_text_input_fails() {
        let target = focused_target();
        let mut snap = focused_snapshot(target.window_number);
        snap.has_active_text_input = false;
        snap.selected_range = NSRange::new(isize::MAX as usize, 0);
        snap.target_ax_focused = false;
        let err =
            validate_text_input_target("Text", Some(&target), Some(target.window_number), &snap)
                .expect_err("unfocused composer must fail even when window is active");
        assert!(err.contains("no active text_input owner"));
        assert!(err.contains("expected composer accessibility node is not focused"));
    }

    #[test]
    fn active_focused_composer_still_rejects_text_and_selection_mismatches() {
        let text = "draft-preserved-across-swap";
        let len = text.encode_utf16().count();
        let selection_err = validate_expected_text_state_values(
            text,
            &(len..len),
            &None,
            &(0..len),
            &(0..len),
            NSRange::new(len - 1, 0),
            NSRange::new(isize::MAX as usize, 0),
            Some(text.to_owned()),
            Some(text.to_owned()),
            NSRange::new(0, len),
            NSRect::new(NSPoint::new(100.0, 20.0), NSSize::new(0.0, 16.0)),
            len - 1,
        )
        .expect_err("genuine selection mismatch must fail");
        assert!(selection_err.contains("selection mismatch"));

        let text_err = validate_expected_text_state_values(
            text,
            &(len..len),
            &None,
            &(0..len),
            &(0..len),
            NSRange::new(len, 0),
            NSRange::new(isize::MAX as usize, 0),
            Some("wrong-text".to_owned()),
            Some("wrong-text".to_owned()),
            NSRange::new(0, len),
            NSRect::new(NSPoint::new(100.0, 20.0), NSSize::new(0.0, 16.0)),
            len,
        )
        .expect_err("genuine text mismatch must fail");
        assert!(text_err.contains("text mismatch"));
    }

    #[test]
    fn checked_step_timeout_wins_prevents_late_claim() {
        let gate = PublishedWaitGate::new();
        assert_eq!(gate.phase(), PublishedWaitPhase::Pending);
        assert_eq!(gate.try_timeout(), Ok(()));
        assert_eq!(gate.phase(), PublishedWaitPhase::TimedOut);
        assert!(
            !gate.try_claim(),
            "late checked step on main queue must skip execution after timeout"
        );
    }

    #[test]
    fn checked_step_claim_wins_forces_actual_result_resolution() {
        let gate = PublishedWaitGate::new();
        assert!(gate.try_claim());
        assert_eq!(gate.phase(), PublishedWaitPhase::Claimed);
        assert_eq!(
            gate.try_timeout(),
            Err(PublishedWaitPhase::Claimed),
            "background waiter must observe Claimed and wait for actual step completion"
        );
    }

    fn spawn_test_script(
        steps: Vec<(u64, &'static str)>,
        fail_on: Option<&'static str>,
        log: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
    ) -> PublishedScriptHandle {
        let failure = std::sync::Arc::new(std::sync::Mutex::new(None));
        let failure_bg = std::sync::Arc::clone(&failure);
        let stop = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let stop_bg = std::sync::Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            let mut last = 0u64;
            let mut recorded_err: Option<String> = None;
            for (t, name) in steps {
                let delay = Duration::from_millis(t.saturating_sub(last));
                if !delay.is_zero() {
                    let (lock, cv) = &*stop_bg;
                    if let Ok(guard) = lock.lock() {
                        let guard = cv
                            .wait_timeout_while(guard, delay, |stopped| !*stopped)
                            .map(|(g, _)| g)
                            .unwrap_or_else(|e| e.into_inner().0);
                        if *guard {
                            break;
                        }
                    }
                }
                last = t;
                log.lock().unwrap().push(name);
                if fail_on == Some(name) {
                    let msg = format!("step failed: {name}");
                    *failure_bg.lock().unwrap() = Some(msg.clone());
                    recorded_err = Some(msg);
                    break;
                }
            }
            match recorded_err {
                Some(err) => Err(err),
                None => Ok(()),
            }
        });
        PublishedScriptHandle {
            thread: Some(thread),
            failure,
            stop,
        }
    }

    #[test]
    fn published_script_wait_executes_delayed_steps_and_propagates_failure() {
        let log_ok = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let h_ok = spawn_test_script(
            vec![(0, "click"), (25, "text"), (50, "expect")],
            None,
            std::sync::Arc::clone(&log_ok),
        );
        assert_eq!(h_ok.wait(), Ok(()));
        assert_eq!(*log_ok.lock().unwrap(), vec!["click", "text", "expect"]);

        let log_err = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let h_err = spawn_test_script(
            vec![(0, "click"), (25, "text"), (50, "expect")],
            Some("text"),
            std::sync::Arc::clone(&log_err),
        );
        let err = h_err.wait().expect_err("delayed failure must propagate");
        assert!(err.contains("step failed: text"), "unexpected error: {err}");
        assert_eq!(*log_err.lock().unwrap(), vec!["click", "text"]);
    }

    #[test]
    fn published_script_finish_still_cancels_pending_delayed_steps() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let h = spawn_test_script(
            vec![(0, "click"), (200, "delayed")],
            None,
            std::sync::Arc::clone(&log),
        );
        assert_eq!(h.finish(), Ok(()));
        assert!(
            !log.lock().unwrap().contains(&"delayed"),
            "finish() must cancel pending delayed steps after App::run exits"
        );
    }
}

#[cfg(test)]
mod active_window_guard_tests {
    #[test]
    fn fixed_theme_never_reverts_to_system_and_unmatched_appearance_fails() {
        assert!(matches!(
            Action::fixed_window_theme(false),
            Action::WindowLight
        ));
        assert!(matches!(
            Action::fixed_window_theme(true),
            Action::WindowDark(true)
        ));
        for dark in [false, true] {
            assert!(check_theme_match(dark, Some(dark)).is_ok());
            for actual in [None, Some(!dark)] {
                assert!(
                    check_theme_match(dark, actual)
                        .unwrap_err()
                        .contains(THEME_MISMATCH)
                );
            }
        }
    }

    use super::*;

    fn active_snapshot(window_number: isize, epoch: u64) -> ActiveWindowSnapshot {
        ActiveWindowSnapshot {
            window_number: Some(window_number),
            key_window_number: Some(window_number),
            process_id: 4242,
            front_pid: Some(4242),
            frontmost: true,
            app_active: true,
            window_key: true,
            window_visible: true,
            window_closed_or_dormant: false,
            focus_loss_epoch: Some(epoch),
            pointer_epoch: Some(0),
        }
    }

    #[test]
    fn active_frontmost_key_window_arms_and_revalidates_lease() {
        let snap = active_snapshot(77, 3);
        let lease = validate_active_window_snapshot("ClickPublished(Model)", None, &snap)
            .expect("active window must arm lease");
        assert_eq!(
            lease,
            ActiveWindowLease {
                window_number: 77,
                focus_loss_epoch: 3,
                pointer_epoch: None,
            }
        );
        assert_eq!(
            validate_active_window_snapshot("Key(Down)", Some(lease), &snap),
            Ok(lease)
        );
        let guard = ActiveWindowGuard::new();
        let cloned = guard.clone();
        *guard.lease.lock().unwrap() = Some(lease);
        assert_eq!(cloned.current_lease(), Some(lease));
    }

    #[test]
    fn sustained_blur_reports_distinct_interrupted_error_code() {
        let lease = ActiveWindowLease {
            window_number: 77,
            focus_loss_epoch: 3,
            pointer_epoch: None,
        };
        let mut snap = active_snapshot(77, 4);
        snap.app_active = false;
        snap.frontmost = false;
        snap.front_pid = Some(9999);
        snap.window_key = false;
        snap.key_window_number = None;
        let err = validate_active_window_snapshot("Key(Down)", Some(lease), &snap)
            .expect_err("blurred window must abort immediately");
        assert!(is_active_window_interrupted_error(&err), "{err}");
        assert!(err.contains(ACTIVE_WINDOW_INTERRUPTED_CODE), "{err}");
        assert!(err.contains("application is not active"), "{err}");
        assert!(err.contains("application is not frontmost"), "{err}");
        assert!(err.contains("target window is not keyWindow"), "{err}");
        assert!(
            err.contains("transient focus loss or close event occurred"),
            "{err}"
        );
        assert!(err.contains("front_pid=Some(9999)"), "{err}");
    }

    #[test]
    fn transient_blur_and_return_to_same_window_still_interrupts() {
        let lease = ActiveWindowLease {
            window_number: 77,
            focus_loss_epoch: 3,
            pointer_epoch: None,
        };
        // Window is active, frontmost, key, and visible again, but epoch advanced.
        let snap = active_snapshot(77, 4);
        let err = validate_active_window_snapshot("Key(Return)", Some(lease), &snap)
            .expect_err("transient blur-and-return must not continue silently");
        assert!(is_active_window_interrupted_error(&err), "{err}");
        assert!(
            err.contains("transient focus loss or close event occurred"),
            "{err}"
        );
        assert!(err.contains("focus_loss_epoch=Some(3)"), "{err}");
        assert!(err.contains("focus_loss_epoch=Some(4)"), "{err}");
    }

    #[test]
    fn window_switch_or_missing_epoch_or_closed_window_interrupts() {
        let lease = ActiveWindowLease {
            window_number: 77,
            focus_loss_epoch: 3,
            pointer_epoch: None,
        };
        let mut switched = active_snapshot(88, 3);
        switched.key_window_number = Some(88);
        let err = validate_active_window_snapshot("ExpectPublishedLabel", Some(lease), &switched)
            .expect_err("different window must interrupt");
        assert!(is_active_window_interrupted_error(&err), "{err}");
        assert!(
            err.contains("target window disappeared or changed"),
            "{err}"
        );

        let mut other_key = active_snapshot(77, 3);
        other_key.key_window_number = Some(99);
        other_key.window_key = false;
        let err = validate_active_window_snapshot("Click", Some(lease), &other_key)
            .expect_err("key-window switch must interrupt");
        assert!(is_active_window_interrupted_error(&err), "{err}");
        assert!(
            err.contains("keyWindow does not match target window"),
            "{err}"
        );

        let mut closed = active_snapshot(77, 3);
        closed.window_closed_or_dormant = true;
        closed.window_visible = false;
        let err = validate_active_window_snapshot("InspectPublishedNodes", Some(lease), &closed)
            .expect_err("closed/dormant window must interrupt");
        assert!(is_active_window_interrupted_error(&err), "{err}");
        assert!(err.contains("target window is closed or dormant"), "{err}");

        let mut missing_epoch = active_snapshot(77, 3);
        missing_epoch.focus_loss_epoch = None;
        let err = validate_active_window_snapshot("ClickPublished", None, &missing_epoch)
            .expect_err("missing shared focus epoch must refuse to arm lease");
        assert!(is_active_window_interrupted_error(&err), "{err}");
        assert!(
            err.contains("target window focus-loss epoch unavailable"),
            "{err}"
        );
    }

    #[test]
    fn hover_guard_rejects_intervening_motion_even_after_return() {
        let mut snap = active_snapshot(77, 3);
        let mut lease = validate_active_window_snapshot("move", None, &snap).unwrap();
        lease.pointer_epoch = snap.pointer_epoch;
        assert_eq!(
            validate_active_window_snapshot("no drift", Some(lease), &snap),
            Ok(lease)
        );
        snap.pointer_epoch = Some(2);
        let err = validate_active_window_snapshot("capture", Some(lease), &snap).unwrap_err();
        assert!(err.contains(POINTER_INTERRUPTED_CODE));
        assert!(!is_active_window_interrupted_error(&err));
        assert!(is_input_interrupted_error(&err));
        snap.focus_loss_epoch = Some(4);
        let err = validate_active_window_snapshot("blur", Some(lease), &snap).unwrap_err();
        assert!(is_active_window_interrupted_error(&err));
        lease.pointer_epoch = None;
        snap.focus_loss_epoch = Some(3);
        assert!(validate_active_window_snapshot("after click", Some(lease), &snap).is_ok());
        assert!(step_arms_active_window_guard(&Action::MouseMove {
            x: 1.,
            y: 2.
        }));
        assert!(step_arms_active_window_guard(&Action::MouseExit));
    }

    #[test]
    fn menu_steps_arm_guard_while_setup_and_quit_do_not() {
        assert!(!step_arms_active_window_guard(&Action::ActivateApp));
        assert!(!step_arms_active_window_guard(&Action::Log("start".into())));
        assert!(!step_arms_active_window_guard(&Action::Capture {
            path: "/tmp/a.png".into(),
        }));
        assert!(!step_arms_active_window_guard(&Action::Quit));
        assert!(step_arms_active_window_guard(&Action::ClickPublished {
            label: "Model",
            secondary: false,
        }));
        assert!(step_arms_active_window_guard(&Action::Key {
            key_code: 125
        }));
        assert!(step_arms_active_window_guard(&Action::KeyCharacters {
            key_code: 36,
            chars: "\r",
        }));
        assert!(step_arms_active_window_guard(
            &Action::ExpectPublishedLabel {
                label: "Item",
                present: true,
            }
        ));
        assert!(step_arms_active_window_guard(
            &Action::InspectPublishedNodes(PublishedNodesHook(Arc::new(|_| {})),)
        ));
        assert!(step_arms_active_window_guard(&Action::WakeRedraw));
    }
}
