//! 系统外观：深浅色、“增强对比度”、降低透明度、系统字号与系统强调色。

use std::cell::Cell;

use objc2::msg_send;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor,
    NSColorSpace, NSFont, NSFontTextStyleBody, NSFontTextStyleOptionKey, NSView, NSWorkspace,
};
use objc2_core_foundation::CGFloat;
use objc2_foundation::{NSArray, NSDictionary, NSLocale};

use crate::event::Rgba;

/// 读取视图当前生效的外观。返回 `(dark, increase_contrast)`。
///
/// 深浅色取自视图的 `effectiveAppearance`，所以窗口或应用单独设置的外观覆盖也会反映出来。
/// 增强对比度取自 `NSWorkspace.accessibilityDisplayShouldIncreaseContrast`，
/// 这是系统设置“辅助功能 > 显示 > 增强对比度”的开关。
pub(crate) fn read(view: &NSView) -> (bool, bool) {
    let dark = effective_dark(view).unwrap_or(false);
    let increase_contrast =
        NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast();
    (dark, increase_contrast)
}

pub(crate) fn effective_dark(view: &NSView) -> Option<bool> {
    let appearance = view.effectiveAppearance();
    // SAFETY: AppKit constants live for the lifetime of the process.
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
    appearance
        .bestMatchFromAppearancesWithNames(&names)
        .map(|n| &*n == unsafe { NSAppearanceNameDarkAqua })
}

/// Convert `NSColor::controlAccentColor()` safely into encoded sRGB [`Rgba`].
pub(crate) fn control_accent_color() -> Option<Rgba> {
    let srgb = NSColorSpace::sRGBColorSpace();
    let converted = NSColor::controlAccentColor().colorUsingColorSpace(&srgb)?;
    let mut r: CGFloat = 0.0;
    let mut g: CGFloat = 0.0;
    let mut b: CGFloat = 0.0;
    let mut a: CGFloat = 0.0;
    // SAFETY: `converted` was explicitly converted to `NSColorSpace::sRGBColorSpace()`
    // and all four output pointers point to valid initialized stack slots.
    unsafe {
        converted.getRed_green_blue_alpha(&mut r, &mut g, &mut b, &mut a);
    }
    Rgba::from_srgb_components(r, g, b, a)
}

/// Read `NSColor::controlAccentColor()` resolved under `view`'s effective `NSAppearance`.
pub(crate) fn control_accent_color_for_view(view: &NSView) -> Option<Rgba> {
    let result = Cell::new(None);
    let block = block2::StackBlock::new(|| {
        result.set(control_accent_color());
    });
    let appearance = view.effectiveAppearance();
    // SAFETY: `-[NSAppearance performAsCurrentDrawingAppearance:]` is synchronous and
    // accepts a `void (^)(void)` stack block on macOS 11+.
    let (): () = unsafe { msg_send![&*appearance, performAsCurrentDrawingAppearance: &*block] };
    result.get()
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

/// Read the first non-empty BCP 47 UI language tag from `NSLocale::preferredLanguages()`.
pub(crate) fn preferred_ui_language() -> Option<String> {
    let languages = NSLocale::preferredLanguages();
    for index in 0..languages.count() {
        let language = languages.objectAtIndex(index).to_string();
        let trimmed = language.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    None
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

    #[test]
    fn control_accent_color_reads_valid_srgb_on_macos() {
        let accent = control_accent_color().expect("macOS controlAccentColor converts to sRGB");
        for channel in [accent.r, accent.g, accent.b, accent.a] {
            assert!(channel.is_finite());
            assert!((0.0..=1.0).contains(&channel));
        }
        assert!(accent.a > 0.0);
    }
}
