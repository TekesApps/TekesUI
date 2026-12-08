//! Opt-in native context-menu AX focus probe. Opens one real window; no physical input or GPU submission.
//! Run only in an allocated native window. This is not a VoiceOver speech test.
#[cfg(all(target_os = "macos", feature = "selftest"))]
mod native {
    use objc2::{Message, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{MainThreadMarker, NSArray, NSNumber, NSString};
    use std::{
        cell::RefCell,
        ffi::c_void,
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };
    use tekes_ui_controls::composition::{
        Button, ComponentId, Content, ContentHost, MenuContent, MenuEntry, StackContent,
        TextFieldContent,
    };
    use tekes_ui_macos_bridge::{
        WindowContentAccessibilityExt,
        content_accessibility::{
            ContentAccessibilityOwner, ContentAccessibilitySnapshot, content_key,
        },
        coretext_host::CoreTextHost,
        dispatch_content_window_event_with_text,
    };
    use tekes_ui_platform_macos::{
        App, AppConfig, Event, MenuBar, Size, Window, WindowConfig, WindowHandler, selftest,
    };
    use tekes_ui_scene::{Rect, Scene};
    use tekes_ui_tokens::Theme;

    const TITLE: &str = "AX context menu focus probe";
    const ROOT: ComponentId = ComponentId(9500);
    const A: ComponentId = ComponentId(9501);
    const B: ComponentId = ComponentId(9502);
    const MENU_B: ComponentId = ComponentId(9503);
    const DRAFT: &str = "Draft belongs to A";

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> *mut c_void;
        fn AXObserverCreate(
            application: i32,
            callback: extern "C" fn(*mut c_void, *mut c_void, *const c_void, *mut c_void),
            out_observer: *mut *mut c_void,
        ) -> i32;
        fn AXObserverAddNotification(
            observer: *mut c_void,
            element: *mut c_void,
            notification: *const c_void,
            refcon: *mut c_void,
        ) -> i32;
        fn AXObserverGetRunLoopSource(observer: *mut c_void) -> *mut c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopGetMain() -> *mut c_void;
        fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
        fn CFRelease(cf: *const c_void);
    }

    extern "C" fn ax_observer_callback(
        _observer: *mut c_void,
        _element: *mut c_void,
        notification: *const c_void,
        refcon: *mut c_void,
    ) {
        if notification.is_null() || refcon.is_null() {
            return;
        }
        // SAFETY: HIServices delivers a valid CFStringRef (toll-free bridged to NSString)
        // and the Box-allocated AtomicUsize pointed to by `refcon` outlives `App::run`.
        let name = unsafe { &*notification.cast::<NSString>() }.to_string();
        if name == "AXFocusedUIElementChanged" {
            let counter = unsafe { &*refcon.cast::<AtomicUsize>() };
            counter.fetch_add(1, Ordering::SeqCst);
        }
    }

    struct FocusObserver {
        app_ax: *mut c_void,
        observer: *mut c_void,
        notifications: *mut AtomicUsize,
        active: bool,
    }

    impl FocusObserver {
        fn install() -> Self {
            let notifications = Box::into_raw(Box::new(AtomicUsize::new(0)));
            let pid = std::process::id() as i32;
            let mut observer: *mut c_void = std::ptr::null_mut();
            // SAFETY: Valid pid, callback pointer, and out pointer on main thread.
            let create_err = unsafe { AXObserverCreate(pid, ax_observer_callback, &mut observer) };
            if create_err != 0 || observer.is_null() {
                return Self {
                    app_ax: std::ptr::null_mut(),
                    observer: std::ptr::null_mut(),
                    notifications,
                    active: false,
                };
            }
            // SAFETY: Valid pid; returned AXUIElementRef is retained until Drop.
            let app_ax = unsafe { AXUIElementCreateApplication(pid) };
            let notif = NSString::from_str("AXFocusedUIElementChanged");
            // SAFETY: `observer`, `app_ax`, and `notif` are valid CF objects; `notifications` outlives Drop.
            let add_err = unsafe {
                AXObserverAddNotification(
                    observer,
                    app_ax,
                    (&raw const *notif).cast::<c_void>(),
                    notifications.cast::<c_void>(),
                )
            };
            if add_err != 0 {
                unsafe {
                    CFRelease(app_ax);
                    CFRelease(observer);
                }
                return Self {
                    app_ax: std::ptr::null_mut(),
                    observer: std::ptr::null_mut(),
                    notifications,
                    active: false,
                };
            }
            // SAFETY: Attaches observer's run-loop source to the main CFRunLoop.
            unsafe {
                let source = AXObserverGetRunLoopSource(observer);
                CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopDefaultMode);
            }
            Self {
                app_ax,
                observer,
                notifications,
                active: true,
            }
        }

