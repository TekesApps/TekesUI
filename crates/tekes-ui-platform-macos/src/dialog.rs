//! Native macOS path pickers and secure text entry.

use std::path::PathBuf;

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
    pick_path(options, true)
}

/// Choose one existing file. Cancellation or a call off the main thread returns None.
#[cfg(target_os = "macos")]
pub fn pick_file(initial_dir: Option<&str>) -> Option<PathBuf> {
    pick_path(
        &DirectoryPickerOptions {
            prompt: None,
            title: None,
            initial_directory: initial_dir.map(PathBuf::from),
            can_create_directories: false,
        },
        false,
    )
}

#[cfg(target_os = "macos")]
fn pick_path(options: &DirectoryPickerOptions, directory: bool) -> Option<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSString, NSURL};

    let mtm = MainThreadMarker::new()?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(!directory);
    panel.setCanChooseDirectories(directory);
    panel.setAllowsMultipleSelection(false);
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

    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    let url = panel.URL()?;
    let path_ns = url.path()?;
    Some(PathBuf::from(path_ns.to_string()))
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
    (alert.runModal() == NSAlertFirstButtonReturn).then(|| field.stringValue().to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn prompt_secret(_title: &str, _message: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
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
            assert!(prompt_secret("Title", "Message").is_none());
        })
        .join()
        .expect("spawn thread");
    }
}
