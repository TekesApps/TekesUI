//! Native macOS directory picker dialog backed by `NSOpenPanel`.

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
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSString, NSURL};

    let mtm = MainThreadMarker::new()?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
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
    fn pick_directory_returns_none_off_main_thread() {
        let picked = std::thread::spawn(|| pick_directory(&DirectoryPickerOptions::default()))
            .join()
            .expect("spawn thread");
        assert!(picked.is_none());
    }
}
