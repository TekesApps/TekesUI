//! Runtime contrast-safe accent role derivation from an opaque sRGB8 seed.
//!
//! Mirrors the design system's `tekes-oklch-constrained-v1` policy (`design/brand/policy.json`)
//! in pure Rust so OS system accent colors (e.g. macOS `NSColor::controlAccentColor`) produce
//! WCAG-compliant Light, Dark, Light-IC, and Dark-IC semantic tokens without leaking any
//! platform bindings into `tekes-ui-tokens` or mutating brand-independent roles.

use std::cell::RefCell;

use crate::{Rgba, Theme, proposal};

const MAX_CHROMA: f64 = 0.2;
const SUBTLE_CHROMA: f64 = 0.055;
const SUBTLE_CHROMA_FACTOR: f64 = 0.35;
const TONE_STEPS: usize = 1000;
const GAMUT_ITERATIONS: usize = 20;
const NON_TEXT_MIN: f64 = 3.0;
const TEXT_MIN: f64 = 4.5;
const TEXT_IC_MIN: f64 = 7.0;

const CONTROL_BACKGROUNDS: [&str; 5] = [
    "surface-0",
    "surface-1",
    "surface-2",
    "surface-3",
    "surface-popover",
];

const MARKER_BACKGROUNDS: [&str; 2] = ["row-selection", "row-selection-hover"];

const TEXT_BACKGROUNDS: [&str; 10] = [
    "surface-0",
    "surface-1",
    "surface-2",
    "surface-3",
    "surface-popover",
    "button-hover",
    "user-message-surface",
    "segmented-track",
    "segmented-thumb",
    "code-surface",
];

#[derive(Clone, Copy)]
struct ModeTargets {
    action: f64,
    action_step: f64,
    link: f64,
    link_step: f64,
    outline: f64,
    subtle: [f64; 3],
    subtle_text: f64,
}

fn targets_for(theme: Theme) -> ModeTargets {
    match (theme.is_dark(), theme.is_increased()) {
        (false, false) => ModeTargets {
            action: 0.54,
            action_step: -0.04,
            link: 0.46,
            link_step: -0.032,
            outline: 0.52,
            subtle: [0.955, 0.925, 0.895],
            subtle_text: 0.43,
        },
        (true, false) => ModeTargets {
            action: 0.70,
            action_step: 0.04,
            link: 0.73,
            link_step: 0.032,
            outline: 0.68,
            subtle: [0.22, 0.26, 0.30],
            subtle_text: 0.77,
        },
        (false, true) => ModeTargets {
            action: 0.43,
            action_step: -0.045,
            link: 0.34,
            link_step: -0.035,
            outline: 0.43,
            subtle: [0.96, 0.92, 0.88],
            subtle_text: 0.30,
        },
        (true, true) => ModeTargets {
            action: 0.83,
            action_step: 0.045,
            link: 0.88,
            link_step: 0.035,
            outline: 0.83,
            subtle: [0.20, 0.25, 0.30],
            subtle_text: 0.92,
        },
    }
}

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccentSlot {
    BrandSeed = 0,
    Accent = 1,
    AccentHover = 2,
    AccentPressed = 3,
    AccentSubtleGround = 4,
    AccentSubtleHover = 5,
    AccentSubtlePressed = 6,
    AccentSubtleForeground = 7,
    AccentOutline = 8,
    ActionPrimaryGround = 9,
    ActionPrimaryHover = 10,
    ActionPrimaryPressed = 11,
    ActionPrimaryForeground = 12,
    ActionPrimaryFocusOutline = 13,
}

const SLOT_COUNT: usize = 14;

