//! Layout of styled Markdown uses one retained paragraph, including list markers
//! and table cells. Client text indices always address the projected UTF-16 text.
use super::*;
use tekes_ui_text::{FontFamily, Line, TextStyle};

#[derive(Clone, Debug, Default)]
pub(in crate::composition) struct BlockExtras {
    pub decoration: Decoration,
    pub inline: Vec<Range<usize>>,
    pub image: Option<Size>,
}

impl MarkdownDecorations {
    pub(super) fn gap(
        &self,
        profile: &MarkdownProfile,
        before: &ShapedBlockSpec,
        after: &ShapedBlockSpec,
    ) -> f32 {
        if matches!(before.extras.decoration, Decoration::Header)
            && after.kind == RichBlockKind::Code
        {
            return self.code_header_below;
        }
        if matches!(before.extras.decoration, Decoration::Table { .. })
            && matches!(
                after.extras.decoration,
                Decoration::Table { header: false, .. }
            )
        {
            return 0.;
        }
        let margins = |b: &ShapedBlockSpec| match b.extras.decoration {
            Decoration::Quote => (self.quote_above, self.quote_below),
            Decoration::Table { .. } => (self.table_above, self.table_below),
            Decoration::Header => (self.code_header_above, self.code_header_below),
            Decoration::Rule => (self.thematic_break_above, self.thematic_break_below),
            _ => {
                let face = profile.block(b.kind);
                (face.above, face.below)
            }
        };
        margins(before).1.max(margins(after).0)
    }

    pub(super) fn image_size(&self, natural: Size, width: f32, scale: f32) -> Size {
        let ratio = scale
            .min(width / natural.width)
            .min(self.image_max_height * scale / natural.height);
        Size::new(natural.width * ratio, natural.height * ratio)
    }
}

fn font(face: &MarkdownBlockStyle, scale: f32) -> TextStyle {
    TextStyle {
        family: face
            .family
            .clone()
            .map_or(FontFamily::SystemUi, FontFamily::Named),
        size: face.size * scale,
        weight: face.weight,
    }
}

/// Shift every coordinate that participates in paint, caret queries and hit testing.
fn translate(line: &mut Line, dx: f64) {
    line.width += dx;
    line.width_trimmed += dx;
    for (_, x) in &mut line.carets {
        *x += dx;
    }
    for g in &mut line.graphemes {
        g.x_start += dx;
        g.x_end += dx;
    }
    for run in &mut line.runs {
        for glyph in &mut run.glyphs {
            glyph.x += dx;
        }
    }
}

/// The temporary break between adjacent columns has exactly the same byte
/// and UTF-16 length as the original tab (or the space after a list marker).
fn join(left: &mut Line, right: Line) {
    left.carets.retain(|(i, _)| *i < right.utf16.start);
    if let Some(separator) = left.graphemes.last_mut()
        && separator.end == right.utf16.start
        && let Some((_, x)) = right.carets.first()
    {
        separator.x_end = *x;
    }
    left.bytes.end = right.bytes.end;
    left.utf16.end = right.utf16.end;
    left.has_newline = right.has_newline;
    left.width = right.width;
    left.width_trimmed = right.width_trimmed;
    left.height = left.height.max(right.height);
    left.ascent = left.ascent.max(right.ascent);
    left.descent = left.descent.max(right.descent);
    left.baseline_y = (left.height - left.ascent - left.descent) * 0.5 + left.ascent;
    left.carets.extend(right.carets);
    left.graphemes.extend(right.graphemes);
    left.runs.extend(right.runs);
}

