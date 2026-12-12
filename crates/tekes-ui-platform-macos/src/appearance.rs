//! 系统外观：深浅色与“增强对比度”。

use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSFont,
    NSFontTextStyleBody, NSFontTextStyleOptionKey, NSView, NSWorkspace,
};
use objc2_foundation::{NSArray, NSDictionary};

/// 读取视图当前生效的外观。返回 `(dark, increase_contrast)`。
///
/// 深浅色取自视图的 `effectiveAppearance`，所以窗口或应用单独设置的外观覆盖也会反映出来。
/// 增强对比度取自 `NSWorkspace.accessibilityDisplayShouldIncreaseContrast`，
/// 这是系统设置“辅助功能 > 显示 > 增强对比度”的开关。
pub(crate) fn read(view: &NSView) -> (bool, bool) {
    let appearance = view.effectiveAppearance();
    // SAFETY: 这两个是 AppKit 导出的全局常量，进程生命周期内有效。
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
    let best = appearance.bestMatchFromAppearancesWithNames(&names);
    let dark = best
        .map(|n| &*n == unsafe { NSAppearanceNameDarkAqua })
        .unwrap_or(false);
    let increase_contrast =
        NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast();
    (dark, increase_contrast)
}

/// Read the system Reduce Transparency accessibility preference.
pub(crate) fn reduce_transparency() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
}

/// Normalize preferred body font size against the base system font size.
pub(crate) fn normalize_font_scale(preferred: f64, base: f64) -> f32 {
    if !preferred.is_finite() || !base.is_finite() || preferred <= 0.0 || base <= 0.0 {
        return 1.0;
    }
    let ratio = (preferred / base).clamp(0.75, 2.5);
    let rounded = (ratio * 1000.0).round() / 1000.0;
    if (rounded - 1.0).abs() < 1e-3 {
        1.0
    } else {
        rounded as f32
    }
}

/// Read the OS preferred body text scale relative to `NSFont::systemFontSize()`.
pub(crate) fn font_scale() -> f32 {
    let base = NSFont::systemFontSize();
    let options = NSDictionary::<NSFontTextStyleOptionKey, AnyObject>::new();
    // SAFETY: `NSFontTextStyleBody` is an AppKit global constant valid for the process lifetime,
    // and `options` is a freshly constructed empty `NSDictionary<NSFontTextStyleOptionKey, AnyObject>`.
    let preferred =
        unsafe { NSFont::preferredFontForTextStyle_options(NSFontTextStyleBody, &options) };
    normalize_font_scale(preferred.pointSize(), base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_font_scale_handles_invalid_bounds_and_standard_values() {
        assert_eq!(normalize_font_scale(f64::NAN, 13.0), 1.0);
        assert_eq!(normalize_font_scale(13.0, f64::NAN), 1.0);
        assert_eq!(normalize_font_scale(f64::INFINITY, 13.0), 1.0);
        assert_eq!(normalize_font_scale(0.0, 13.0), 1.0);
        assert_eq!(normalize_font_scale(-13.0, 13.0), 1.0);
        assert_eq!(normalize_font_scale(13.0, 0.0), 1.0);
        assert_eq!(normalize_font_scale(13.0, -1.0), 1.0);

        assert_eq!(normalize_font_scale(13.0, 13.0), 1.0);
        assert_eq!(normalize_font_scale(16.25, 13.0), 1.25);
        assert_eq!(normalize_font_scale(19.5, 13.0), 1.5);
        assert_eq!(normalize_font_scale(9.75, 13.0), 0.75);
        assert_eq!(normalize_font_scale(32.5, 13.0), 2.5);

        assert_eq!(normalize_font_scale(5.0, 13.0), 0.75);
        assert_eq!(normalize_font_scale(50.0, 13.0), 2.5);
    }
}