fn accent_slot(role: &str) -> Option<AccentSlot> {
    Some(match role {
        "p-brand-seed" | "p-brand-clay" | "brand-decoration" | "brand-clay" => {
            AccentSlot::BrandSeed
        }
        "p-accent" | "accent" | "c-link-foreground" => AccentSlot::Accent,
        "p-accent-hover" | "accent-hover" | "c-link-hover" => AccentSlot::AccentHover,
        "p-accent-pressed" | "accent-pressed" | "c-link-pressed" => AccentSlot::AccentPressed,
        "p-accent-subtle-ground" | "accent-subtle-ground" => AccentSlot::AccentSubtleGround,
        "p-accent-subtle-hover" | "accent-subtle-hover" | "selection-accent-ground" => {
            AccentSlot::AccentSubtleHover
        }
        "p-accent-subtle-pressed" | "accent-subtle-pressed" => AccentSlot::AccentSubtlePressed,
        "p-accent-subtle-foreground"
        | "accent-subtle-foreground"
        | "selection-accent-foreground" => AccentSlot::AccentSubtleForeground,
        "p-accent-outline"
        | "accent-outline"
        | "progress-active"
        | "c-progress-active"
        | "selection-accent-marker"
        | "c-list-selection-marker"
        | "c-tabs-selected-marker" => AccentSlot::AccentOutline,
        "p-action-primary-ground"
        | "action-primary-ground"
        | "c-button-primary-ground"
        | "control-checked-ground"
        | "c-checkbox-checked-ground"
        | "c-radio-checked-ground"
        | "c-switch-on-ground" => AccentSlot::ActionPrimaryGround,
        "p-action-primary-hover"
        | "action-primary-hover"
        | "c-button-primary-hover"
        | "control-checked-hover" => AccentSlot::ActionPrimaryHover,
        "p-action-primary-pressed"
        | "action-primary-pressed"
        | "c-button-primary-pressed"
        | "control-checked-pressed" => AccentSlot::ActionPrimaryPressed,
        "p-action-primary-foreground"
        | "action-primary-foreground"
        | "c-button-primary-foreground"
        | "control-checked-mark"
        | "c-checkbox-checked-mark"
        | "c-radio-checked-mark"
        | "c-switch-on-thumb" => AccentSlot::ActionPrimaryForeground,
        "p-action-primary-focus-outline"
        | "action-primary-focus-outline"
        | "c-button-primary-focus-outline" => AccentSlot::ActionPrimaryFocusOutline,
        _ => return None,
    })
}

fn linearize(x: f64) -> f64 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(x: f64) -> f64 {
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

fn to_oklab(rgb: [u8; 3]) -> (f64, f64, f64) {
    let r = linearize(f64::from(rgb[0]) / 255.0);
    let g = linearize(f64::from(rgb[1]) / 255.0);
    let b = linearize(f64::from(rgb[2]) / 255.0);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )
}

fn to_oklch(rgb: [u8; 3]) -> (f64, f64, f64) {
    let (l, a, b) = to_oklab(rgb);
    let c = a.hypot(b);
    if c < 1e-5 {
        (l, 0.0, 0.0)
    } else {
        (l, c, b.atan2(a))
    }
}

