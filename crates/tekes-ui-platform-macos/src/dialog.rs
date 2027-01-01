//! Native macOS file and color pickers and secure text entry.

use std::path::PathBuf;

// AppKit can deliver a second Escape to the presenting window after runModal
// returns. Match its original timestamp, never debounce a new Escape pressed
// after dismissal.
#[cfg(target_os = "macos")]
thread_local! {
    static LAST_MODAL: std::cell::Cell<Option<(isize, f64, f64)>> = const { std::cell::Cell::new(None) };
}

#[cfg(target_os = "macos")]
fn run_native_modal<T>(mtm: objc2::MainThreadMarker, run: impl FnOnce() -> T) -> T {
    let owner = objc2_app_kit::NSApplication::sharedApplication(mtm)
        .keyWindow()
        .map(|window| window.windowNumber());
    let clock = objc2_foundation::NSProcessInfo::processInfo();
    let start = clock.systemUptime();
    let response = run();
    let end = clock.systemUptime();
    LAST_MODAL.set(owner.map(|id| (id, start, end)));
    response
}

#[cfg(target_os = "macos")]
pub(crate) fn escape_from_native_modal(window: isize, timestamp: f64) -> bool {
    LAST_MODAL
        .get()
        .is_some_and(|(owner, start, end)| window == owner && (start..=end).contains(&timestamp))
}

/// Configuration for [`pick_directory`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryPickerOptions {
    pub prompt: Option<String>,
    pub title: Option<String>,
    pub initial_directory: Option<PathBuf>,
    pub can_create_directories: bool,
}

impl Default for DirectoryPickerOptions {
    fn default() -> Self {
        Self {
            prompt: Some("Choose".to_owned()),
            title: Some("Open Project Folder".to_owned()),
            initial_directory: None,
            can_create_directories: true,
        }
    }
}

/// Present the native macOS directory chooser (`NSOpenPanel`) on the main thread.
///
/// Returns `None` if cancelled or invoked off the AppKit main thread.
#[cfg(target_os = "macos")]
pub fn pick_directory(options: &DirectoryPickerOptions) -> Option<PathBuf> {
    pick_paths(options, true, false).into_iter().next()
}

/// Choose one existing file. Cancellation or a call off the main thread returns None.
#[cfg(target_os = "macos")]
pub fn pick_file(initial_dir: Option<&str>) -> Option<PathBuf> {
    pick_files_impl(initial_dir, false).into_iter().next()
}

/// Choose one or more files. Cancellation or an off-main-thread call returns an empty list.
#[cfg(target_os = "macos")]
pub fn pick_files(initial_dir: Option<&str>) -> Vec<PathBuf> {
    pick_files_impl(initial_dir, true)
}

#[cfg(target_os = "macos")]
fn pick_files_impl(initial_dir: Option<&str>, multiple: bool) -> Vec<PathBuf> {
    pick_paths(
        &DirectoryPickerOptions {
            prompt: None,
            title: None,
            initial_directory: initial_dir.map(PathBuf::from),
            can_create_directories: false,
        },
        false,
        multiple,
    )
}

#[cfg(target_os = "macos")]
fn pick_paths(options: &DirectoryPickerOptions, directory: bool, multiple: bool) -> Vec<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSString, NSURL};

    let Some(mtm) = MainThreadMarker::new() else {
        return vec![];
    };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(!directory);
    panel.setCanChooseDirectories(directory);
    panel.setAllowsMultipleSelection(multiple);
    panel.setCanCreateDirectories(options.can_create_directories);

    if let Some(prompt) = options.prompt.as_deref().filter(|s| !s.is_empty()) {
        let prompt_ns = NSString::from_str(prompt);
        panel.setPrompt(Some(&prompt_ns));
    }
    if let Some(title) = options.title.as_deref().filter(|s| !s.is_empty()) {
        let title_ns = NSString::from_str(title);
        panel.setTitle(Some(&title_ns));
    }
    if let Some(dir) = options.initial_directory.as_deref()
        && let Some(dir_str) = dir.to_str()
    {
        let dir_ns = NSString::from_str(dir_str);
        let url = NSURL::fileURLWithPath_isDirectory(&dir_ns, true);
        panel.setDirectoryURL(Some(&url));
    }

    if run_native_modal(mtm, || panel.runModal()) != NSModalResponseOK {
        return vec![];
    }
    panel
        .URLs()
        .iter()
        .filter_map(|url| url.path().map(|path| PathBuf::from(path.to_string())))
        .collect()
}

/// Non-macOS stub for cross-platform compilation and unit tests.
#[cfg(not(target_os = "macos"))]
pub fn pick_directory(_options: &DirectoryPickerOptions) -> Option<PathBuf> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn pick_file(_initial_dir: Option<&str>) -> Option<PathBuf> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn pick_files(_initial_dir: Option<&str>) -> Vec<PathBuf> {
    vec![]
}

