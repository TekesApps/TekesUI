//! Immutable semantic environment backed by compiled proposal tokens,
//! compiled Design System Theme definitions, or explicit consumer palette sources.
use crate::{Rgba, Theme, proposal};

include!(concat!(env!("OUT_DIR"), "/theme_definition_colors.rs"));

/// Host-provided or application-defined custom color resolver.
#[derive(Clone, Copy)]
pub struct CustomPaletteSource {
    pub id: usize,
    pub name: &'static str,
    resolve: fn(usize, &str, Theme) -> Option<Rgba>,
}

impl CustomPaletteSource {
    pub const fn new(
        id: usize,
        name: &'static str,
        resolve: fn(usize, &str, Theme) -> Option<Rgba>,
    ) -> Self {
        Self { id, name, resolve }
    }
}

impl std::fmt::Debug for CustomPaletteSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomPaletteSource")
            .field("id", &self.id)
            .field("name", &self.name)
            .finish()
    }
}

impl PartialEq for CustomPaletteSource {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.name == other.name
    }
}

impl Eq for CustomPaletteSource {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteSource {
    /// Framework neutral / consumer default compiled token bundle (`proposal::render_color`).
    Default,
    /// Design System Theme definition compiled into this package.
    ThemeDefinition { index: usize },
    /// Application or Gallery custom palette source.
    Custom(CustomPaletteSource),
    /// Follow the host OS system accent color (e.g. macOS `NSColor::controlAccentColor`).
    ///
    /// When resolved directly without a concrete seed (such as on non-macOS platforms or
    /// before the host receives `SystemAccentColorChanged`), falls back cleanly to
    /// [`PaletteSource::Default`].
    SystemAccent,
    /// Dynamic contrast-safe accent palette derived from an opaque sRGB8 seed.
    AccentSeed([u8; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub theme: Theme,
    source: PaletteSource,
    focus_ring_visible: bool,
}

impl From<Theme> for Palette {
    fn from(theme: Theme) -> Self {
        Self {
            theme,
            source: PaletteSource::Default,
            focus_ring_visible: true,
        }
    }
}

fn compat_custom_alias(role: &str) -> Option<&'static str> {
    match role {
        "input-surface" => Some("transcript-input"),
        "transcript-input" => Some("input-surface"),
        "p-input-surface" => Some("p-transcript-input"),
        "p-transcript-input" => Some("p-input-surface"),
        _ => None,
    }
}

impl Palette {
    /// Select a compiled palette by index. Index `0` selects [`PaletteSource::Default`];
    /// non-zero indices select a compiled Theme definition (`1..theme_definition_count`).
    pub fn new(theme: Theme, index: usize) -> Option<Self> {
        if index == 0 {
            Some(Self::from(theme))
        } else if index < theme_definition_count() {
            Some(Self {
                theme,
                source: PaletteSource::ThemeDefinition { index },
                focus_ring_visible: true,
            })
        } else {
            None
        }
    }

    /// Select one Design System Theme definition compiled into this package.
    pub fn for_theme_definition(theme: Theme, id: &str) -> Option<Self> {
        theme_definition_index(id).map(|index| Self {
            theme,
            source: PaletteSource::ThemeDefinition { index },
            focus_ring_visible: true,
        })
    }

    /// Construct a palette backed by an explicit custom color resolver.
    pub const fn from_custom(theme: Theme, custom: CustomPaletteSource) -> Self {
        Self {
            theme,
            source: PaletteSource::Custom(custom),
            focus_ring_visible: true,
        }
    }

    /// Construct a palette backed by an explicit [`PaletteSource`].
    pub const fn from_source(theme: Theme, source: PaletteSource) -> Self {
        Self {
            theme,
            source,
            focus_ring_visible: true,
        }
    }

