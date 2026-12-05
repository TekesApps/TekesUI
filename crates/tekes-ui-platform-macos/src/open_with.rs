//! Local file application discovery (`NSWorkspace`) and external launch helper.

use std::path::PathBuf;

/// Installed macOS application able to open a local workspace file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalApplicationInfo {
    pub name: String,
    pub bundle_path: PathBuf,
    pub is_default: bool,
}

#[cfg(target_os = "macos")]
mod macos {
    use super::LocalApplicationInfo;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn app_name_from_bundle(path: &Path) -> String {
        path.file_name()
            .and_then(|s| s.to_str())
            .map(|name| name.strip_suffix(".app").unwrap_or(name).to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| path.display().to_string())
    }

    pub fn registered_applications_for_file(path: &Path) -> Vec<LocalApplicationInfo> {
        if !path.is_file() {
            return Vec::new();
        }
        let Some(path_str) = path.to_str() else {
            return Vec::new();
        };
        autoreleasepool(|_| {
            let ws = NSWorkspace::sharedWorkspace();
            let ns_path = NSString::from_str(path_str);
            let url = NSURL::fileURLWithPath(&ns_path);

            let default_bundle = ws
                .URLForApplicationToOpenURL(&url)
                .and_then(|u| u.path())
                .map(|p| PathBuf::from(p.to_string()));
            let candidates = ws.URLsForApplicationsToOpenURL(&url);

            let mut seen = HashSet::new();
            let mut apps = Vec::new();

            if let Some(def) = default_bundle.as_ref()
                && seen.insert(def.clone())
            {
                apps.push(LocalApplicationInfo {
                    name: app_name_from_bundle(def),
                    bundle_path: def.clone(),
                    is_default: true,
                });
            }

            let mut extras = Vec::new();
            let count = candidates.count();
            for i in 0..count {
                let app_url = candidates.objectAtIndex(i);
                let Some(app_path_ns) = app_url.path() else {
                    continue;
                };
                let app_path = PathBuf::from(app_path_ns.to_string());
                if seen.insert(app_path.clone()) {
                    extras.push(LocalApplicationInfo {
                        name: app_name_from_bundle(&app_path),
                        bundle_path: app_path,
                        is_default: false,
                    });
                }
            }
            extras.sort_by_key(|a| a.name.to_lowercase());
            apps.extend(extras);
            apps
        })
    }

    pub fn open_file_with_application(
        file_path: &Path,
        app_bundle: Option<&Path>,
    ) -> Result<(), String> {
        if !file_path.exists() {
            return Err(format!("Local file not found: {}", file_path.display()));
        }
        let mut cmd = Command::new("/usr/bin/open");
        if let Some(app) = app_bundle {
            cmd.arg("-a").arg(app);
        }
        cmd.arg("--").arg(file_path);
        let status = cmd
            .status()
            .map_err(|err| format!("Failed to launch /usr/bin/open: {err}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("/usr/bin/open exited with status {status}"))
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod macos {
    use super::LocalApplicationInfo;
    use std::path::Path;

    pub fn registered_applications_for_file(_path: &Path) -> Vec<LocalApplicationInfo> {
        Vec::new()
    }

    pub fn open_file_with_application(
        _file_path: &Path,
        _app_bundle: Option<&Path>,
    ) -> Result<(), String> {
        Err("Open With is only supported on macOS".to_owned())
    }
}

pub use macos::{open_file_with_application, registered_applications_for_file};

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn discovers_apps_for_local_text_file_and_rejects_missing_files() {
        let dir = std::env::temp_dir().join(format!("tekes-ui-openwith-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("sample.txt");
        std::fs::write(&txt, b"hello\n").unwrap();

        let apps = registered_applications_for_file(&txt);
        assert!(
            !apps.is_empty(),
            "expected at least one registered macOS app for .txt"
        );
        assert!(apps[0].is_default, "default app should appear first");

        let missing = dir.join("missing.txt");
        assert!(registered_applications_for_file(&missing).is_empty());
        assert!(open_file_with_application(&missing, None).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