        fn count(&self) -> usize {
            // SAFETY: `self.notifications` remains valid until Drop.
            unsafe { &*self.notifications }.load(Ordering::SeqCst)
        }
    }

    impl Drop for FocusObserver {
        fn drop(&mut self) {
            unsafe {
                if !self.app_ax.is_null() {
                    CFRelease(self.app_ax);
                }
                if !self.observer.is_null() {
                    CFRelease(self.observer);
                }
                drop(Box::from_raw(self.notifications));
            }
        }
    }

    fn build_host() -> ContentHost {
        let mut field = TextFieldContent::new("Draft A", DRAFT);
        field.set_selection(6, 13);
        let menu_b = MenuContent::context_menu(
            "Row actions",
            vec![
                MenuEntry::item("pin", "Pin"),
                MenuEntry::item("archive", "Archive"),
            ],
        )
        .unwrap();
        let mut host = ContentHost::new(Content::new(
            ROOT,
            StackContent::vertical(
                8.,
                vec![
                    Content::new(A, field),
                    Content::new(B, Button::new("Row B")),
                    Content::new(MENU_B, menu_b),
                ],
            ),
        ))
        .unwrap();
        host.bind_context_menu(B, MENU_B).unwrap();
        host
    }

    fn paint(host: &mut ContentHost, text: &mut CoreTextHost) {
        let frame = Rect::new(0., 0., 800., 600.);
        host.render(&mut Scene::new(), text, frame, frame, Theme::LIGHT.into())
            .unwrap();
    }

    fn children(node: &AnyObject) -> Retained<NSArray<AnyObject>> {
        unsafe { msg_send![node, accessibilityChildren] }
    }

    fn label(node: &AnyObject) -> String {
        let name: Retained<NSString> = unsafe { msg_send![node, accessibilityLabel] };
        name.to_string()
    }

    fn named(node: &AnyObject, target: &str) -> Option<Retained<AnyObject>> {
        for child in children(node).iter() {
            if label(&child) == target {
                return Some(child.retain());
            }
            if let Some(found) = named(&child, target) {
                return Some(found);
            }
        }
        None
    }

    fn focused_element(view: &AnyObject) -> Retained<AnyObject> {
        unsafe { msg_send![view, accessibilityFocusedUIElement] }
    }

    fn is_focused(node: &AnyObject) -> bool {
        unsafe { msg_send![node, isAccessibilityFocused] }
    }

    fn probe_view() -> Retained<AnyObject> {
        let mtm = MainThreadMarker::new().unwrap();
        let windows = NSApplication::sharedApplication(mtm).windows();
        let window = windows
            .iter()
            .find(|w| w.title().to_string() == TITLE)
            .expect("probe's actual window");
        let screen = window.screen().expect("probe window's actual screen");
        let key = NSString::from_str("NSScreenNumber");
        let id = screen
            .deviceDescription()
            .objectForKey(&key)
            .expect("screen device ID")
            .downcast::<NSNumber>()
            .expect("screen device ID is a number");
        println!("AX_CONTEXT_MENU_DISPLAY_ID={}", id.unsignedIntValue());
        window.contentView().unwrap().into()
    }

    struct ProbeState {
        host: ContentHost,
        text: CoreTextHost,
        observer: Option<FocusObserver>,
        last_notifications: usize,
        steps_verified: usize,
        completed: bool,
    }

    impl ProbeState {
        fn publish(&mut self, window: &Window) -> Retained<AnyObject> {
            paint(&mut self.host, &mut self.text);
            let snapshot = ContentAccessibilitySnapshot::from_host(&self.host).unwrap();
            assert!(window.set_content_accessibility_snapshot(snapshot));
            probe_view()
        }

        fn assert_draft_preserved(&self) {
            assert_eq!(self.host.focused(), Some(A));
            let field = self
                .host
                .get(A)
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap();
            assert_eq!(field.text(), DRAFT);
            assert_eq!(field.input().selection(), 6..13);
        }

        fn assert_single_native_focus(&mut self, expected_label: &str, expect_notification: bool) {
            self.assert_draft_preserved();
            let view = probe_view();
            let focused = focused_element(&view);
            assert_eq!(label(&focused), expected_label);
            let target = named(&view, expected_label).expect("expected focused native element");
            assert!(std::ptr::eq(&*focused, &*target));
            assert!(is_focused(&target));
            for other in ["Draft A", "Pin", "Archive"] {
                if other == expected_label {
                    continue;
                }
                if let Some(elem) = named(&view, other) {
                    assert!(
                        !is_focused(&elem),
                        "unexpected simultaneous native focus on {other} while {expected_label} is focused"
                    );
                }
            }
            if expect_notification {
                let observer = self.observer.as_ref().expect("observer installed");
                if observer.active {
                    let now = observer.count();
                    assert!(
                        now > self.last_notifications,
                        "expected AXFocusedUIElementChanged notification for {expected_label} (before={}, after={now})",
                        self.last_notifications
                    );
                    self.last_notifications = now;
                }
            }
            self.steps_verified += 1;
        }
    }

    thread_local! {
        static PROBE_STATE: RefCell<Option<Rc<RefCell<ProbeState>>>> = const { RefCell::new(None) };
    }

    struct Handler {
        state: Rc<RefCell<ProbeState>>,
    }

    impl WindowHandler for Handler {
        fn handle(&mut self, event: Event, window: &mut Window) {
            match event {
                Event::Created => {
                    let mut state = self.state.borrow_mut();
                    let observer = FocusObserver::install();
                    state.last_notifications = observer.count();
                    state.observer = Some(observer);
                    state.publish(window);
                    assert!(state.host.focus(Some(A), true));
                    state.publish(window);
                    state.assert_single_native_focus("Draft A", false);
                    let b_key = content_key(&state.host, B, None).expect("bound B key");
                    drop(state);

                    selftest::run_script(vec![
                        (
                            50,
                            selftest::Action::AXShowMenu {
                                component: b_key.component,
                            },
                        ),
                        (
                            200,
                            selftest::Action::Hook(selftest::SelftestHook(Arc::new(|| {
                                PROBE_STATE.with(|slot| {
                                    let guard = slot.borrow();
                                    let mut state = guard.as_ref().unwrap().borrow_mut();
                                    state.assert_single_native_focus("Pin", true);
                                });
                            }))),
                        ),
                        (250, selftest::Action::Key { key_code: 125 }),
                        (
                            400,
                            selftest::Action::Hook(selftest::SelftestHook(Arc::new(|| {
                                PROBE_STATE.with(|slot| {
                                    let guard = slot.borrow();
                                    let mut state = guard.as_ref().unwrap().borrow_mut();
                                    state.assert_single_native_focus("Archive", true);
                                });
                            }))),
                        ),
                        (450, selftest::Action::Key { key_code: 53 }),
                        (
                            600,
                            selftest::Action::Hook(selftest::SelftestHook(Arc::new(|| {
                                PROBE_STATE.with(|slot| {
                                    let guard = slot.borrow();
                                    let mut state = guard.as_ref().unwrap().borrow_mut();
                                    state.assert_single_native_focus("Draft A", true);
                                    let view = probe_view();
                                    assert!(named(&view, "Pin").is_none());
                                    assert!(named(&view, "Archive").is_none());
                                    state.completed = true;
                                });
                            }))),
                        ),
                        (650, selftest::Action::Close),
                    ]);
                }
                Event::Accessibility { target, action } => {
                    let mut state = self.state.borrow_mut();
                    let publication = window.content_accessibility_publication().unwrap();
                    let response = publication.dispatch(
                        ContentAccessibilityOwner(0),
                        &mut state.host,
                        target,
                        action,
                    );
                    assert!(response.consumed);
                    state.publish(window);
                }
                Event::CloseRequested => {
                    if self.state.borrow().completed {
                        window.close();
                    }
                }
                _ => {
                    let mut state = self.state.borrow_mut();
                    let ProbeState { host, text, .. } = &mut *state;
                    if let Some(response) =
                        dispatch_content_window_event_with_text(host, &event, window, text)
                            .unwrap()
                        && (response.consumed || response.changed || host.has_visual_changes())
                    {
                        state.publish(window);
                    }
                }
            }
        }
    }

    pub fn run() {
        let state = Rc::new(RefCell::new(ProbeState {
            host: build_host(),
            text: CoreTextHost::new().with_text_services(true),
            observer: None,
            last_notifications: 0,
            steps_verified: 0,
            completed: false,
        }));
        PROBE_STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));
        App::new(AppConfig {
            quit_after_last_window_closed: true,
            ..AppConfig::default()
        })
        .run(
            WindowConfig {
                title: TITLE.into(),
                size: Size {
                    width: 800.,
                    height: 600.,
                },
                ..Default::default()
            },
            MenuBar::default(),
            Handler {
                state: state.clone(),
            },
        );
        PROBE_STATE.with(|slot| {
            *slot.borrow_mut() = None;
        });
        let state = state.borrow();
        assert!(state.completed);
        assert_eq!(state.steps_verified, 4);
        let observer = state.observer.as_ref().unwrap();
        println!(
            "AX_CONTEXT_MENU_FOCUS_OK windows=1 steps=4 observer_active={} focus_notifications={} physical_input=0 gpu_submissions=0 voiceover_test=false",
            observer.active,
            observer.count()
        );
    }
}

#[cfg(all(target_os = "macos", feature = "selftest"))]
fn main() {
    native::run();
}

#[cfg(not(all(target_os = "macos", feature = "selftest")))]
fn main() {
    panic!("AX context menu focus probe requires macOS and selftest");
}
