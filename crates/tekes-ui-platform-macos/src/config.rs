//! 应用与窗口的启动配置。纯数据。

use crate::event::Size;
use crate::placement::WindowPlacement;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppConfig {
    /// 应用名，用在标准应用菜单的“关于 / 隐藏 / 退出”标题里。
    /// `None` 时取进程名。
    pub name: Option<String>,
    /// 最后一个窗口关闭后是否结束 `run()`。默认 false（符合原生 macOS 应用习惯，关窗后驻留 Dock 与菜单栏）。
    pub quit_after_last_window_closed: bool,
}

impl AppConfig {
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn quit_after_last_window_closed(mut self, quit: bool) -> Self {
        self.quit_after_last_window_closed = quit;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowConfig {
    pub title: String,
    /// Extend the TekesUI view into a transparent, unified native titlebar.
    /// Hosts must reserve space for the native window buttons. Default false.
    pub unified_titlebar: bool,
    /// 内容区（视图）的初始尺寸，单位 pt。
    pub size: Size,
    pub min_size: Option<Size>,
    /// 初始位置。已经从 autosave 恢复出位置时不再摆放。
    /// 默认 `Centered`（AppKit 居中）；开发时的示例和 Gallery 用 `Auto`，
    /// 并可以用环境变量 `TEKESUI_WINDOW_PLACEMENT` 覆盖，见 [`crate::placement`]。
    pub placement: WindowPlacement,
    /// 窗口位置与尺寸的自动保存名。默认 `None`（关闭）：
    /// Gallery 需要固定、可复现的窗口尺寸，不能被上次的拖动改变。
    pub frame_autosave_name: Option<String>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        WindowConfig {
            title: String::from("TekesUI"),
            unified_titlebar: false,
            size: Size {
                width: 960.0,
                height: 640.0,
            },
            min_size: None,
            placement: WindowPlacement::Centered,
            frame_autosave_name: None,
        }
    }
}

/// Opt-in native backdrop material mapped to AppKit's `NSVisualEffectMaterial`.
///
/// Automatically degrades to an opaque surface whenever macOS Reduce Transparency
/// is enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VibrancyMaterial {
    /// Native sidebar backdrop (`NSVisualEffectMaterialSidebar`).
    Sidebar,
    /// Native popover / floating backdrop (`NSVisualEffectMaterialPopover`).
    Popover,
    /// Native under-window backdrop (`NSVisualEffectMaterialUnderWindowBackground`).
    UnderWindowBackground,
    /// Native header / titlebar backdrop (`NSVisualEffectMaterialHeaderView`).
    HeaderView,
}

/// Opt-in native blending mode mapped to AppKit's `NSVisualEffectBlendingMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VibrancyBlendingMode {
    /// Blend with content behind the window (desktop and underlying windows).
    #[default]
    BehindWindow,
    /// Blend with content within the same window.
    WithinWindow,
}

/// Opt-in macOS vibrancy (`NSVisualEffectView`) configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowVibrancy {
    pub material: VibrancyMaterial,
    pub blending_mode: VibrancyBlendingMode,
    pub emphasized: bool,
}

/// Effective vibrancy state after applying accessibility preferences such as
/// macOS Reduce Transparency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedVibrancy {
    /// True only when vibrancy was requested and Reduce Transparency is disabled.
    pub active: bool,
    /// True when the window and backing layer must remain strictly opaque.
    pub opaque_surface: bool,
    /// Active material configuration, or `None` when disabled or degraded to opaque.
    pub config: Option<WindowVibrancy>,
}

impl WindowVibrancy {
    pub const fn new(
        material: VibrancyMaterial,
        blending_mode: VibrancyBlendingMode,
        emphasized: bool,
    ) -> Self {
        Self {
            material,
            blending_mode,
            emphasized,
        }
    }

    pub const fn sidebar() -> Self {
        Self::new(
            VibrancyMaterial::Sidebar,
            VibrancyBlendingMode::BehindWindow,
            false,
        )
    }

    pub const fn popover() -> Self {
        Self::new(
            VibrancyMaterial::Popover,
            VibrancyBlendingMode::BehindWindow,
            false,
        )
    }

    pub const fn under_window() -> Self {
        Self::new(
            VibrancyMaterial::UnderWindowBackground,
            VibrancyBlendingMode::BehindWindow,
            false,
        )
    }

    pub const fn header() -> Self {
        Self::new(
            VibrancyMaterial::HeaderView,
            VibrancyBlendingMode::WithinWindow,
            false,
        )
    }

    pub const fn with_blending_mode(mut self, blending_mode: VibrancyBlendingMode) -> Self {
        self.blending_mode = blending_mode;
        self
    }

    pub const fn with_emphasized(mut self, emphasized: bool) -> Self {
        self.emphasized = emphasized;
        self
    }

    /// Resolve effective vibrancy against the OS Reduce Transparency preference.
    ///
    /// When `reduce_transparency` is `true`, vibrancy strictly degrades to an
    /// opaque surface (`active = false`, `opaque_surface = true`, `config = None`).
    pub const fn resolve(
        requested: Option<WindowVibrancy>,
        reduce_transparency: bool,
    ) -> ResolvedVibrancy {
        match requested {
            Some(config) if !reduce_transparency => ResolvedVibrancy {
                active: true,
                opaque_surface: false,
                config: Some(config),
            },
            _ => ResolvedVibrancy {
                active: false,
                opaque_surface: true,
                config: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_matches_native_macos_lifecycle() {
        let config = AppConfig::default();
        assert_eq!(config.name, None);
        assert!(!config.quit_after_last_window_closed);
    }

    #[test]
    fn builders_override_name_and_quit_policy() {
        let config = AppConfig::default()
            .name("Tekes Studio")
            .quit_after_last_window_closed(true);
        assert_eq!(config.name.as_deref(), Some("Tekes Studio"));
        assert!(config.quit_after_last_window_closed);
    }

    #[test]
    fn vibrancy_opts_in_and_strictly_degrades_to_opaque_under_reduce_transparency() {
        // Default (None) is strictly opaque regardless of Reduce Transparency.
        assert_eq!(
            WindowVibrancy::resolve(None, false),
            ResolvedVibrancy {
                active: false,
                opaque_surface: true,
                config: None,
            }
        );
        assert_eq!(
            WindowVibrancy::resolve(None, true),
            ResolvedVibrancy {
                active: false,
                opaque_surface: true,
                config: None,
            }
        );

        for requested in [
            WindowVibrancy::sidebar(),
            WindowVibrancy::popover(),
            WindowVibrancy::under_window(),
            WindowVibrancy::header().with_emphasized(true),
        ] {
            let active = WindowVibrancy::resolve(Some(requested), false);
            assert!(active.active);
            assert!(!active.opaque_surface);
            assert_eq!(active.config, Some(requested));

            let degraded = WindowVibrancy::resolve(Some(requested), true);
            assert!(!degraded.active);
            assert!(degraded.opaque_surface);
            assert_eq!(degraded.config, None);
        }
    }
}
