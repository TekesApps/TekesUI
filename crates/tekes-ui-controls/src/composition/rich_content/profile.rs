//! Resolved typography in design points. The host owns profile persistence,
//! validation and conversion of relative heading sizes to point sizes.
use super::{Palette, Rgba, RichBlockKind};

/// Non-premultiplied, encoded sRGB components in red, green, blue, alpha order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkdownColor {
    pub light: [f32; 4],
    pub dark: [f32; 4],
}

impl MarkdownColor {
    pub(super) fn resolve(self, palette: Palette) -> Rgba {
        let [r, g, b, a] = match palette.theme.appearance {
            tekes_ui_tokens::Appearance::Light => self.light,
            tekes_ui_tokens::Appearance::Dark => self.dark,
        };
        Rgba::new(r, g, b, a)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MarkdownInk {
    Primary,
    Secondary,
    Custom(MarkdownColor),
}

impl MarkdownInk {
    pub(super) fn resolve(self, palette: Palette) -> Rgba {
        let usage = match self {
            Self::Primary => "content",
            Self::Secondary => "data-category-label",
            Self::Custom(color) => return color.resolve(palette),
        };
        tekes_ui_tokens::surface_palette::resolve_surface(palette, "canvas", usage, "rest")
            .expect("Markdown reader Surface packet")
            .text
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownBlockStyle {
    /// None selects the system UI face. A named face follows native font fallback.
    pub family: Option<String>,
    pub size: f32,
    pub weight: u16,
    pub line_height_multiple: f32,
    pub above: f32,
    pub below: f32,
    pub ink: MarkdownInk,
}

/// A reader profile. Use positive sizes and line heights, weights 100–900,
/// nonnegative distances and colors in 0..=1. Values precede host zoom.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownProfile {
    pub body: MarkdownBlockStyle,
    /// H1, H2, H3, and the shared H4–H6 style.
    pub headings: [MarkdownBlockStyle; 4],
    pub bullet: MarkdownBlockStyle,
    pub code: MarkdownBlockStyle,
    pub code_inset_horizontal: f32,
    pub code_inset_vertical: f32,
    pub code_corner_radius: f32,
    pub list_item_gap: f32,
    pub code_fill: MarkdownColor,
    pub code_keyword: MarkdownColor,
    pub code_comment: MarkdownColor,
    pub code_string: MarkdownColor,
    pub code_number: MarkdownColor,
    pub code_type: MarkdownColor,
    pub code_function: MarkdownColor,
}

impl MarkdownProfile {
    pub(super) fn block(&self, kind: RichBlockKind) -> &MarkdownBlockStyle {
        match kind {
            RichBlockKind::Paragraph => &self.body,
            RichBlockKind::Heading { level } => &self.headings[usize::from(level.clamp(1, 4) - 1)],
            RichBlockKind::Bullet => &self.bullet,
            RichBlockKind::Code => &self.code,
            RichBlockKind::Diff { .. } => unreachable!("diff readers use role typography"),
        }
    }
}

impl Default for MarkdownProfile {
    fn default() -> Self {
        let block = |size, weight, line_height_multiple, above, below| MarkdownBlockStyle {
            family: None,
            size,
            weight,
            line_height_multiple,
            above,
            below,
            ink: MarkdownInk::Primary,
        };
        Self {
            body: block(14., 400, 1.45, 0., 10.),
            headings: [
                block(22., 700, 1.2, 32., 12.),
                block(18., 600, 1.25, 18., 8.),
                block(16., 600, 1.3, 20., 6.),
                MarkdownBlockStyle {
                    ink: MarkdownInk::Secondary,
                    ..block(14., 600, 1.3, 16., 4.)
                },
            ],
            bullet: block(14., 400, 1.45, 4., 10.),
            code: MarkdownBlockStyle {
                family: Some("Menlo".into()),
                ..block(14., 400, 1.4, 14., 14.)
            },
            code_inset_horizontal: 14.,
            code_inset_vertical: 12.,
            code_corner_radius: 10.,
            list_item_gap: 4.,
            code_fill: MarkdownColor {
                light: [0.47, 0.49, 0.53, 0.07],
                dark: [1., 1., 1., 0.045],
            },
            code_keyword: MarkdownColor {
                light: [0.50, 0.29, 0.59, 1.],
                dark: [0.83, 0.65, 0.91, 1.],
            },
            code_comment: MarkdownColor {
                light: [0., 0., 0., 0.48],
                dark: [1., 1., 1., 0.45],
            },
            code_string: MarkdownColor {
                light: [0.08, 0.47, 0.22, 1.],
                dark: [0.53, 0.80, 0.59, 1.],
            },
            code_number: MarkdownColor {
                light: [0.57, 0.32, 0.01, 1.],
                dark: [0.92, 0.67, 0.44, 1.],
            },
            code_type: MarkdownColor {
                light: [0.02, 0.44, 0.48, 1.],
                dark: [0.35, 0.80, 0.85, 1.],
            },
            code_function: MarkdownColor {
                light: [0.22, 0.38, 0.68, 1.],
                dark: [0.58, 0.73, 0.99, 1.],
            },
        }
    }
}

/// Additional design-point metrics and decoration colors for styled Markdown.
/// Distances are nonnegative; the contrast multiplier applies to alpha only.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownDecorations {
    pub small_text_point_size: f32,
    pub code_header_above: f32,
    pub code_header_below: f32,
    pub code_header_leading_inset: f32,
    pub inline_code_corner_radius: f32,
    pub inline_code_horizontal_inflation: f32,
    pub inline_code_vertical_inflation: f32,
    pub quote_above: f32,
    pub quote_below: f32,
    pub quote_leading_indent: f32,
    pub quote_bar_width: f32,
    pub quote_bar_corner_radius: f32,
    pub list_marker_column_width: f32,
    pub list_marker_gap: f32,
    pub list_indent_step: f32,
    pub table_above: f32,
    pub table_below: f32,
    pub table_cell_padding_horizontal: f32,
    pub table_cell_padding_vertical: f32,
    pub thematic_break_above: f32,
    pub thematic_break_below: f32,
    pub rule_thickness: f32,
    pub image_max_height: f32,
    pub image_corner_radius: f32,
    pub increase_contrast_alpha_boost: f32,
    pub inline_code_fill: MarkdownColor,
    pub quote_bar: MarkdownColor,
    pub rule: MarkdownColor,
    pub table_header_rule: MarkdownColor,
    pub table_row_rule: MarkdownColor,
}

impl Default for MarkdownDecorations {
    fn default() -> Self {
        Self {
            small_text_point_size: 12.0,
            code_header_above: 14.0,
            code_header_below: 2.0,
            code_header_leading_inset: 14.0,
            inline_code_corner_radius: 4.0,
            inline_code_horizontal_inflation: 3.0,
            inline_code_vertical_inflation: 1.0,
            quote_above: 14.0,
            quote_below: 14.0,
            quote_leading_indent: 16.0,
            quote_bar_width: 2.0,
            quote_bar_corner_radius: 1.0,
            list_marker_column_width: 16.0,
            list_marker_gap: 6.0,
            list_indent_step: 22.0,
            table_above: 14.0,
            table_below: 16.0,
            table_cell_padding_horizontal: 12.0,
            table_cell_padding_vertical: 7.0,
            thematic_break_above: 28.0,
            thematic_break_below: 28.0,
            rule_thickness: 1.0,
            image_max_height: 320.0,
            image_corner_radius: 12.0,
            increase_contrast_alpha_boost: 1.6,
            inline_code_fill: MarkdownColor {
                light: [0.47, 0.49, 0.53, 0.11],
                dark: [1.0, 1.0, 1.0, 0.09],
            },
            quote_bar: MarkdownColor {
                light: [0.0, 0.0, 0.0, 0.16],
                dark: [1.0, 1.0, 1.0, 0.22],
            },
            rule: MarkdownColor {
                light: [0.0, 0.0, 0.0, 0.08],
                dark: [1.0, 1.0, 1.0, 0.1],
            },
            table_header_rule: MarkdownColor {
                light: [0.0, 0.0, 0.0, 0.16],
                dark: [1.0, 1.0, 1.0, 0.2],
            },
            table_row_rule: MarkdownColor {
                light: [0.0, 0.0, 0.0, 0.06],
                dark: [1.0, 1.0, 1.0, 0.07],
            },
        }
    }
}

impl MarkdownDecorations {
    pub(super) fn fill(&self, pair: MarkdownColor, palette: Palette) -> Rgba {
        let color = pair.resolve(palette);
        if palette.theme.contrast == tekes_ui_tokens::Contrast::Increased {
            color.with_alpha((color.a * self.increase_contrast_alpha_boost).min(1.))
        } else {
            color
        }
    }
}