pub(super) fn shape(
    host: &mut dyn TextSurfaceHost,
    value: &str,
    block: &ShapedBlockSpec,
    available: Option<f32>,
    profile: &MarkdownProfile,
    decorations: Option<&MarkdownDecorations>,
) -> Rc<Paragraph> {
    let scale = host.type_scale();
    let face = profile.block(block.kind);
    let mut base = font(face, scale);
    let kind = &block.extras.decoration;
    if let Some(d) = decorations {
        match kind {
            Decoration::Header => {
                base = font(&profile.code, scale);
                base.size = d.small_text_point_size * scale;
            }
            Decoration::Table { header: true, .. } => base.weight = 600,
            _ => {}
        }
    }
    let height = base.size * face.line_height_multiple;
    let mut shape_text = |text: &str, width: Option<f32>| {
        let paragraph = if !block.extras.inline.is_empty() && decorations.is_some() {
            host.shape_styled_runs(
                text,
                &base,
                &font(&profile.code, scale),
                &block.extras.inline,
                height,
                width,
            )
        } else {
            host.shape_styled_surface(text, &base, height, width)
        };
        paragraph.unwrap_or_else(|| host.shape_surface(text, block.role, width))
    };
    let Some(d) = decorations else {
        return shape_text(value, available);
    };
    match *kind {
        Decoration::Rule => {
            let mut p = shape_text(value, None);
            let first = Rc::make_mut(&mut p);
            first.default_line_height = f64::from(d.rule_thickness * scale);
            for l in &mut first.lines {
                l.runs.clear();
                l.height = first.default_line_height;
                l.baseline_y = l.top + l.height;
            }
            p
        }
        Decoration::List { marker_bytes, .. } => {
            let mut split = value.to_owned();
            split.replace_range(marker_bytes..marker_bytes + 1, "\n");
            let natural = shape_text(&split, None);
            let Some(marker) = natural.lines.first() else {
                return natural;
            };
            let marker_width = marker.width_trimmed;
            let column = f64::from(d.list_marker_column_width * scale).max(marker_width);
            let offset = column + f64::from(d.list_marker_gap * scale);
            let mut p = if let Some(w) = available {
                let body_width = (f64::from(w) - offset).max(1.);
                if body_width < marker_width {
                    return shape_text(value, available);
                }
                shape_text(&split, Some(body_width as f32))
            } else {
                natural
            };
            let paragraph = Rc::make_mut(&mut p);
            if paragraph.lines.len() < 2 {
                return shape_text(value, available);
            }
            translate(&mut paragraph.lines[0], column - marker_width);
            for line in &mut paragraph.lines[1..] {
                translate(line, offset);
            }
            let first_body = paragraph.lines.remove(1);
            join(&mut paragraph.lines[0], first_body);
            let mut y = 0.;
            for line in &mut paragraph.lines {
                line.baseline_y += y - line.top;
                line.top = y;
                y += line.height;
            }
            p
        }
        Decoration::Table { columns, .. } => {
            let split = value.replace('\t', "\n");
            let mut p = shape_text(&split, None);
            let paragraph = Rc::make_mut(&mut p);
            let padding = f64::from(d.table_cell_padding_horizontal * scale);
            let natural = paragraph
                .lines
                .iter()
                .map(|l| l.width_trimmed)
                .fold(0., f64::max);
            let stride = available.map_or(natural + 2. * padding, |w| {
                (f64::from(w) + 2. * padding) / columns as f64
            });
            if natural + 2. * padding > stride {
                // Preserve logical row order on narrow surfaces: each cell can
                // wrap independently without a second hit-test coordinate space.
                return shape_text(&split, available);
            }
            if paragraph.lines.len() < columns {
                return shape_text(value, available);
            }
            for col in 1..columns {
                let mut cell = paragraph.lines.remove(1);
                translate(&mut cell, stride * col as f64);
                join(&mut paragraph.lines[0], cell);
            }
            p
        }
        _ => shape_text(value, available),
    }
}

impl RichContent {
    /// Include non-text material when exposing the block frames used for
    /// scrolling and viewport clipping. The caption stays selectable.
    pub(super) fn expand_decorated_frames(&self, geometry: &mut [RichBlockGeometry]) {
        let Some(d) = self
            .preferences
            .as_ref()
            .and_then(|p| p.decorations.as_ref())
        else {
            return;
        };
        let surface = &self.field.surface;
        let scale = surface.type_scale();
        for g in geometry {
            match &self.document.blocks()[g.index].decoration {
                Decoration::Table { .. } => {
                    let pad = d.table_cell_padding_vertical * scale;
                    g.frame.origin.y -= pad;
                    g.frame.size.height += 2. * pad;
                }
                #[cfg(feature = "bitmap-images")]
                Decoration::Image(key) => {
                    let Some(size) = self
                        .images
                        .get(key)
                        .and_then(ImageContent::displayed_logical_size)
                    else {
                        continue;
                    };
                    let height = d
                        .image_size(size, surface.width().unwrap_or(f32::INFINITY), scale)
                        .height;
                    g.frame.origin.y -= height;
                    g.frame.size.height += height;
                }
                _ => continue,
            }
            g.visible = surface
                .visible_frame()
                .and_then(|clip| clip.intersection(&g.frame));
        }
    }

