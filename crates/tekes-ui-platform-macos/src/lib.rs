//! macOS 平台层，基于 objc2 的 AppKit 绑定，不使用 winit。
//!
//! 负责窗口、事件泵、菜单和系统外观，向引擎投递规整的 [`Event`]；
//! NSTextInputClient 和剪贴板桥接只传递数据；文本及选区由 Rust 管理。
//! 与引擎之间只通过窄接口通信：[`App`]、[`WindowHandler`]、[`Window`]、[`Event`]，
//! 引擎不接触任何 objc2 类型。见章程第 4、8 节与 docs/platform-boundary.md。
//! 引擎不依赖这个 crate；这个 crate 也不依赖渲染层。
//!
//! 纯数据部分（事件、菜单描述、配置）不含平台代码，在任何平台上都能编译和单测。

pub mod accessibility;
pub mod config;
pub mod dialog;
pub mod event;
pub mod menu;
pub mod open_with;
pub mod pdf;
pub mod placement;
mod text_key;
mod wake;
pub use text_key::{TextKeyContext, TextKeyDisposition, TextKeyEvent};
pub use wake::{WakeResult, WindowWake};

pub use accessibility::{
    AccessibilityAction, AccessibilityGeometryLease, AccessibilityKey, AccessibilityNode,
    AccessibilityRange, AccessibilityRole, AccessibilitySortDirection, AccessibilityTextLayout,
    accept_accessibility_nodes, validate_accessibility_nodes,
    validate_accessibility_nodes_with_geometry,
};
pub use config::{
    AppConfig, ResolvedVibrancy, VibrancyBlendingMode, VibrancyMaterial, WindowConfig,
    WindowVibrancy,
};
pub use dialog::{
    DirectoryPickerOptions, pick_directory, pick_file, pick_files, pick_rgb, prompt_secret,
};
pub use event::{
    AnimationFrame, CursorIcon, CursorRegion, Event, ExternalInput, HapticFeedbackPattern,
    KeyEvent, KeyEventKind, Modifiers, MouseButton, MouseEvent, MouseEventKind, Point, Rgba,
    ScrollEvent, ScrollPhase, Size, TextEditCommand, TextInputState, Vec2,
};
pub use menu::{CommandId, KeyEquivalent, Menu, MenuBar, MenuCommand, MenuError, MenuItem};
pub use open_with::{
    LocalApplicationInfo, open_file_with_application, registered_applications_for_file,
};
pub use pdf::{PdfDocumentSummary, PdfRenderedPage, inspect_pdf_bytes, render_pdf_page_bytes};
pub use placement::{Layout, PlacementReport, Rect, ScreenChoice, ScreenInfo, WindowPlacement};

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod appearance;
#[cfg(target_os = "macos")]
mod external_input;
#[cfg(target_os = "macos")]
mod menu_build;
#[cfg(target_os = "macos")]
mod screens;
#[cfg(all(target_os = "macos", feature = "selftest"))]
#[doc(hidden)]
pub mod selftest;
#[cfg(target_os = "macos")]
mod shared;
#[cfg(target_os = "macos")]
mod view;

#[cfg(target_os = "macos")]
pub use app::{App, WindowHandle};
/// Prepare AppKit's shared `NSApplication` singleton and one-time `Regular`
/// activation policy on the main thread before entering [`App::run`].
///
/// Contract:
/// - Must be called on the main thread (panics otherwise).
/// - Idempotent; subsequent calls and [`App::run`] skip duplicate activation setup.
/// - Does **not** call `finishLaunching()`, create/show windows, or activate early.
#[cfg(target_os = "macos")]
pub fn prepare_application() {
    app::prepare_application();
}
/// Non-macOS no-op stub for [`prepare_application`].
#[cfg(not(target_os = "macos"))]
pub fn prepare_application() {}
#[cfg(target_os = "macos")]
pub use shared::{
    AccessibilityPublishTiming, Window, WindowHandler, read_clipboard_text, write_clipboard_text,
};

#[cfg(target_os = "macos")]
mod presentation;
#[cfg(target_os = "macos")]
pub use presentation::PresentedFrame;

/// Read the macOS host monotonic media time in seconds (`CACurrentMediaTime`).
#[cfg(target_os = "macos")]
pub fn current_media_time() -> f64 {
    objc2_quartz_core::CACurrentMediaTime()
}

/// Read the current macOS system accent color (`NSColor::controlAccentColor`)
/// converted safely to encoded sRGB [`Rgba`].
#[cfg(target_os = "macos")]
pub fn system_accent_color() -> Option<Rgba> {
    appearance::control_accent_color()
}

/// Non-macOS stub: returns `None` so callers fall back cleanly to the default palette.
#[cfg(not(target_os = "macos"))]
pub fn system_accent_color() -> Option<Rgba> {
    None
}

/// Read the first preferred macOS UI language tag from `NSLocale::preferredLanguages()`.
#[cfg(target_os = "macos")]
pub fn preferred_ui_language() -> Option<String> {
    appearance::preferred_ui_language()
}

/// Non-macOS stub: returns `None` so hosts fall back cleanly.
#[cfg(not(target_os = "macos"))]
pub fn preferred_ui_language() -> Option<String> {
    None
}

/// Read the current macOS Reduce Transparency accessibility preference.
#[cfg(target_os = "macos")]
pub fn reduce_transparency() -> bool {
    appearance::reduce_transparency()
}

/// Non-macOS stub: defaults to `false`.
#[cfg(not(target_os = "macos"))]
pub fn reduce_transparency() -> bool {
    false
}

/// Contain Rust panics at Objective-C / C FFI callback entrypoints so unwinding
/// never crosses foreign stack frames (which is undefined behavior).
#[cfg(target_os = "macos")]
pub(crate) fn ffi_boundary<R>(context: &'static str, f: impl FnOnce() -> R) -> R {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => value,
        Err(payload) => {
            let message = if let Some(s) = payload.downcast_ref::<&str>() {
                *s
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.as_str()
            } else {
                "non-string panic payload"
            };
            eprintln!("tekes-ui-platform-macos fatal panic in {context}: {message}");
            std::process::abort();
        }
    }
}