    /// Construct a palette that follows the OS system accent color when hosted
    /// (falling back cleanly to [`PaletteSource::Default`] when unset or off-macOS).
    pub const fn system_accent(theme: Theme) -> Self {
        Self {
            theme,
            source: PaletteSource::SystemAccent,
            focus_ring_visible: true,
        }
    }

    /// Construct a contrast-safe palette dynamically derived from an opaque sRGB8 accent seed.
    pub const fn from_accent_seed(theme: Theme, rgb: [u8; 3]) -> Self {
        Self {
            theme,
            source: PaletteSource::AccentSeed(rgb),
            focus_ring_visible: true,
        }
    }

    /// Construct a contrast-safe palette from an encoded sRGB [`Rgba`] accent color.
    /// Returns `None` if any RGB channel is non-finite.
    pub fn from_accent_rgba(theme: Theme, accent: Rgba) -> Option<Self> {
        if !(accent.r.is_finite() && accent.g.is_finite() && accent.b.is_finite()) {
            return None;
        }
        let rgb = [accent.r, accent.g, accent.b]
            .map(|c| (f64::from(c.clamp(0.0, 1.0)) * 255.0 + 0.5).floor() as u8);
        Some(Self::from_accent_seed(theme, rgb))
    }

    /// Resolve [`PaletteSource::SystemAccent`] against a platform-reported sRGB8 accent seed.
    ///
    /// Explicit non-system palettes (`Default`, `ThemeDefinition`, `Custom`, `AccentSeed`)
    /// are returned strictly unchanged. When `seed` is `None`, `SystemAccent` falls back
    /// cleanly to [`PaletteSource::Default`].
    pub const fn resolve_system_accent(self, seed: Option<[u8; 3]>) -> Self {
        match self.source {
            PaletteSource::SystemAccent => match seed {
                Some(rgb) => {
                    Self::from_accent_seed(self.theme, rgb).with_focus_ring(self.focus_ring_visible)
                }
                None => Self {
                    theme: self.theme,
                    source: PaletteSource::Default,
                    focus_ring_visible: self.focus_ring_visible,
                },
            },
            _ => self,
        }
    }

    /// Rebind this palette to `theme` while preserving its [`PaletteSource`]
    /// and focus-ring visibility setting.
    pub const fn with_theme(self, theme: Theme) -> Self {
        Self {
            theme,
            source: self.source,
            focus_ring_visible: self.focus_ring_visible,
        }
    }

    /// Toggle whether keyboard/editing focus rings should be painted.
    pub const fn with_focus_ring(mut self, visible: bool) -> Self {
        self.focus_ring_visible = visible;
        self
    }

    /// Whether keyboard/editing focus rings are visible under this palette.
    pub const fn focus_ring_visible(self) -> bool {
        self.focus_ring_visible
    }

    /// Return the explicit palette source without exposing mutable source state.
    pub const fn source(self) -> PaletteSource {
        self.source
    }

    /// Return the custom source ID when this palette uses [`PaletteSource::Custom`].
    pub const fn brand_index(self) -> Option<usize> {
        match self.source {
            PaletteSource::Custom(custom) => Some(custom.id),
            PaletteSource::Default
            | PaletteSource::ThemeDefinition { .. }
            | PaletteSource::SystemAccent
            | PaletteSource::AccentSeed(_) => None,
        }
    }