    pub(super) fn paint_markdown_decorations(
        &mut self,
        s: &mut Scene,
        _text: &mut dyn ButtonTextRenderer,
        theme: ContentTheme,
        geometry: &[RichBlockGeometry],
    ) {
        use tekes_ui_scene::Quad;
        let Some(d) = self
            .preferences
            .as_ref()
            .and_then(|p| p.decorations.as_ref())
        else {
            return;
        };
        let surface = &self.field.surface;
        let Some(clip) = surface.visible_frame() else {
            return;
        };
        let scale = surface.type_scale();
        let fill = |color| d.fill(color, theme.palette);
        s.push_clip(clip);
        for g in geometry.iter().filter(|g| g.visible.is_some()) {
            let block = &self.document.blocks()[g.index];
            let frame = g.frame;
            match &block.decoration {
                Decoration::Quote if d.quote_bar_width > 0. => {
                    let rect = Rect::new(
                        frame.min_x(),
                        frame.min_y(),
                        d.quote_bar_width * scale,
                        frame.size.height,
                    );
                    s.push_quad(
                        Quad::new(rect, fill(d.quote_bar))
                            .with_corner_radius(d.quote_bar_corner_radius * scale),
                    );
                }
                Decoration::Rule if d.rule_thickness > 0. => {
                    s.push_quad(Quad::new(frame, fill(d.rule)))
                }
                Decoration::Table { header, .. } => {
                    let thickness = scale;
                    let rect = Rect::new(
                        frame.min_x(),
                        frame.max_y() - thickness,
                        frame.size.width,
                        thickness,
                    );
                    s.push_quad(Quad::new(
                        rect,
                        fill(if *header {
                            d.table_header_rule
                        } else {
                            d.table_row_rule
                        }),
                    ));
                }
                #[cfg(feature = "bitmap-images")]
                Decoration::Image(key) => {
                    if let Some(image) = self.images.get_mut(key)
                        && let Some(natural) = image.displayed_logical_size()
                    {
                        let size =
                            d.image_size(natural, surface.width().unwrap_or(f32::INFINITY), scale);
                        let dest = Rect::new(frame.min_x(), frame.min_y(), size.width, size.height);
                        if dest.intersection(&clip).is_some() {
                            image.arrange(_text, dest, clip);
                            if let Err(error) = paint_image(
                                s,
                                image,
                                _text,
                                dest,
                                theme,
                                d.image_corner_radius * scale,
                            ) {
                                s.record_composition_error(error);
                            }
                        }
                    }
                }
                _ => {}
            }
            for local in &block.inline_code {
                let range = block.display.start + local.start..block.display.start + local.end;
                for rect in surface_link_rects(surface, &range) {
                    let dx = d.inline_code_horizontal_inflation * scale;
                    let dy = d.inline_code_vertical_inflation * scale;
                    let rect = Rect::new(
                        rect.min_x() - dx,
                        rect.min_y() - dy,
                        rect.size.width + 2. * dx,
                        rect.size.height + 2. * dy,
                    );
                    s.push_quad(
                        Quad::new(rect, fill(d.inline_code_fill))
                            .with_corner_radius(d.inline_code_corner_radius * scale),
                    );
                }
            }
        }
        s.pop_clip();
    }
}

#[cfg(feature = "bitmap-images")]
fn paint_image(
    scene: &mut Scene,
    image: &mut ImageContent,
    text: &mut dyn ButtonTextRenderer,
    frame: Rect,
    theme: ContentTheme,
    radius: f32,
) -> Result<(), tekes_ui_scene::FragmentError> {
    use tekes_ui_scene::{ClipShape, CornerRadii, ShapeTable};
    let mut table = ShapeTable::new(1, 1);
    let key = table.intern(ClipShape::normalize(
        frame,
        CornerRadii::uniform(radius),
        Point::default(),
    )?)?;
    scene.try_import_clip_shapes(&table, Default::default())?;
    scene.push_shape_clip(key);
    image.paint(scene, text, frame, frame, theme);
    scene.pop_clip();
    Ok(())
}