/// Edit an opaque sRGB color in a native color well. Only confirmation
/// returns a value. Cancellation, a non-main-thread call or a color that
/// cannot be represented in sRGB leaves the caller's draft untouched.
#[cfg(target_os = "macos")]
pub fn pick_rgb(title: &str, initial: [u8; 3]) -> Option<[u8; 3]> {
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSAlert, NSAlertFirstButtonReturn, NSColor, NSColorPanel, NSColorSpace, NSColorWell,
        NSColorWellStyle,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    let mtm = MainThreadMarker::new()?;
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    let well = NSColorWell::initWithFrame(
        NSColorWell::alloc(mtm),
        NSRect::new(NSPoint::new(0., 0.), NSSize::new(160., 32.)),
    );
    if objc2::available!(macos = 13.0) {
        well.setColorWellStyle(NSColorWellStyle::Expanded);
    }
    if objc2::available!(macos = 14.0) {
        well.setSupportsAlpha(false);
    }
    let [r, g, b] = initial.map(|channel| f64::from(channel) / 255.);
    well.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.));
    alert.setAccessoryView(Some(&well));
    alert.addButtonWithTitle(&NSString::from_str("OK"));
    alert
        .addButtonWithTitle(&NSString::from_str("Cancel"))
        .setKeyEquivalent(&NSString::from_str("\u{1b}"));
    alert.window().setInitialFirstResponder(Some(&well));
    // AppKit shares the full color panel across wells and windows. Only
    // dismiss a panel that was opened for this dialog.
    let panel_visible = || {
        NSColorPanel::sharedColorPanelExists(mtm) && NSColorPanel::sharedColorPanel(mtm).isVisible()
    };
    let already_visible = panel_visible();
    let confirmed = run_native_modal(mtm, || alert.runModal()) == NSAlertFirstButtonReturn;
    well.deactivate();
    if !already_visible && panel_visible() {
        NSColorPanel::sharedColorPanel(mtm).orderOut(None);
    }
    if !confirmed {
        return None;
    }
    let color = well
        .color()
        .colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    Some(
        [
            color.redComponent(),
            color.greenComponent(),
            color.blueComponent(),
        ]
        .map(|channel| (channel.clamp(0., 1.) * 255.).round() as u8),
    )
}

#[cfg(not(target_os = "macos"))]
pub fn pick_rgb(_title: &str, _initial: [u8; 3]) -> Option<[u8; 3]> {
    None
}

/// Ask for a secret in a fresh native secure field without populating the
/// application's editor, undo history or draft. Only confirmation reads it.
/// The caller owns the returned plaintext and its storage policy.
#[cfg(target_os = "macos")]
pub fn prompt_secret(title: &str, message: &str) -> Option<String> {
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSSecureTextField};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    let mtm = MainThreadMarker::new()?;
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    let field = NSSecureTextField::initWithFrame(
        NSSecureTextField::alloc(mtm),
        NSRect::new(NSPoint::new(0., 0.), NSSize::new(320., 24.)),
    );
    alert.setAccessoryView(Some(&field));
    alert.addButtonWithTitle(&NSString::from_str("OK"));
    alert
        .addButtonWithTitle(&NSString::from_str("Cancel"))
        .setKeyEquivalent(&NSString::from_str("\u{1b}"));
    alert.window().setInitialFirstResponder(Some(&field));
    (run_native_modal(mtm, || alert.runModal()) == NSAlertFirstButtonReturn)
        .then(|| field.stringValue().to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn prompt_secret(_title: &str, _message: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn modal_escape_only_filters_events_generated_during_the_dialog_for_its_owner() {
        use super::{LAST_MODAL, escape_from_native_modal};
        LAST_MODAL.set(Some((17, 10.0, 12.0)));
        assert!(escape_from_native_modal(17, 11.99));
        assert!(!escape_from_native_modal(17, 12.001));
        assert!(!escape_from_native_modal(17, 9.999));
        assert!(!escape_from_native_modal(18, 11.99));
        LAST_MODAL.set(None);
        assert!(!escape_from_native_modal(17, 11.99));
    }

    use super::*;

    #[test]
    fn default_options_allow_creating_directories() {
        let opts = DirectoryPickerOptions::default();
        assert!(opts.can_create_directories);
        assert_eq!(opts.prompt.as_deref(), Some("Choose"));
        assert_eq!(opts.title.as_deref(), Some("Open Project Folder"));
        assert!(opts.initial_directory.is_none());
    }

    #[test]
    fn dialogs_return_none_off_main_thread() {
        std::thread::spawn(|| {
            assert!(pick_directory(&DirectoryPickerOptions::default()).is_none());
            assert!(pick_file(None).is_none());
            assert!(pick_files(None).is_empty());
            assert!(pick_rgb("Color", [12, 34, 56]).is_none());
            assert!(prompt_secret("Title", "Message").is_none());
        })
        .join()
        .expect("spawn thread");
    }
}