    pub fn color(self, role: &str) -> Option<Rgba> {
        let index = Theme::ALL.iter().position(|t| *t == self.theme)?;
        let color = match self.source {
            PaletteSource::Default | PaletteSource::SystemAccent => {
                proposal::render_color(role, self.theme)
            }
            PaletteSource::ThemeDefinition { index: definition } => {
                // Theme instances store opaque compiled RGB. Render alpha remains owned by the
                // original token role and mode, preserving scrim/selection/wash behavior.
                let mut color = theme_definition_color(definition, role, index)?;
                color.a = proposal::render_color(role, self.theme)?.a;
                Some(color)
            }
            PaletteSource::Custom(custom) => {
                let base = proposal::render_color(role, self.theme)?;
                let mut resolved = None;
                let mut current = role;
                for _ in 0..8 {
                    if let Some(hit) =
                        (custom.resolve)(custom.id, current, self.theme).or_else(|| {
                            compat_custom_alias(current)
                                .and_then(|alias| (custom.resolve)(custom.id, alias, self.theme))
                        })
                    {
                        resolved = Some(hit);
                        break;
                    }
                    let Some(next) = color_alias_target(current) else {
                        break;
                    };
                    current = next;
                }
                let mut color = resolved.unwrap_or(base);
                color.a = base.a;
                Some(color)
            }
            PaletteSource::AccentSeed(seed) => {
                let base = proposal::render_color(role, self.theme)?;
                let mut color =
                    crate::system_accent::resolve_role(seed, self.theme, role).unwrap_or(base);
                color.a = base.a;
                Some(color)
            }
        }?;
        #[cfg(feature = "token-audit")]
        crate::audit::record_color(role, self, color);
        Some(color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_custom_color(_id: usize, role: &str, _theme: Theme) -> Option<Rgba> {
        (role == "action-primary-ground").then(|| Rgba::rgb8(12, 34, 56))
    }

    #[test]
    fn unknown_index_and_role_fail_without_default_fallback() {
        for theme in Theme::ALL {
            assert!(Palette::new(theme, usize::MAX).is_none());
            assert!(
                Palette {
                    theme,
                    source: PaletteSource::ThemeDefinition { index: usize::MAX },
                    focus_ring_visible: true,
                }
                .color("primary-text")
                .is_none()
            );
            assert!(Palette::from(theme).color("unknown-role").is_none());
        }
    }

    #[test]
    fn default_theme_is_neutral_and_custom_sources_preserve_identity_across_modes() {
        for theme in Theme::ALL {
            let baseline = Palette::from(theme);
            assert_eq!(baseline.source(), PaletteSource::Default);
            assert_eq!(baseline.brand_index(), None);
            assert_eq!(
                baseline.color("primary-text"),
                proposal::render_color("primary-text", theme)
            );
            let custom = Palette::from_custom(
                theme,
                CustomPaletteSource::new(7, "test-custom", test_custom_color),
            );
            assert_eq!(custom.brand_index(), Some(7));
            assert_eq!(
                custom.color("action-primary-ground").unwrap(),
                Rgba {
                    a: baseline.color("action-primary-ground").unwrap().a,
                    ..Rgba::rgb8(12, 34, 56)
                }
            );
            assert_eq!(custom.color("primary-text"), baseline.color("primary-text"));
            assert_eq!(custom.with_theme(Theme::DARK).brand_index(), Some(7));
        }
    }

    #[test]
    fn concrete_theme_definitions_share_palette_and_preserve_render_alpha() {
        for theme in Theme::ALL {
            let default = Palette::for_theme_definition(theme, "default").unwrap();
            assert_eq!(
                default.source(),
                PaletteSource::ThemeDefinition { index: 0 }
            );
            assert_eq!(default.brand_index(), None);
            for role in [
                "primary-text",
                "p-primary-text",
                "p-status-info",
                "action-primary-ground",
                "scrim",
                "text-selection",
            ] {
                let generated = default.color(role).unwrap();
                let legacy = Palette::from(theme).color(role).unwrap();
                assert_eq!(generated.r, legacy.r, "{role} / {theme:?}");
                assert_eq!(generated.g, legacy.g, "{role} / {theme:?}");
                assert_eq!(generated.b, legacy.b, "{role} / {theme:?}");
                assert_eq!(generated.a, legacy.a, "{role} / {theme:?}");
            }
            assert_eq!(
                default.color("scrim").unwrap().a,
                proposal::render_color("scrim", theme).unwrap().a
            );
        }
        assert!(Palette::for_theme_definition(Theme::LIGHT, "missing-theme").is_none());
    }

    #[test]
    fn same_brand_config_definitions_keep_independent_effective_color_inputs() {
        // The reviewed blue-inputs fixture changes p-status-info in ordinary
        // light/dark modes and p-accent in light mode; its p-primary-text
        // override changes every compiled mode.
        let status_changes_by_mode = [true, true, false, false];
        let accent_changes_by_mode = [true, false, false, false];
        for (mode_index, theme) in Theme::ALL.into_iter().enumerate() {
            let blue = Palette::for_theme_definition(theme, "blue").unwrap();
            let blue_inputs = Palette::for_theme_definition(theme, "blue-inputs").unwrap();
            assert_eq!(blue.source(), PaletteSource::ThemeDefinition { index: 1 });
            assert_eq!(
                blue_inputs.source(),
                PaletteSource::ThemeDefinition { index: 3 }
            );
            assert_eq!(blue.brand_index(), None);
            assert_ne!(
                blue.color("p-primary-text"),
                blue_inputs.color("p-primary-text")
            );
            assert_eq!(
                blue.color("p-status-info") != blue_inputs.color("p-status-info"),
                status_changes_by_mode[mode_index],
                "status input differs in mode {mode_index}"
            );
            assert_eq!(
                blue.color("p-accent") != blue_inputs.color("p-accent"),
                accent_changes_by_mode[mode_index],
                "BrandConfig-derived accent differs in mode {mode_index}"
            );
        }
    }

    #[test]
    fn custom_palette_bridges_legacy_transcript_input_and_neutral_input_surface_without_affecting_readonly()
     {
        fn legacy_only(_id: usize, role: &str, _theme: Theme) -> Option<Rgba> {
            (role == "transcript-input").then(|| Rgba::rgb8(18, 52, 86))
        }
        fn neutral_only(_id: usize, role: &str, _theme: Theme) -> Option<Rgba> {
            (role == "input-surface").then(|| Rgba::rgb8(44, 88, 122))
        }
        fn both_explicit(_id: usize, role: &str, _theme: Theme) -> Option<Rgba> {
            match role {
                "input-surface" => Some(Rgba::rgb8(10, 20, 30)),
                "transcript-input" => Some(Rgba::rgb8(40, 50, 60)),
                _ => None,
            }
        }
        for theme in Theme::ALL {
            let legacy_palette = Palette::from_custom(
                theme,
                CustomPaletteSource::new(101, "legacy-brand", legacy_only),
            );
            assert_eq!(
                legacy_palette.color("input-surface"),
                Some(Rgba::rgb8(18, 52, 86))
            );
            assert_eq!(
                legacy_palette.color("transcript-input"),
                Some(Rgba::rgb8(18, 52, 86))
            );
            let editable =
                crate::surface_palette::resolve_surface(legacy_palette, "canvas", "input", "rest")
                    .unwrap();
            assert_eq!(editable.background, Rgba::rgb8(18, 52, 86));
            let readonly = crate::surface_palette::resolve_surface_with_options(
                legacy_palette,
                "canvas",
                "input",
                "rest",
                crate::surface_palette::SurfaceOptions {
                    read_only: true,
                    error: false,
                },
            )
            .unwrap();
            assert_eq!(
                readonly.background,
                Palette::from(theme).color("surface-1").unwrap()
            );

            let neutral_palette = Palette::from_custom(
                theme,
                CustomPaletteSource::new(102, "neutral-brand", neutral_only),
            );
            assert_eq!(
                neutral_palette.color("transcript-input"),
                Some(Rgba::rgb8(44, 88, 122))
            );

            let explicit_palette = Palette::from_custom(
                theme,
                CustomPaletteSource::new(103, "explicit-brand", both_explicit),
            );
            assert_eq!(
                explicit_palette.color("input-surface"),
                Some(Rgba::rgb8(10, 20, 30))
            );
            assert_eq!(
                explicit_palette.color("transcript-input"),
                Some(Rgba::rgb8(40, 50, 60))
            );
        }
    }

    #[test]
    fn system_accent_source_resolves_dynamically_and_leaves_explicit_palettes_untouched() {
        for theme in Theme::ALL {
            let sys = Palette::system_accent(theme);
            assert_eq!(sys.source(), PaletteSource::SystemAccent);
            assert_eq!(sys.brand_index(), None);
            // Unresolved SystemAccent falls back cleanly to Default.
            assert_eq!(sys.color("accent"), Palette::from(theme).color("accent"));
            assert_eq!(sys.resolve_system_accent(None), Palette::from(theme));

            // Resolved SystemAccent derives dynamic AccentSeed palette.
            let resolved_blue = sys.resolve_system_accent(Some([0, 122, 255]));
            assert_eq!(
                resolved_blue.source(),
                PaletteSource::AccentSeed([0, 122, 255])
            );
            let resolved_purple = sys.resolve_system_accent(Some([149, 61, 150]));
            assert_ne!(resolved_blue, resolved_purple);
            assert_ne!(
                resolved_blue.color("accent"),
                resolved_purple.color("accent")
            );
            assert_eq!(resolved_blue.color("unknown-role"), None);

            // Preserves render alpha on scrim/hover-wash/text-selection.
            assert_eq!(
                resolved_blue.color("scrim").unwrap().a,
                proposal::render_color("scrim", theme).unwrap().a
            );

            // Explicit non-system palettes are never mutated by resolve_system_accent.
            let explicit_default = Palette::from(theme);
            assert_eq!(
                explicit_default.resolve_system_accent(Some([0, 122, 255])),
                explicit_default
            );
            let explicit_theme = Palette::for_theme_definition(theme, "clay").unwrap();
            assert_eq!(
                explicit_theme.resolve_system_accent(Some([0, 122, 255])),
                explicit_theme
            );
            let explicit_custom = Palette::from_custom(
                theme,
                CustomPaletteSource::new(9, "explicit", test_custom_color),
            );
            assert_eq!(
                explicit_custom.resolve_system_accent(Some([0, 122, 255])),
                explicit_custom
            );
        }

        assert!(
            Palette::from_accent_rgba(Theme::LIGHT, Rgba::new(f32::NAN, 0.5, 0.5, 1.0)).is_none()
        );
        assert_eq!(
            Palette::from_accent_rgba(Theme::DARK, Rgba::rgb8(0, 122, 255)),
            Some(Palette::from_accent_seed(Theme::DARK, [0, 122, 255]))
        );
    }

    #[test]
    fn custom_palette_walks_token_alias_chain_and_honors_specific_component_overrides() {
        fn semantic_status_failed(_id: usize, role: &str, _theme: Theme) -> Option<Rgba> {
            (role == "status-failed").then(|| Rgba::rgb8(180, 40, 40))
        }
        fn specific_dot_override(_id: usize, role: &str, _theme: Theme) -> Option<Rgba> {
            (role == "c-status-dot-succeeded").then(|| Rgba::rgb8(20, 120, 80))
        }

        let propagated = Palette::from_custom(
            Theme::LIGHT,
            CustomPaletteSource::new(201, "status-failed-override", semantic_status_failed),
        );
        assert_eq!(
            propagated.color("c-status-dot-failed"),
            Some(Rgba::rgb8(180, 40, 40))
        );
        assert_eq!(
            propagated.color("primary-text"),
            Palette::from(Theme::LIGHT).color("primary-text")
        );

        let targeted = Palette::from_custom(
            Theme::LIGHT,
            CustomPaletteSource::new(202, "dot-only-override", specific_dot_override),
        );
        assert_eq!(
            targeted.color("c-status-dot-succeeded"),
            Some(Rgba::rgb8(20, 120, 80))
        );
        assert_eq!(
            targeted.color("primary-text"),
            Palette::from(Theme::LIGHT).color("primary-text")
        );
    }
}
