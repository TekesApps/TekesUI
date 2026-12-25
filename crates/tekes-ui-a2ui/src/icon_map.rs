//! Explicit mapping of all 59 official A2UI v1.0 Basic Catalog camelCase icon names
//! to canonical `tekes-ui-icons::Glyph` names, with an honest gap inventory.

/// Resolution outcome for an A2UI v1.0 Basic Catalog icon name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconMapping {
    /// Direct 1:1 semantic glyph in `tekes-ui-icons`.
    Exact(&'static str),
    /// Closest approved `tekes-ui-icons` glyph (no exact artwork in current catalog).
    SemanticAlias(&'static str),
    /// No dedicated glyph exists yet; falls back to `tekes-unknown-fallback` and is listed in [`BASIC_ICON_GAPS`].
    GapFallback(&'static str),
}

impl IconMapping {
    /// Returns the glyph name. V3 callers resolve it with [`BASIC_V3_ICON_EXTENSIONS`].
    pub const fn canonical_glyph_name(self) -> &'static str {
        match self {
            Self::Exact(name) | Self::SemanticAlias(name) | Self::GapFallback(name) => name,
        }
    }

    pub const fn is_gap(self) -> bool {
        matches!(self, Self::GapFallback(_))
    }
}

/// Legacy v1/v2 gaps in the core icon catalog. V3 supplies dedicated extension artwork.
pub const BASIC_ICON_GAPS: &[(&str, &str)] = &[
    ("camera", "no dedicated camera glyph"),
    ("call", "no dedicated phone call glyph"),
    ("fastForward", "no dedicated fast-forward glyph"),
    ("locationOn", "no dedicated map pin glyph"),
    ("payment", "no dedicated payment card glyph"),
    ("phone", "no dedicated phone glyph"),
    ("print", "no dedicated printer glyph"),
    ("shoppingCart", "no dedicated shopping cart glyph"),
    ("skipNext", "no dedicated skip-next media glyph"),
    ("skipPrevious", "no dedicated skip-previous media glyph"),
    ("starHalf", "no dedicated half-star glyph"),
    ("starOff", "no dedicated outline-star glyph"),
    ("volumeDown", "no dedicated volume-down glyph"),
    ("volumeMute", "no dedicated volume-mute glyph"),
    ("volumeOff", "no dedicated volume-off glyph"),
    ("volumeUp", "no dedicated volume-up glyph"),
];

/// Map an official A2UI v1.0 Basic Catalog camelCase icon name to a canonical `tekes-ui-icons::Glyph`.
///
/// Every returned canonical name is verified against `tekes_ui_icons::Glyph::named`.
pub fn map_basic_icon_name(name: &str) -> IconMapping {
    match name {
        "accountCircle" => IconMapping::Exact("tekes-profile"),
        "add" => IconMapping::Exact("tekes-new"),
        "arrowBack" => IconMapping::Exact("tekes-back"),
        "arrowForward" => IconMapping::Exact("tekes-forward"),
        "attachFile" => IconMapping::Exact("tekes-attach"),
        "calendarToday" => IconMapping::SemanticAlias("tekes-time"),
        "call" => IconMapping::GapFallback("tekes-unknown-fallback"),
        "camera" => IconMapping::GapFallback("tekes-image"),
        "check" => IconMapping::Exact("tekes-confirm"),
        "close" => IconMapping::Exact("tekes-remove-one"),
        "delete" => IconMapping::Exact("tekes-delete"),
        "download" => IconMapping::SemanticAlias("tekes-file-generic"),
        "edit" => IconMapping::Exact("tekes-edit"),
        "event" => IconMapping::Exact("tekes-scheduled"),
        "error" => IconMapping::Exact("tekes-error"),
        "fastForward" => IconMapping::GapFallback("tekes-forward"),
        "favorite" => IconMapping::SemanticAlias("tekes-thumbs-up-fill"),
        "favoriteOff" => IconMapping::SemanticAlias("tekes-thumbs-up"),
        "folder" => IconMapping::Exact("tekes-folder"),
        "help" => IconMapping::SemanticAlias("tekes-info"),
        "home" => IconMapping::SemanticAlias("tekes-new-project"),
        "info" => IconMapping::Exact("tekes-info"),
        "locationOn" => IconMapping::GapFallback("tekes-pin"),
        "lock" => IconMapping::Exact("tekes-lock-fill"),
        "lockOpen" => IconMapping::SemanticAlias("tekes-access-full"),
        "mail" => IconMapping::SemanticAlias("tekes-chat"),
        "menu" => IconMapping::Exact("tekes-popup-menu"),
        "moreVert" => IconMapping::Exact("tekes-more"),
        "moreHoriz" => IconMapping::SemanticAlias("tekes-more"),
        "notificationsOff" => IconMapping::SemanticAlias("tekes-hide"),
        "notifications" => IconMapping::SemanticAlias("tekes-info"),
        "pause" => IconMapping::Exact("tekes-pause"),
        "payment" => IconMapping::GapFallback("tekes-oauth-key"),
        "person" => IconMapping::Exact("tekes-profile"),
        "phone" => IconMapping::GapFallback("tekes-unknown-fallback"),
        "photo" => IconMapping::Exact("tekes-image"),
        "play" => IconMapping::Exact("tekes-resume"),
        "print" => IconMapping::GapFallback("tekes-file-text"),
        "refresh" => IconMapping::Exact("tekes-refresh"),
        "rewind" => IconMapping::Exact("tekes-rewind"),
        "search" => IconMapping::Exact("tekes-search"),
        "send" => IconMapping::Exact("tekes-send"),
        "settings" => IconMapping::Exact("tekes-settings"),
        "share" => IconMapping::Exact("tekes-open-external"),
        "shoppingCart" => IconMapping::GapFallback("tekes-unknown-fallback"),
        "skipNext" => IconMapping::GapFallback("tekes-forward"),
        "skipPrevious" => IconMapping::GapFallback("tekes-back"),
        "star" => IconMapping::SemanticAlias("tekes-pinned"),
        "starHalf" => IconMapping::GapFallback("tekes-pin"),
        "starOff" => IconMapping::GapFallback("tekes-pin"),
        "stop" => IconMapping::Exact("tekes-stop"),
        "upload" => IconMapping::SemanticAlias("tekes-unpushed"),
        "visibility" => IconMapping::Exact("tekes-show"),
        "visibilityOff" => IconMapping::Exact("tekes-hide"),
        "volumeDown" => IconMapping::GapFallback("tekes-unknown-fallback"),
        "volumeMute" => IconMapping::GapFallback("tekes-unknown-fallback"),
        "volumeOff" => IconMapping::GapFallback("tekes-unknown-fallback"),
        "volumeUp" => IconMapping::GapFallback("tekes-unknown-fallback"),
        "warning" => IconMapping::Exact("tekes-warning"),
        _ => IconMapping::GapFallback("tekes-unknown-fallback"),
    }
}

// Original A2UI extension artwork. The 24 pt artboard, rounded 1.25 pt contours
// and currentColor follow the Gold7 C core glyphs. These are not npm/core assets.
macro_rules! icon_extensions {
    ($($wire:literal => $name:literal, $body:literal;)+) => {
        /// Merge into the host's existing SvgIconCache or AppWindow extension list
        /// when installing Basic Core v3. Keep the glyphs available for all frames.
        pub const BASIC_V3_ICON_EXTENSIONS: &[tekes_ui_icons::Glyph] = &[
            $(tekes_ui_icons::Glyph {
                name: concat!("tekes-a2ui-", $name),
                svg: concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round">"#,
                    $body,
                    "</svg>"
                ),
            },)+
        ];

        /// V3 resolution includes dedicated extension glyphs for the legacy gaps.
        pub fn map_basic_v3_icon_name(name: &str) -> IconMapping {
            match name {
                $($wire => IconMapping::Exact(concat!("tekes-a2ui-", $name)),)+
                _ => map_basic_icon_name(name),
            }
        }
    }
}