fn linear_rgb(l: f64, c: f64, h: f64) -> [f64; 3] {
    let a = c * h.cos();
    let b = c * h.sin();
    let ll = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let mm = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let ss = (l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    [
        4.0767416621 * ll - 3.3077115913 * mm + 0.2309699292 * ss,
        -1.2684380046 * ll + 2.6097574011 * mm - 0.3413193965 * ss,
        -0.0041960863 * ll - 0.7034186147 * mm + 1.7076147010 * ss,
    ]
}

fn in_gamut(rgb: [f64; 3]) -> bool {
    rgb.iter().all(|&x| (-1e-9..=1.0 + 1e-9).contains(&x))
}

fn tone_rgb8(l: f64, c: f64, h: f64) -> [u8; 3] {
    if l <= 0.0 {
        return [0, 0, 0];
    }
    if l >= 1.0 {
        return [255, 255, 255];
    }
    let mut rgb = linear_rgb(l, c, h);
    if !in_gamut(rgb) {
        let mut low = 0.0;
        let mut high = c;
        for _ in 0..GAMUT_ITERATIONS {
            let mid = (low + high) * 0.5;
            if in_gamut(linear_rgb(l, mid, h)) {
                low = mid;
            } else {
                high = mid;
            }
        }
        rgb = linear_rgb(l, low, h);
    }
    rgb.map(|x| (encode(x.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8)
}

pub(crate) fn luminance_rgb8(rgb: [u8; 3]) -> f64 {
    let r = linearize(f64::from(rgb[0]) / 255.0);
    let g = linearize(f64::from(rgb[1]) / 255.0);
    let b = linearize(f64::from(rgb[2]) / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[cfg(test)]
pub(crate) fn contrast_rgb8(a: [u8; 3], b: [u8; 3]) -> f64 {
    let la = luminance_rgb8(a);
    let lb = luminance_rgb8(b);
    let (lo, hi) = if la <= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn rgba_to_rgb8(color: Rgba) -> [u8; 3] {
    [color.r, color.g, color.b].map(|c| (f64::from(c.clamp(0.0, 1.0)) * 255.0 + 0.5).floor() as u8)
}

fn candidate_ramp(c: f64, h: f64) -> Vec<(f64, [u8; 3], f64)> {
    let mut out = Vec::with_capacity(TONE_STEPS + 1);
    for i in 0..=TONE_STEPS {
        let l = i as f64 / TONE_STEPS as f64;
        let rgb = tone_rgb8(l, c, h);
        out.push((l, rgb, luminance_rgb8(rgb)));
    }
    out
}

fn contrast_from_lum(la: f64, lb: f64) -> f64 {
    let (lo, hi) = if la <= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn pick_from_ramp(
    candidates: &[(f64, [u8; 3], f64)],
    target: f64,
    constraints: &[(f64, f64)],
    lower: f64,
    upper: f64,
) -> Option<(f64, [u8; 3])> {
    let mut best: Option<(f64, f64, [u8; 3])> = None;
    for &(l, rgb, lum) in candidates {
        if l < lower || l > upper {
            continue;
        }
        if constraints
            .iter()
            .all(|&(bg_lum, threshold)| contrast_from_lum(lum, bg_lum) >= threshold)
        {
            let dist = (l - target).abs();
            let replace = match best {
                None => true,
                Some((best_dist, best_l, best_rgb)) => {
                    dist < best_dist
                        || (dist == best_dist && (l < best_l || (l == best_l && rgb < best_rgb)))
                }
            };
            if replace {
                best = Some((dist, l, rgb));
            }
        }
    }
    best.map(|(_, l, rgb)| (l, rgb))
}

fn pick_safe(
    candidates: &[(f64, [u8; 3], f64)],
    target: f64,
    constraints: &[(f64, f64)],
    lower: f64,
    upper: f64,
) -> (f64, [u8; 3]) {
    if let Some(found) = pick_from_ramp(candidates, target, constraints, lower, upper) {
        return found;
    }
    if (lower > 0.0 || upper < 1.0)
        && let Some(found) = pick_from_ramp(candidates, target, constraints, 0.0, 1.0)
    {
        return found;
    }
    // Progressive achromatic fallback guarantees a WCAG-safe solution for any seed.
    let neutral = candidate_ramp(0.0, 0.0);
    if let Some(found) = pick_from_ramp(&neutral, target, constraints, lower, upper) {
        return found;
    }
    if let Some(found) = pick_from_ramp(&neutral, target, constraints, 0.0, 1.0) {
        return found;
    }
    // Ultimate total fallback: pick the candidate maximizing worst-case contrast margin.
    let mut fallback = (0.0, [0, 0, 0]);
    let mut best_margin = f64::NEG_INFINITY;
    for &(l, rgb, lum) in &neutral {
        let min_margin = constraints
            .iter()
            .map(|&(bg_lum, threshold)| contrast_from_lum(lum, bg_lum) - threshold)
            .fold(f64::INFINITY, f64::min);
        if min_margin > best_margin {
            best_margin = min_margin;
            fallback = (l, rgb);
        }
    }
    fallback
}

fn base_lum(name: &str, theme: Theme) -> f64 {
    proposal::color(name, theme)
        .map(rgba_to_rgb8)
        .map(luminance_rgb8)
        .unwrap_or(if theme.is_dark() { 0.02 } else { 0.95 })
}

fn derive_roles(seed: [u8; 3], theme: Theme) -> [Rgba; SLOT_COUNT] {
    let (_, raw_c, h) = to_oklch(seed);
    let c = raw_c.min(MAX_CHROMA);
    let candidates = candidate_ramp(c, h);
    let target = targets_for(theme);
    let dark = theme.is_dark();
    let text_min = if theme.is_increased() {
        TEXT_IC_MIN
    } else {
        TEXT_MIN
    };

    let control_bgs: Vec<f64> = CONTROL_BACKGROUNDS
        .iter()
        .map(|name| base_lum(name, theme))
        .collect();
    let text_bgs: Vec<f64> = TEXT_BACKGROUNDS
        .iter()
        .map(|name| base_lum(name, theme))
        .collect();

    let on_solid: [u8; 3] = if dark { [0, 0, 0] } else { [255, 255, 255] };
    let on_solid_lum = luminance_rgb8(on_solid);

    let mut action_constraints: Vec<(f64, f64)> =
        control_bgs.iter().map(|&bg| (bg, NON_TEXT_MIN)).collect();
    action_constraints.push((on_solid_lum, text_min));

    let (l_action, action_ground) =
        pick_safe(&candidates, target.action, &action_constraints, 0.0, 1.0);
    let (l_hover, action_hover) = pick_safe(
        &candidates,
        l_action + target.action_step,
        &action_constraints,
        if dark { l_action + 0.02 } else { 0.0 },
        if dark { 1.0 } else { l_action - 0.02 },
    );
    let (_, action_pressed) = pick_safe(
        &candidates,
        l_hover + target.action_step,
        &action_constraints,
        if dark { l_hover + 0.02 } else { 0.0 },
        if dark { 1.0 } else { l_hover - 0.02 },
    );

    let link_constraints: Vec<(f64, f64)> = text_bgs.iter().map(|&bg| (bg, text_min)).collect();
    let (l_link, accent) = pick_safe(&candidates, target.link, &link_constraints, 0.0, 1.0);
    let (l_link_hover, accent_hover) = pick_safe(
        &candidates,
        l_link + target.link_step,
        &link_constraints,
        if dark { l_link + 0.018 } else { 0.0 },
        if dark { 1.0 } else { l_link - 0.018 },
    );
    let (_, accent_pressed) = pick_safe(
        &candidates,
        l_link_hover + target.link_step,
        &link_constraints,
        if dark { l_link_hover + 0.018 } else { 0.0 },
        if dark { 1.0 } else { l_link_hover - 0.018 },
    );

    let subtle_c = (c * SUBTLE_CHROMA_FACTOR).min(SUBTLE_CHROMA);
    let subtle_ground = tone_rgb8(target.subtle[0], subtle_c, h);
    let subtle_hover = tone_rgb8(target.subtle[1], subtle_c, h);
    let subtle_pressed = tone_rgb8(target.subtle[2], subtle_c, h);

    let subtle_constraints = [
        (luminance_rgb8(subtle_ground), text_min),
        (luminance_rgb8(subtle_hover), text_min),
        (luminance_rgb8(subtle_pressed), text_min),
    ];
    let (_, subtle_foreground) = pick_safe(
        &candidates,
        target.subtle_text,
        &subtle_constraints,
        0.0,
        1.0,
    );

    let mut outline_constraints: Vec<(f64, f64)> =
        control_bgs.iter().map(|&bg| (bg, NON_TEXT_MIN)).collect();
    for name in MARKER_BACKGROUNDS {
        outline_constraints.push((base_lum(name, theme), NON_TEXT_MIN));
    }
    outline_constraints.push((luminance_rgb8(subtle_ground), NON_TEXT_MIN));
    outline_constraints.push((luminance_rgb8(subtle_hover), NON_TEXT_MIN));
    outline_constraints.push((luminance_rgb8(subtle_pressed), NON_TEXT_MIN));
    let (_, accent_outline) =
        pick_safe(&candidates, target.outline, &outline_constraints, 0.0, 1.0);

    let to_rgba = |[r, g, b]: [u8; 3]| Rgba::rgb8(r, g, b);
    [
        to_rgba(seed),
        to_rgba(accent),
        to_rgba(accent_hover),
        to_rgba(accent_pressed),
        to_rgba(subtle_ground),
        to_rgba(subtle_hover),
        to_rgba(subtle_pressed),
        to_rgba(subtle_foreground),
        to_rgba(accent_outline),
        to_rgba(action_ground),
        to_rgba(action_hover),
        to_rgba(action_pressed),
        to_rgba(on_solid),
        to_rgba(on_solid),
    ]
}

const CACHE_CAP: usize = 8;

struct AccentCacheEntry {
    key: Option<([u8; 3], usize)>,
    roles: [Rgba; SLOT_COUNT],
}

impl AccentCacheEntry {
    const fn empty() -> Self {
        Self {
            key: None,
            roles: [Rgba::new(0.0, 0.0, 0.0, 1.0); SLOT_COUNT],
        }
    }
}

thread_local! {
    static ACCENT_CACHE: RefCell<([AccentCacheEntry; CACHE_CAP], usize)> =
        const { RefCell::new(([const { AccentCacheEntry::empty() }; CACHE_CAP], 0)) };
}

fn theme_index(theme: Theme) -> usize {
    match (theme.is_dark(), theme.is_increased()) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    }
}

/// Resolve an accent-derived token color for `(seed, theme, role)`.
/// Returns `None` for non-accent roles so callers preserve base neutral/status/syntax tokens.
pub(crate) fn resolve_role(seed: [u8; 3], theme: Theme, role: &str) -> Option<Rgba> {
    let slot = accent_slot(role)?;
    let key = (seed, theme_index(theme));
    let color = ACCENT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        for entry in &cache.0 {
            if entry.key == Some(key) {
                return entry.roles[slot as usize];
            }
        }
        let roles = derive_roles(seed, theme);
        let next = cache.1 % CACHE_CAP;
        cache.0[next] = AccentCacheEntry {
            key: Some(key),
            roles,
        };
        cache.1 = next.wrapping_add(1);
        roles[slot as usize]
    });
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Palette;

    fn assert_seed_wcag_safe(seed: [u8; 3]) {
        for theme in Theme::ALL {
            let palette = Palette::from_accent_seed(theme, seed);
            let text_min = if theme.is_increased() {
                TEXT_IC_MIN
            } else {
                TEXT_MIN
            };
            let on_solid = rgba_to_rgb8(palette.color("action-primary-foreground").unwrap());
            assert!(
                on_solid == [0, 0, 0] || on_solid == [255, 255, 255],
                "on-solid foreground must stay neutral for {seed:?} / {theme:?}"
            );

            for role in [
                "action-primary-ground",
                "action-primary-hover",
                "action-primary-pressed",
                "c-switch-on-ground",
                "control-checked-ground",
            ] {
                let c = rgba_to_rgb8(palette.color(role).unwrap());
                assert!(
                    contrast_rgb8(c, on_solid) >= text_min,
                    "{role} vs foreground failed contrast ({:.2} < {text_min}) for {seed:?}/{theme:?}",
                    contrast_rgb8(c, on_solid)
                );
                for bg_name in CONTROL_BACKGROUNDS {
                    let bg = rgba_to_rgb8(palette.color(bg_name).unwrap());
                    assert!(
                        contrast_rgb8(c, bg) >= NON_TEXT_MIN,
                        "{role} vs {bg_name} failed non-text contrast ({:.2}) for {seed:?}/{theme:?}",
                        contrast_rgb8(c, bg)
                    );
                }
            }

            for role in [
                "accent",
                "accent-hover",
                "accent-pressed",
                "c-link-foreground",
            ] {
                let c = rgba_to_rgb8(palette.color(role).unwrap());
                for bg_name in TEXT_BACKGROUNDS {
                    let bg = rgba_to_rgb8(palette.color(bg_name).unwrap());
                    assert!(
                        contrast_rgb8(c, bg) >= text_min,
                        "{role} vs {bg_name} failed text contrast ({:.2} < {text_min}) for {seed:?}/{theme:?}",
                        contrast_rgb8(c, bg)
                    );
                }
            }

            let subtle_fg = rgba_to_rgb8(palette.color("accent-subtle-foreground").unwrap());
            for subtle_bg_role in [
                "accent-subtle-ground",
                "accent-subtle-hover",
                "accent-subtle-pressed",
            ] {
                let bg = rgba_to_rgb8(palette.color(subtle_bg_role).unwrap());
                assert!(
                    contrast_rgb8(subtle_fg, bg) >= text_min,
                    "accent-subtle-foreground vs {subtle_bg_role} failed ({:.2} < {text_min}) for {seed:?}/{theme:?}",
                    contrast_rgb8(subtle_fg, bg)
                );
            }

            let outline = rgba_to_rgb8(palette.color("accent-outline").unwrap());
            for bg_name in CONTROL_BACKGROUNDS
                .iter()
                .chain(MARKER_BACKGROUNDS.iter())
                .chain(
                    [
                        "accent-subtle-ground",
                        "accent-subtle-hover",
                        "accent-subtle-pressed",
                    ]
                    .iter(),
                )
            {
                let bg = rgba_to_rgb8(palette.color(bg_name).unwrap());
                assert!(
                    contrast_rgb8(outline, bg) >= NON_TEXT_MIN,
                    "accent-outline vs {bg_name} failed ({:.2}) for {seed:?}/{theme:?}",
                    contrast_rgb8(outline, bg)
                );
            }

            // Brand-independent roles must remain strictly identical to the default palette.
            let baseline = Palette::from(theme);
            for unchanged in [
                "surface-0",
                "surface-1",
                "primary-text",
                "secondary-text",
                "border",
                "border-focused",
                "separator",
                "status-info",
                "status-failed",
                "scrim",
                "text-selection",
                "row-selection",
            ] {
                assert_eq!(
                    palette.color(unchanged),
                    baseline.color(unchanged),
                    "brand-independent role {unchanged} must not mutate for {seed:?}/{theme:?}"
                );
            }
        }
    }

    #[test]
    fn macos_accent_presets_and_extreme_seeds_meet_wcag_in_all_four_modes() {
        let seeds: [[u8; 3]; 12] = [
            [0, 122, 255],   // macOS Blue
            [149, 61, 150],  // macOS Purple
            [247, 79, 158],  // macOS Pink
            [224, 56, 62],   // macOS Red
            [247, 130, 27],  // macOS Orange
            [255, 199, 38],  // macOS Yellow
            [98, 186, 70],   // macOS Green
            [152, 152, 152], // macOS Graphite
            [0, 0, 0],       // Extreme black
            [255, 255, 255], // Extreme white
            [255, 255, 0],   // Extreme saturated yellow
            [0, 255, 0],     // Extreme saturated green
        ];
        for seed in seeds {
            assert_seed_wcag_safe(seed);
        }
    }

    #[test]
    fn distinct_system_accents_produce_distinct_switch_and_accent_roles() {
        let blue = Palette::from_accent_seed(Theme::LIGHT, [0, 122, 255]);
        let purple = Palette::from_accent_seed(Theme::LIGHT, [149, 61, 150]);
        let green = Palette::from_accent_seed(Theme::DARK, [98, 186, 70]);
        let red = Palette::from_accent_seed(Theme::DARK, [224, 56, 62]);

        assert_ne!(
            blue.color("c-switch-on-ground"),
            purple.color("c-switch-on-ground")
        );
        assert_ne!(blue.color("accent"), purple.color("accent"));
        assert_ne!(
            green.color("action-primary-ground"),
            red.color("action-primary-ground")
        );
        assert_ne!(green.color("accent-outline"), red.color("accent-outline"));
    }

    #[test]
    fn compiled_blue_theme_matches_runtime_accent_derivation() {
        // Verify runtime OKLCH derivation matches the compiled `blue` ThemeDefinition
        // derived from its exact seed (`p-brand-seed`).
        let seed_color = Palette::for_theme_definition(Theme::LIGHT, "blue")
            .unwrap()
            .color("p-brand-seed")
            .unwrap();
        let seed = rgba_to_rgb8(seed_color);
        for theme in Theme::ALL {
            let compiled = Palette::for_theme_definition(theme, "blue").unwrap();
            let runtime = Palette::from_accent_seed(theme, seed);
            for role in [
                "accent",
                "accent-hover",
                "accent-pressed",
                "accent-outline",
                "action-primary-ground",
                "action-primary-hover",
                "action-primary-pressed",
                "action-primary-foreground",
                "accent-subtle-ground",
                "accent-subtle-foreground",
                "c-switch-on-ground",
            ] {
                assert_eq!(
                    runtime.color(role),
                    compiled.color(role),
                    "runtime derivation must match compiled blue theme on {role}/{theme:?}"
                );
            }
        }
    }
}