icon_extensions! {
    "camera" => "camera", r#"<path d="M6 7 Q7.3 7 8 5.5 Q8.5 4 10 4 H14 Q15.5 4 16 5.5 Q16.7 7 18 7 H18.5 Q21.5 7 21.5 10 V16.5 Q21.5 19.5 18.5 19.5 H5.5 Q2.5 19.5 2.5 16.5 V10 Q2.5 7 5.5 7 Z"/><circle cx="12" cy="13" r="3.8"/><path d="M18.3 9.8h.2"/>"#;
    "call" => "call", r#"<path d="M4.1 4.6 Q6.6 2.2 7.7 4.5 L9.4 8 Q10 9.2 8.8 10.2 L7.7 11.1 Q9.7 14.8 13.1 16.3 L14.2 14.9 Q15 13.9 16.3 14.5 L20 16.3 Q21.9 17.3 19.6 19.8 C16.2 23.2 9.4 18.4 6.6 15.1 C3.8 11.8 1.5 7.3 4.1 4.6 Z M13.8 7.4 Q16.3 7.7 16.7 10.2 M13.8 3.5 Q20.1 4 20.6 10.2"/>"#;
    "phone" => "phone", r#"<rect x="5.7" y="2" width="12.6" height="20" rx="3"/><path d="M10 4.8 H14 M10.4 19.1 H13.6"/>"#;
    "fastForward" => "fast-forward", r#"<path d="M3 6 Q3 4 4.7 5.3 L11.8 11 Q13 12 11.8 13 L4.7 18.7 Q3 20 3 18 Z M12.5 6 Q12.5 4 14.2 5.3 L21.3 11 Q22.5 12 21.3 13 L14.2 18.7 Q12.5 20 12.5 18 Z"/>"#;
    "locationOn" => "location-on", r#"<path d="M19.5 10 C19.5 14 14.7 19.1 12.8 21 Q12 21.8 11.2 21 C9.3 19.1 4.5 14 4.5 10 A7.5 7.5 0 0 1 19.5 10 Z"/><circle cx="12" cy="10" r="2.8"/>"#;
    "payment" => "payment", r#"<rect x="2" y="5" width="20" height="14" rx="3"/><path d="M2 9 H22 M5.5 15 H9 M12 15 H13"/>"#;
    "print" => "print", r#"<path d="M6 8 V4 Q6 2.5 7.5 2.5 H16.5 Q18 2.5 18 4 V8 M6 17 H5 Q2 17 2 14 V11 Q2 8 5 8 H19 Q22 8 22 11 V14 Q22 17 19 17 H18 M17.5 11 H18.5 M9 17.5 H15"/><rect x="6" y="14" width="12" height="7.5" rx="1.5"/>"#;
    "shoppingCart" => "shopping-cart", r#"<path d="M2 3.5 H3.5 Q5 3.5 5.4 5.4 L7.4 14.5 Q7.8 16 9.5 16 H18 M5.8 7 H20 Q21.7 7 21 8.8 L19.6 12 Q19.2 13 18 13 H7.2"/><circle cx="9.5" cy="19.6" r="1.4"/><circle cx="17.4" cy="19.6" r="1.4"/>"#;
    "skipNext" => "skip-next", r#"<path d="M5 5.7 Q5 3.9 6.6 5 L16 11 Q17.4 12 16 13 L6.6 19 Q5 20.1 5 18.3 Z M19 4.5 V19.5"/>"#;
    "skipPrevious" => "skip-previous", r#"<path d="M19 5.7 Q19 3.9 17.4 5 L8 11 Q6.6 12 8 13 L17.4 19 Q19 20.1 19 18.3 Z M5 4.5 V19.5"/>"#;
    "starHalf" => "star-half", r#"<path fill="currentColor" stroke="none" d="M12 2.8 V17.9 L6.8 20.7 Q5.7 21.3 5.9 20 L6.9 14.3 L2.7 10.2 Q1.9 9.4 3 9.2 L8.8 8.3 L11.4 3 Q11.6 2.6 12 2.8Z"/><path d="M11.4 3 Q12 1.8 12.6 3 L15.2 8.3 L21 9.2 Q22.1 9.4 21.3 10.2 L17.1 14.3 L18.1 20 Q18.3 21.3 17.2 20.7 L12 17.9 L6.8 20.7 Q5.7 21.3 5.9 20 L6.9 14.3 L2.7 10.2 Q1.9 9.4 3 9.2 L8.8 8.3 Z"/>"#;
    "starOff" => "star-off", r#"<path d="M11.4 3 Q12 1.8 12.6 3 L15.2 8.3 L21 9.2 Q22.1 9.4 21.3 10.2 L17.1 14.3 L18.1 20 Q18.3 21.3 17.2 20.7 L12 17.9 L6.8 20.7 Q5.7 21.3 5.9 20 L6.9 14.3 L2.7 10.2 Q1.9 9.4 3 9.2 L8.8 8.3 Z"/>"#;
    "volumeMute" => "volume-mute", r#"<path d="M4 8.5 H7 L11.5 4.8 Q13 3.5 13 5.5 V18.5 Q13 20.5 11.5 19.2 L7 15.5 H4 Q2.5 15.5 2.5 14 V10 Q2.5 8.5 4 8.5 Z"/>"#;
    "volumeDown" => "volume-down", r#"<path d="M4 8.5 H7 L11.5 4.8 Q13 3.5 13 5.5 V18.5 Q13 20.5 11.5 19.2 L7 15.5 H4 Q2.5 15.5 2.5 14 V10 Q2.5 8.5 4 8.5 Z M16.5 8.5 Q19.8 12 16.5 15.5"/>"#;
    "volumeOff" => "volume-off", r#"<path d="M4 8.5 H7 L11.5 4.8 Q13 3.5 13 5.5 V18.5 Q13 20.5 11.5 19.2 L7 15.5 H4 Q2.5 15.5 2.5 14 V10 Q2.5 8.5 4 8.5 Z M16.7 9.4 L21.7 14.6 M16.7 14.6 L21.7 9.4"/>"#;
    "volumeUp" => "volume-up", r#"<path d="M4 8.5 H7 L11.5 4.8 Q13 3.5 13 5.5 V18.5 Q13 20.5 11.5 19.2 L7 15.5 H4 Q2.5 15.5 2.5 14 V10 Q2.5 8.5 4 8.5 Z M16 8.5 Q19.3 12 16 15.5 M18.8 5.6 Q24.4 12 18.8 18.4"/>"#;
}
