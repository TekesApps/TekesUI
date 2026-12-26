//! Layout of styled Markdown uses one retained paragraph, including list markers
//! and table cells. Client text indices always address the projected UTF-16 text.
use super::*;
use tekes_ui_text::{FontFamily, Line, TextStyle};

#[derive(Clone, Debug, Default)]
pub(in crate::composition) struct BlockExtras {
    pub decoration: Decoration,
    pub inline: Vec<Range<usize>>,
    pub inline_styles: Vec<super::rich_document::RichInlineSpan>,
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
        italic: false,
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

fn rebase_line(line: &mut Line, utf16_offset: usize, byte_offset: usize) {
    if utf16_offset == 0 && byte_offset == 0 {
        return;
    }
    line.utf16.start += utf16_offset;
    line.utf16.end += utf16_offset;
    line.bytes.start += byte_offset;
    line.bytes.end += byte_offset;
    for (caret, _) in &mut line.carets {
        *caret += utf16_offset;
    }
    for g in &mut line.graphemes {
        g.start += utf16_offset;
        g.end += utf16_offset;
    }
    for run in &mut line.runs {
        run.utf16.start += utf16_offset;
        run.utf16.end += utf16_offset;
        for glyph in &mut run.glyphs {
            glyph.utf16_index += utf16_offset;
            glyph.cluster_utf16.start += utf16_offset;
            glyph.cluster_utf16.end += utf16_offset;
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
    left.width = left.width.max(right.width);
    left.width_trimmed = left.width_trimmed.max(right.width_trimmed);
    left.height = left.height.max(right.height);
    left.ascent = left.ascent.max(right.ascent);
    left.descent = left.descent.max(right.descent);
    left.baseline_y = (left.height - left.ascent - left.descent) * 0.5 + left.ascent;
    left.carets.extend(right.carets);
    left.graphemes.extend(right.graphemes);
    left.runs.extend(right.runs);
}

/// Vertical top padding inside the unified code-block container above a
/// `Decoration::Header` language label (design points before `type_scale`).
pub(super) const CODE_HEADER_TOP_PADDING: f32 = 6.0;

/// Minimum readable column width (design points before `type_scale`) for
/// content-weighted Markdown table layout.
const TABLE_MIN_COLUMN_WIDTH: f32 = 48.0;
const TABLE_MIN_WEIGHT: f32 = 16.0;

pub(super) fn code_header_top_padding(scale: f32) -> f32 {
    CODE_HEADER_TOP_PADDING * scale
}

fn char_before_utf16(text: &str, utf16_pos: usize) -> Option<char> {
    if utf16_pos == 0 {
        return None;
    }
    let mut off = 0usize;
    let mut prev = None;
    for ch in text.chars() {
        if off == utf16_pos {
            return prev;
        }
        off += ch.len_utf16();
        prev = Some(ch);
    }
    if off == utf16_pos { prev } else { None }
}

fn char_at_utf16(text: &str, utf16_pos: usize) -> Option<char> {
    let mut off = 0usize;
    for ch in text.chars() {
        if off == utf16_pos {
            return Some(ch);
        }
        off += ch.len_utf16();
        if off > utf16_pos {
            return None;
        }
    }
    None
}

/// Reserve horizontal advance around inline code spans inside the shaped
/// paragraph so pill backgrounds never bleed over adjacent punctuation or prose
/// while keeping glyphs, carets, selection, and hit-testing in one coordinate space.
fn pad_inline_code_spans(
    paragraph: &mut Paragraph,
    text: &str,
    spans: &[Range<usize>],
    d: &MarkdownDecorations,
    scale: f32,
) {
    let dx = f64::from(d.inline_code_horizontal_inflation * scale).max(0.0);
    if dx <= 0.0 || spans.is_empty() {
        return;
    }
    let outer_gap = f64::from(1.5 * scale).min(dx);
    for line in &mut paragraph.lines {
        if line.utf16.is_empty() {
            continue;
        }
        if line.graphemes.iter().any(|g| g.x_end < g.x_start) {
            continue;
        }
        let line_str = text.get(line.bytes.clone()).unwrap_or("");
        let visible_str = line_str.trim_end_matches(['\n', '\r', '\u{2028}', '\u{2029}']);
        let content_end = line.utf16.start + visible_str.encode_utf16().count();
        let mut segments: Vec<(usize, usize, f64, f64)> = Vec::new();
        for span in spans {
            let seg_start = span.start.max(line.utf16.start);
            let seg_end = span.end.min(content_end);
            if seg_start >= seg_end {
                continue;
            }
            let lead = if seg_start == line.utf16.start
                || char_before_utf16(text, seg_start).is_some_and(char::is_whitespace)
            {
                dx
            } else {
                dx + outer_gap
            };
            let trail = if seg_end >= content_end
                || char_at_utf16(text, seg_end).is_some_and(char::is_whitespace)
            {
                dx
            } else {
                dx + outer_gap
            };
            segments.push((seg_start, seg_end, lead, trail));
        }
        if segments.is_empty() {
            continue;
        }
        segments.sort_by_key(|s| s.0);
        let shift_at_start = |pos: usize| -> f64 {
            let mut sum = 0.0;
            for &(s, e, lead, trail) in &segments {
                if s <= pos {
                    sum += lead;
                }
                if e <= pos {
                    sum += trail;
                }
            }
            sum
        };
        let shift_at_end = |pos: usize| -> f64 {
            let mut sum = 0.0;
            for &(s, e, lead, trail) in &segments {
                if s < pos {
                    sum += lead;
                }
                if e < pos {
                    sum += trail;
                }
            }
            sum
        };
        for run in &mut line.runs {
            for glyph in &mut run.glyphs {
                glyph.x += shift_at_start(glyph.utf16_index);
            }
        }
        for g in &mut line.graphemes {
            g.x_start += shift_at_start(g.start);
            g.x_end += shift_at_end(g.end);
        }
        if line.graphemes.is_empty() {
            let mut rebuilt = Vec::with_capacity(line.carets.len() + segments.len() * 2);
            for &(idx, x) in &line.carets {
                let s_end = shift_at_end(idx);
                let s_start = shift_at_start(idx);
                if (s_start - s_end).abs() > 1e-6 {
                    if idx > line.utf16.start {
                        rebuilt.push((idx, x + s_end));
                    }
                    if idx < content_end {
                        rebuilt.push((idx, x + s_start));
                    } else if idx == line.utf16.start {
                        rebuilt.push((idx, x + s_end));
                    }
                } else {
                    rebuilt.push((idx, x + s_start));
                }
            }
            line.carets = rebuilt;
        } else {
            for (idx, x) in &mut line.carets {
                if *idx < content_end {
                    *x += shift_at_start(*idx);
                } else {
                    *x += shift_at_end(*idx);
                }
            }
        }
        let total_shift: f64 = segments.iter().map(|s| s.2 + s.3).sum();
        line.width += total_shift;
        line.width_trimmed += total_shift;
    }
    paragraph.width = paragraph
        .lines
        .iter()
        .map(|l| l.width)
        .fold(0.0_f64, f64::max);
}

/// Allocate content-weighted column text widths for a Markdown table.
/// Short columns stay compact (floored at a readable minimum) so long columns
/// receive proportional space and wrap cleanly instead of blind equal splits.
pub(super) fn allocate_table_column_widths(
    natural: &[f64],
    available: Option<f32>,
    padding: f64,
    scale: f32,
) -> Vec<f64> {
    let cols = natural.len();
    if cols == 0 {
        return Vec::new();
    }
    let min_col_base = f64::from(TABLE_MIN_COLUMN_WIDTH * scale);
    let Some(avail_w) = available else {
        return natural.iter().map(|&w| w.max(min_col_base)).collect();
    };
    let gutter = 2.0 * padding;
    let text_budget = (f64::from(avail_w) - gutter * cols.saturating_sub(1) as f64).max(0.0);
    if text_budget <= 0.0 {
        return vec![0.0; cols];
    }
    let min_col = min_col_base.min(text_budget / cols as f64);
    let desired: Vec<f64> = natural.iter().map(|&w| w.max(min_col)).collect();
    let desired_sum: f64 = desired.iter().sum();

    if desired_sum <= text_budget {
        let min_weight = f64::from(TABLE_MIN_WEIGHT * scale);
        let weights: Vec<f64> = natural.iter().map(|&w| w.max(min_weight)).collect();
        let mut widths = vec![0.0; cols];
        let mut locked = vec![false; cols];
        let mut remaining = text_budget;
        loop {
            let weight_sum: f64 = (0..cols).filter(|&c| !locked[c]).map(|c| weights[c]).sum();
            if weight_sum <= 0.0 {
                break;
            }
            let mut newly_locked = false;
            for c in 0..cols {
                if locked[c] {
                    continue;
                }
                let share = remaining * (weights[c] / weight_sum);
                if share < desired[c] {
                    widths[c] = desired[c];
                    locked[c] = true;
                    remaining = (remaining - desired[c]).max(0.0);
                    newly_locked = true;
                }
            }
            if !newly_locked {
                for c in 0..cols {
                    if !locked[c] {
                        widths[c] = remaining * (weights[c] / weight_sum);
                    }
                }
                break;
            }
        }
        widths
    } else {
        let mut widths = vec![0.0; cols];
        let mut locked = vec![false; cols];
        let mut remaining = text_budget;
        loop {
            let unlocked_count = locked.iter().filter(|&&l| !l).count();
            if unlocked_count == 0 {
                break;
            }
            let fair = remaining / unlocked_count as f64;
            let mut newly_locked = false;
            for c in 0..cols {
                if !locked[c] && desired[c] <= fair {
                    widths[c] = desired[c];
                    locked[c] = true;
                    remaining = (remaining - desired[c]).max(0.0);
                    newly_locked = true;
                }
            }
            if !newly_locked {
                break;
            }
        }
        loop {
            let weight_sum: f64 = (0..cols).filter(|&c| !locked[c]).map(|c| desired[c]).sum();
            if weight_sum <= 0.0 {
                break;
            }
            let mut newly_locked = false;
            for c in 0..cols {
                if locked[c] {
                    continue;
                }
                let share = remaining * (desired[c] / weight_sum);
                if share < min_col {
                    widths[c] = min_col;
                    locked[c] = true;
                    remaining = (remaining - min_col).max(0.0);
                    newly_locked = true;
                }
            }
            if !newly_locked {
                for c in 0..cols {
                    if !locked[c] {
                        widths[c] = remaining * (desired[c] / weight_sum);
                    }
                }
                break;
            }
        }
        widths
    }
}

struct TableCellSlice<'a> {
    text: &'a str,
    has_tab_after: bool,
    byte_start: usize,
    utf16_start: usize,
    inline: Vec<Range<usize>>,
    inline_styles: Vec<super::rich_document::RichInlineSpan>,
}

fn split_table_cells<'a>(
    value: &'a str,
    inline: &[Range<usize>],
    inline_styles: &[super::rich_document::RichInlineSpan],
) -> Vec<TableCellSlice<'a>> {
    let mut cells = Vec::new();
    let mut byte_pos = 0usize;
    let mut utf16_pos = 0usize;
    let parts: Vec<&str> = value.split('\t').collect();
    let last_idx = parts.len().saturating_sub(1);
    for (idx, part) in parts.into_iter().enumerate() {
        let part_utf16 = part.encode_utf16().count();
        let cell_start = utf16_pos;
        let cell_end = cell_start + part_utf16;
        let cell_inline = inline
            .iter()
            .filter_map(|r| {
                let s = r.start.max(cell_start);
                let e = r.end.min(cell_end);
                (s < e).then_some(s - cell_start..e - cell_start)
            })
            .collect();
        let cell_styles = inline_styles
            .iter()
            .filter_map(|span| {
                let s = span.range.start.max(cell_start);
                let e = span.range.end.min(cell_end);
                (s < e).then_some(super::rich_document::RichInlineSpan {
                    range: s - cell_start..e - cell_start,
                    style: span.style,
                })
            })
            .collect();
        cells.push(TableCellSlice {
            text: part,
            has_tab_after: idx < last_idx,
            byte_start: byte_pos,
            utf16_start: cell_start,
            inline: cell_inline,
            inline_styles: cell_styles,
        });
        byte_pos += part.len() + usize::from(idx < last_idx);
        utf16_pos = cell_end + usize::from(idx < last_idx);
    }
    cells
}

struct InlineShapeContext<'a> {
    base: &'a TextStyle,
    code_font: &'a TextStyle,
    role: proposal::TextRole,
    height: f32,
    decorations: Option<&'a MarkdownDecorations>,
    scale: f32,
}

fn build_styled_font_runs(
    base: &TextStyle,
    code_font: &TextStyle,
    inline_code: &[Range<usize>],
    inline_styles: &[super::rich_document::RichInlineSpan],
) -> Vec<(Range<usize>, TextStyle)> {
    let mut runs: Vec<(Range<usize>, TextStyle)> = Vec::new();
    for span in inline_styles {
        if !span.style.bold && !span.style.italic || span.range.is_empty() {
            continue;
        }
        let mut style = base.clone();
        if span.style.bold {
            style.weight = style.weight.max(700);
        }
        if span.style.italic {
            style.italic = true;
        }
        // Trim against inline_code spans so code keeps its monospace font.
        let mut cursor = span.range.start;
        for code in inline_code {
            if code.end <= cursor || code.start >= span.range.end {
                continue;
            }
            if cursor < code.start {
                runs.push((cursor..code.start, style.clone()));
            }
            cursor = cursor.max(code.end);
        }
        if cursor < span.range.end {
            runs.push((cursor..span.range.end, style));
        }
    }
    for code in inline_code {
        if !code.is_empty() {
            runs.push((code.clone(), code_font.clone()));
        }
    }
    runs.sort_by_key(|(r, _)| r.start);
    runs
}

impl InlineShapeContext<'_> {
    fn shape(
        &self,
        host: &mut dyn TextSurfaceHost,
        text: &str,
        inline: &[Range<usize>],
        inline_styles: &[super::rich_document::RichInlineSpan],
        width: Option<f32>,
    ) -> Rc<Paragraph> {
        let styled_runs = if self.decorations.is_some() {
            build_styled_font_runs(self.base, self.code_font, inline, inline_styles)
        } else {
            Vec::new()
        };
        let has_emphasis = !styled_runs.is_empty() && styled_runs.len() != inline.len();
        let shape_once = |host: &mut dyn TextSurfaceHost, w: Option<f32>| {
            let paragraph = if has_emphasis {
                host.shape_styled_span_runs(text, self.base, &styled_runs, self.height, w)
            } else if !inline.is_empty() && self.decorations.is_some() {
                host.shape_styled_runs(text, self.base, self.code_font, inline, self.height, w)
            } else {
                host.shape_styled_surface(text, self.base, self.height, w)
            };
            let mut p = paragraph.unwrap_or_else(|| host.shape_surface(text, self.role, w));
            if let Some(d) = self.decorations
                && !inline.is_empty()
            {
                pad_inline_code_spans(Rc::make_mut(&mut p), text, inline, d, self.scale);
            }
            p
        };
        let p = shape_once(host, width);
        if let Some(limit) = width
            && self.decorations.is_some()
            && !inline.is_empty()
        {
            let overflow = p
                .lines
                .iter()
                .map(|l| l.width_trimmed - f64::from(limit))
                .fold(0.0_f64, f64::max);
            if overflow > 0.5 {
                let narrowed = (f64::from(limit) - overflow).max(1.0) as f32;
                return shape_once(host, Some(narrowed));
            }
        }
        p
    }
}

/// Measure all contiguous rows of a Markdown table starting at `start_index`
/// and return `(end_index_exclusive, column_widths)` so every row in the table
/// shares aligned, content-weighted column positions.
pub(super) fn table_column_widths(
    host: &mut dyn TextSurfaceHost,
    units: &[u16],
    specs: &[ShapedBlockSpec],
    start_index: usize,
    available: Option<f32>,
    profile: &MarkdownProfile,
    decorations: &MarkdownDecorations,
) -> (usize, Vec<f64>) {
    let Decoration::Table { columns, .. } = specs[start_index].extras.decoration else {
        return (start_index + 1, Vec::new());
    };
    if columns == 0 {
        return (start_index + 1, Vec::new());
    }
    let mut end_index = start_index + 1;
    while end_index < specs.len()
        && matches!(
            specs[end_index].extras.decoration,
            Decoration::Table { header: false, columns: c } if c == columns
        )
    {
        end_index += 1;
    }
    let scale = host.type_scale();
    let code_font = font(&profile.code, scale);
    let mut natural = vec![0.0_f64; columns];
    for (idx, block) in specs[start_index..end_index].iter().enumerate() {
        let abs_idx = start_index + idx;
        let slice_end = specs
            .get(abs_idx + 1)
            .map_or(units.len(), |next| next.display.start);
        let value =
            String::from_utf16(&units[block.display.start..slice_end]).expect("validated block");
        let face = profile.block(block.kind);
        let mut base = font(face, scale);
        if matches!(
            block.extras.decoration,
            Decoration::Table { header: true, .. }
        ) {
            base.weight = 600;
        }
        let height = base.size * face.line_height_multiple;
        let ctx = InlineShapeContext {
            base: &base,
            code_font: &code_font,
            role: block.role,
            height,
            decorations: Some(decorations),
            scale,
        };
        for (col, cell) in
            split_table_cells(&value, &block.extras.inline, &block.extras.inline_styles)
                .into_iter()
                .take(columns)
                .enumerate()
        {
            let trimmed = cell.text.trim_end_matches(['\n', '\r']);
            let p = ctx.shape(host, trimmed, &cell.inline, &cell.inline_styles, None);
            let w = p
                .lines
                .iter()
                .map(|l| l.width_trimmed)
                .fold(0.0_f64, f64::max);
            natural[col] = natural[col].max(w);
        }
    }
    let padding = f64::from(decorations.table_cell_padding_horizontal * scale);
    (
        end_index,
        allocate_table_column_widths(&natural, available, padding, scale),
    )
}

pub(super) fn shape(
    host: &mut dyn TextSurfaceHost,
    value: &str,
    block: &ShapedBlockSpec,
    available: Option<f32>,
    profile: &MarkdownProfile,
    decorations: Option<&MarkdownDecorations>,
    table_columns: Option<&[f64]>,
) -> Rc<Paragraph> {
    let scale = host.type_scale();
    let face = profile.block(block.kind);
    let mut base = font(face, scale);
    let code_font = font(&profile.code, scale);
    let kind = &block.extras.decoration;
    if let Some(d) = decorations {
        match kind {
            Decoration::Header => {
                base = code_font.clone();
                base.size = d.small_text_point_size * scale;
            }
            Decoration::Table { header: true, .. } => base.weight = 600,
            _ => {}
        }
    }
    let height = base.size * face.line_height_multiple;
    let ctx = InlineShapeContext {
        base: &base,
        code_font: &code_font,
        role: block.role,
        height,
        decorations,
        scale,
    };
    let shape_text = |host: &mut dyn TextSurfaceHost, text: &str, width: Option<f32>| {
        ctx.shape(
            host,
            text,
            &block.extras.inline,
            &block.extras.inline_styles,
            width,
        )
    };
    let Some(d) = decorations else {
        return shape_text(host, value, available);
    };
    match *kind {
        Decoration::Rule => {
            let mut p = shape_text(host, value, None);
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
            let marker_width_only = available.and_then(|_| {
                if value.as_bytes().get(marker_bytes) != Some(&b' ') {
                    return None;
                }
                let marker_str = value.get(..marker_bytes).filter(|s| !s.is_empty())?;
                let marker_utf16 = marker_str.encode_utf16().count();
                let no_overlap = block.extras.inline.iter().all(|r| r.start >= marker_utf16)
                    && block
                        .extras
                        .inline_styles
                        .iter()
                        .all(|s| s.range.start >= marker_utf16);
                no_overlap.then(|| {
                    ctx.shape(host, marker_str, &[], &[], None)
                        .lines
                        .first()
                        .map(|l| l.width_trimmed)
                })?
            });
            let (natural, marker_width) = if let Some(w) = marker_width_only {
                (None, w)
            } else {
                let natural = shape_text(host, &split, None);
                let Some(marker) = natural.lines.first() else {
                    return natural;
                };
                let w = marker.width_trimmed;
                (Some(natural), w)
            };
            let column = f64::from(d.list_marker_column_width * scale).max(marker_width);
            let offset = column + f64::from(d.list_marker_gap * scale);
            let mut p = if let Some(w) = available {
                let body_width = (f64::from(w) - offset).max(1.);
                if body_width < marker_width {
                    return shape_text(host, value, available);
                }
                shape_text(host, &split, Some(body_width as f32))
            } else {
                natural.expect("natural paragraph computed when available is None")
            };
            let paragraph = Rc::make_mut(&mut p);
            if paragraph.lines.len() < 2 {
                return shape_text(host, value, available);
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
            let cells = split_table_cells(value, &block.extras.inline, &block.extras.inline_styles);
            if columns == 0 || cells.len() != columns {
                return shape_text(host, value, available);
            }
            if columns == 1 {
                return shape_text(host, value, available);
            }
            let padding = f64::from(d.table_cell_padding_horizontal * scale);
            let gutter = 2.0 * padding;
            let fallback_widths;
            let col_widths: &[f64] =
                if let Some(widths) = table_columns.filter(|w| w.len() == columns) {
                    widths
                } else {
                    let nat: Vec<f64> = cells
                        .iter()
                        .map(|cell| {
                            let trimmed = cell.text.trim_end_matches(['\n', '\r']);
                            ctx.shape(host, trimmed, &cell.inline, &cell.inline_styles, None)
                                .lines
                                .iter()
                                .map(|l| l.width_trimmed)
                                .fold(0.0_f64, f64::max)
                        })
                        .collect();
                    fallback_widths = allocate_table_column_widths(&nat, available, padding, scale);
                    &fallback_widths
                };
            if col_widths.iter().any(|&w| w <= 0.0) {
                let split = value.replace('\t', "\n");
                return shape_text(host, &split, available);
            }
            let mut col_x = Vec::with_capacity(columns);
            let mut cursor_x = 0.0_f64;
            for &w in col_widths {
                col_x.push(cursor_x);
                cursor_x += w + gutter;
            }

            let mut shaped_cells: Vec<Paragraph> = Vec::with_capacity(columns);
            for (col, cell) in cells.iter().enumerate() {
                let cell_str: std::borrow::Cow<'_, str> = if cell.has_tab_after {
                    std::borrow::Cow::Owned(format!("{}\n", cell.text))
                } else {
                    std::borrow::Cow::Borrowed(cell.text)
                };
                let cell_width = available.map(|_| col_widths[col].max(1.0) as f32);
                let mut cell_para = (*ctx.shape(
                    host,
                    &cell_str,
                    &cell.inline,
                    &cell.inline_styles,
                    cell_width,
                ))
                .clone();
                if cell.has_tab_after
                    && cell_para.lines.len() > 1
                    && cell_para.lines.last().is_some_and(|l| l.utf16.is_empty())
                {
                    cell_para.lines.pop();
                }
                if !cell.has_tab_after
                    && cell.text.ends_with('\n')
                    && cell_para.lines.len() > 1
                    && cell_para.lines.last().is_some_and(|l| l.utf16.is_empty())
                {
                    cell_para.lines.pop();
                }
                if cell_para.lines.is_empty() {
                    let split = value.replace('\t', "\n");
                    return shape_text(host, &split, available);
                }
                // Earlier columns must stay single-line so the combined Paragraph
                // retains strictly contiguous logical UTF-16 line ranges; the
                // final column may wrap freely across multiple aligned lines.
                if col + 1 < columns && cell_para.lines.len() > 1 {
                    let split = value.replace('\t', "\n");
                    return shape_text(host, &split, available);
                }
                for line in &mut cell_para.lines {
                    rebase_line(line, cell.utf16_start, cell.byte_start);
                    translate(line, col_x[col]);
                }
                shaped_cells.push(cell_para);
            }

            let mut fonts = Vec::new();
            let mut default_line_height = 0.0_f64;
            for cell_para in &shaped_cells {
                default_line_height = default_line_height.max(cell_para.default_line_height);
                for f in &cell_para.fonts {
                    if !fonts
                        .iter()
                        .any(|existing: &tekes_ui_text::FontInfo| existing.key == f.key)
                    {
                        fonts.push(f.clone());
                    }
                }
            }
            let mut iter = shaped_cells.into_iter();
            let mut first_cell = iter.next().expect("columns >= 2");
            let mut row_lines = vec![first_cell.lines.remove(0)];
            for mut cell_para in iter {
                let first_line = cell_para.lines.remove(0);
                join(&mut row_lines[0], first_line);
                row_lines.extend(cell_para.lines);
            }
            let mut y = 0.0_f64;
            let mut max_w = 0.0_f64;
            for (idx, line) in row_lines.iter_mut().enumerate() {
                line.index = idx;
                line.baseline_y += y - line.top;
                line.top = y;
                y += line.height;
                max_w = max_w.max(line.width);
            }
            Rc::new(Paragraph {
                lines: row_lines,
                height: y.max(default_line_height),
                width: max_w,
                default_line_height,
                fonts,
                utf16_len: value.encode_utf16().count(),
            })
        }
        _ => shape_text(host, value, available),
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

    /// Paint unified code block containers for styled Markdown, integrating any
    /// preceding `Decoration::Header` inside the same rounded container with a
    /// hairline divider below the header chrome bar. Returns `true` when handled.
    pub(super) fn paint_decorated_code_containers(
        &self,
        s: &mut Scene,
        theme: ContentTheme,
        geometry: &[RichBlockGeometry],
    ) -> bool {
        use tekes_ui_scene::Quad;
        let Some(prefs) = self.preferences.as_ref() else {
            return false;
        };
        let (Some(profile), Some(d)) = (prefs.profile.as_deref(), prefs.decorations.as_deref())
        else {
            return false;
        };
        let surface = &self.field.surface;
        let Some(visible_frame) = surface.visible_frame() else {
            return true;
        };
        let scale = surface.type_scale();
        let fill = d.fill(profile.code_fill, theme.palette);
        let radius = profile.code_corner_radius * scale;
        let blocks = self.document.blocks();
        let origin_y = surface.origin().y;
        let top_pad = code_header_top_padding(scale);
        let divider_color = d.fill(d.rule, theme.palette);

        for code_geo in geometry {
            if blocks[code_geo.index].kind != RichBlockKind::Code {
                continue;
            }
            let header_geo = code_geo
                .index
                .checked_sub(1)
                .filter(|&prev| matches!(blocks[prev].decoration, Decoration::Header))
                .and_then(|prev| geometry.iter().find(|g| g.index == prev));

            if let Some(header_geo) = header_geo {
                let min_y = (header_geo.frame.min_y() - top_pad).max(origin_y);
                let unified = Rect::new(
                    code_geo.frame.min_x(),
                    min_y,
                    code_geo.frame.size.width,
                    (code_geo.frame.max_y() - min_y).max(0.0),
                );
                let Some(clip) = unified.intersection(&visible_frame) else {
                    continue;
                };
                s.push_clip(clip);
                s.push_quad(Quad::new(unified, fill).with_corner_radius(radius));
                let code_text_top = code_geo.frame.min_y() + profile.code_inset_vertical * scale;
                let gap = (code_text_top - header_geo.frame.max_y()).max(0.0);
                let divider_h = scale;
                if gap >= 2.0 * divider_h {
                    let divider_y = header_geo.frame.max_y() + (gap * 0.4).min(5.0 * scale);
                    s.push_quad(Quad::new(
                        Rect::new(unified.min_x(), divider_y, unified.size.width, divider_h),
                        divider_color,
                    ));
                }
                s.pop_clip();
            } else if let Some(visible) = code_geo.visible {
                s.push_clip(visible);
                s.push_quad(Quad::new(code_geo.frame, fill).with_corner_radius(radius));
                s.pop_clip();
            }
        }
        true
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
                let origin = surface.origin();
                let para = surface.paragraph();
                for rect in surface_link_rects(surface, &range) {
                    let dx = d.inline_code_horizontal_inflation * scale;
                    let dy = d.inline_code_vertical_inflation * scale;
                    let mut left = rect.min_x() - dx;
                    let mut right = rect.max_x() + dx;
                    if let Some(p) = para {
                        let line_mid_y = rect.center().y - origin.y;
                        if let Some(line) = p.lines.iter().find(|l| {
                            f64::from(line_mid_y) >= l.top - 0.5
                                && f64::from(line_mid_y) <= l.top + l.height + 0.5
                        }) {
                            let clearance = 0.5 * scale;
                            if let Some(prev_max_x) = line
                                .graphemes
                                .iter()
                                .filter(|g| g.end <= range.start)
                                .map(|g| origin.x + g.x_start.max(g.x_end) as f32)
                                .filter(|&x| x < rect.min_x() - 0.01)
                                .fold(None, |acc: Option<f32>, x| {
                                    Some(acc.map_or(x, |a| a.max(x)))
                                })
                            {
                                let prev_is_ws =
                                    char_before_utf16(self.document.text(), range.start)
                                        .is_some_and(char::is_whitespace);
                                if !prev_is_ws {
                                    left = left.max(prev_max_x + clearance).min(rect.min_x());
                                }
                            }
                            if let Some(next_min_x) = line
                                .graphemes
                                .iter()
                                .filter(|g| g.start >= range.end)
                                .map(|g| origin.x + g.x_start.min(g.x_end) as f32)
                                .filter(|&x| x > rect.max_x() + 0.01)
                                .fold(None, |acc: Option<f32>, x| {
                                    Some(acc.map_or(x, |a| a.min(x)))
                                })
                            {
                                let next_is_ws = char_at_utf16(self.document.text(), range.end)
                                    .is_some_and(char::is_whitespace);
                                if !next_is_ws {
                                    right = right.min(next_min_x - clearance).max(rect.max_x());
                                }
                            }
                        }
                    }
                    let rect = Rect::new(
                        left,
                        rect.min_y() - dy,
                        (right - left).max(0.0),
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

#[cfg(test)]
mod tests {
    use super::*;
    use tekes_ui_scene::{FontKey, Primitive};
    use tekes_ui_text::{FontInfo, GraphemeSpan, ShapedGlyph, ShapedRun};
    use tekes_ui_tokens::{Palette, Theme};

    struct WrappingMockHost {
        type_scale: f32,
        char_width: f64,
    }

    impl WrappingMockHost {
        fn new(type_scale: f32) -> Self {
            Self {
                type_scale,
                char_width: 8.0,
            }
        }

        fn shape_mock(&self, text: &str, line_height: f64, width: Option<f32>) -> Rc<Paragraph> {
            let cw = self.char_width * f64::from(self.type_scale);
            let max_chars = width.map(|w| ((f64::from(w) / cw).floor() as usize).max(1));
            let ascent = line_height * 0.8;
            let descent = line_height - ascent;
            let font_key = FontKey(1);
            let mut lines = Vec::new();
            let mut y = 0.0;
            let mut utf16 = 0usize;
            let mut byte = 0usize;
            let mut max_w = 0.0_f64;

            for segment in text.split_inclusive('\n') {
                let has_nl = segment.ends_with('\n');
                let visible = segment.strip_suffix('\n').unwrap_or(segment);
                let chars: Vec<(usize, char)> = visible.char_indices().collect();
                let mut pos = 0usize;
                loop {
                    let take = match max_chars {
                        Some(limit) if pos + limit < chars.len() => limit,
                        _ => chars.len().saturating_sub(pos),
                    };
                    let is_last_chunk = pos + take >= chars.len();
                    let chunk_byte_start = if pos < chars.len() {
                        chars[pos].0
                    } else {
                        visible.len()
                    };
                    let chunk_byte_end = if is_last_chunk {
                        segment.len()
                    } else {
                        chars[pos + take].0
                    };
                    let chunk = &segment[chunk_byte_start..chunk_byte_end];
                    let chunk_u16 = chunk.encode_utf16().count();
                    let mut glyphs = Vec::new();
                    let mut carets = Vec::new();
                    let mut graphemes = Vec::new();
                    let mut x = 0.0;
                    let mut cur_u16 = utf16;
                    for ch in chunk.chars() {
                        let ch_u16 = ch.len_utf16();
                        carets.push((cur_u16, x));
                        let next_x = if ch == '\n' { x } else { x + cw };
                        if ch != '\n' {
                            glyphs.push(ShapedGlyph {
                                id: ch as u16,
                                x,
                                y: 0.0,
                                utf16_index: cur_u16,
                                cluster_utf16: cur_u16..cur_u16 + ch_u16,
                            });
                        }
                        graphemes.push(GraphemeSpan {
                            start: cur_u16,
                            end: cur_u16 + ch_u16,
                            x_start: x,
                            x_end: next_x,
                        });
                        x = next_x;
                        cur_u16 += ch_u16;
                    }
                    carets.push((utf16 + chunk_u16, x));
                    max_w = max_w.max(x);
                    lines.push(Line {
                        index: lines.len(),
                        utf16: utf16..utf16 + chunk_u16,
                        bytes: byte..byte + chunk.len(),
                        ascent,
                        descent,
                        leading: 0.0,
                        height: line_height,
                        top: y,
                        baseline_y: y + ascent,
                        width: x,
                        width_trimmed: x,
                        runs: if glyphs.is_empty() {
                            Vec::new()
                        } else {
                            vec![ShapedRun {
                                font: font_key,
                                utf16: utf16..utf16 + chunk_u16,
                                glyphs,
                            }]
                        },
                        carets,
                        graphemes,
                        has_newline: is_last_chunk && has_nl,
                    });
                    y += line_height;
                    utf16 += chunk_u16;
                    byte += chunk.len();
                    pos += take;
                    if is_last_chunk {
                        break;
                    }
                }
            }
            if text.is_empty() || text.ends_with('\n') {
                lines.push(Line {
                    index: lines.len(),
                    utf16: utf16..utf16,
                    bytes: byte..byte,
                    ascent,
                    descent,
                    leading: 0.0,
                    height: line_height,
                    top: y,
                    baseline_y: y + ascent,
                    width: 0.0,
                    width_trimmed: 0.0,
                    runs: Vec::new(),
                    carets: vec![(utf16, 0.0)],
                    graphemes: Vec::new(),
                    has_newline: false,
                });
                y += line_height;
            }
            Rc::new(Paragraph {
                lines,
                height: y.max(line_height),
                width: max_w,
                default_line_height: line_height,
                fonts: vec![FontInfo {
                    key: font_key,
                    post_script_name: "MockSans".into(),
                    size: 14.0 * f64::from(self.type_scale),
                    is_color: false,
                }],
                utf16_len: text.encode_utf16().count(),
            })
        }
    }

    impl ButtonTextRenderer for WrappingMockHost {
        fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
            Some(self)
        }
        fn measure(&mut self, s: &str, r: proposal::TextRole, w: f32) -> Size {
            Size::new(
                (s.chars().count() as f32 * self.char_width as f32 * self.type_scale).min(w),
                r.style().line_height * self.type_scale,
            )
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            _: Rgba,
        ) {
        }
    }

    impl TextSurfaceHost for WrappingMockHost {
        fn type_scale(&self) -> f32 {
            self.type_scale
        }
        fn shape_surface(
            &mut self,
            text: &str,
            role: proposal::TextRole,
            width: Option<f32>,
        ) -> Rc<Paragraph> {
            self.shape_mock(
                text,
                f64::from(role.style().line_height * self.type_scale),
                width,
            )
        }
        fn shape_styled_surface(
            &mut self,
            text: &str,
            _style: &TextStyle,
            minimum_line_height: f32,
            width: Option<f32>,
        ) -> Option<Rc<Paragraph>> {
            Some(self.shape_mock(text, f64::from(minimum_line_height), width))
        }
        fn shape_styled_runs(
            &mut self,
            text: &str,
            _style: &TextStyle,
            _alternate: &TextStyle,
            _spans: &[Range<usize>],
            minimum_line_height: f32,
            width: Option<f32>,
        ) -> Option<Rc<Paragraph>> {
            Some(self.shape_mock(text, f64::from(minimum_line_height), width))
        }
    }

    impl TextSurfaceTextRenderer for WrappingMockHost {
        fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
    }

    #[test]
    fn table_column_allocation_weights_by_content_and_respects_floor() {
        // Short key + long description: key stays compact, description gets the bulk.
        let widths = allocate_table_column_widths(&[24.0, 320.0], Some(576.0), 12.0, 1.0);
        assert_eq!(widths.len(), 2);
        assert!(
            widths[0] < 80.0 && widths[0] >= 48.0,
            "short column should stay compact above readable floor, got {:?}",
            widths
        );
        assert!(
            widths[1] > 450.0,
            "long column should receive proportional share, got {:?}",
            widths
        );
        assert!(((widths[0] + widths[1] + 24.0) - 576.0).abs() < 1e-6);

        // Overflowing table: short columns keep natural width, wide column takes remaining space.
        let overflow = allocate_table_column_widths(&[32.0, 64.0, 500.0], Some(400.0), 12.0, 1.0);
        assert_eq!(overflow.len(), 3);
        assert!((overflow[0] - 48.0).abs() < 1e-6);
        assert!((overflow[1] - 64.0).abs() < 1e-6);
        assert!((overflow[2] - (400.0 - 48.0 - 48.0 - 64.0)).abs() < 1e-6);

        // Nearly equal short 2-column table stays balanced across width (col 0 slightly wider).
        let balanced = allocate_table_column_widths(&[28.0, 24.0], Some(456.0), 12.0, 1.0);
        assert!(12.0 + balanced[0] + 24.0 > 240.0);
    }

    #[test]
    fn markdown_table_uses_proportional_aligned_columns_and_wraps_long_cells() {
        let profile = MarkdownProfile::default();
        let decorations = MarkdownDecorations::default();
        set_markdown_profile_with_decorations(profile, decorations);
        let source = "| ID | Description |\n| --- | --- |\n| 1 | A much longer description explaining how this setting works in practice across multiple lines |";
        let doc = RichDocument::from_styled_markdown(source);
        let expected_copy = doc.text().to_owned();
        let mut reader = RichContent::new("table-polish", 1, doc)
            .unwrap()
            .with_markdown_preferences();
        let mut host = WrappingMockHost::new(1.0);
        let frame = Rect::new(0.0, 0.0, 480.0, 400.0);
        reader.arrange(&mut host, frame, frame);

        let surface = reader.text_surface().unwrap();
        let p = surface.paragraph().unwrap();
        let header_block = &reader.document().blocks()[0];
        let body_block = &reader.document().blocks()[1];

        let desc_header_u16 = header_block.display.start + "ID\t".encode_utf16().count();
        let desc_body_u16 = body_block.display.start + "1\t".encode_utf16().count();
        let header_col1_x = p.caret_rect(desc_header_u16, 1.0).min_x();
        let body_col1_x = p.caret_rect(desc_body_u16, 1.0).min_x();

        assert!(
            (header_col1_x - body_col1_x).abs() < 0.01,
            "header and body column 1 must align: {header_col1_x} vs {body_col1_x}"
        );
        assert!(
            header_col1_x < 120.0,
            "compact key column must not take half of 480pt width; col1_x={header_col1_x}"
        );
        let body_lines = block_lines(&p.lines, &body_block.display);
        assert!(
            body_lines.len() >= 2,
            "long description cell should wrap gracefully across multiple lines"
        );
        assert!(
            (body_lines[1].carets[0].1 - f64::from(body_col1_x)).abs() < 0.01,
            "wrapped continuation line must align under column 1"
        );
        assert!(
            p.lines
                .windows(2)
                .all(|w| w[0].utf16.end == w[1].utf16.start
                    && w[0].top + w[0].height <= w[1].top + 1e-6),
            "table paragraph lines must remain contiguous in UTF-16 and monotonic in y"
        );
        assert_eq!(surface.text(), expected_copy);
        set_markdown_style(MarkdownStyle::default());
    }

    #[test]
    fn inline_code_pill_does_not_overlap_adjacent_punctuation_and_preserves_copy() {
        let profile = MarkdownProfile::default();
        let decorations = MarkdownDecorations::default();
        set_markdown_profile_with_decorations(profile, decorations.clone());
        let source = "Follow the blue markers to `Ridge 3`.";
        let doc = RichDocument::from_styled_markdown(source);
        let expected_copy = "Follow the blue markers to Ridge 3.";
        assert_eq!(doc.text(), expected_copy);
        let mut reader = RichContent::new("inline-pill", 1, doc)
            .unwrap()
            .with_markdown_preferences();
        let mut host = WrappingMockHost::new(1.0);
        let frame = Rect::new(0.0, 0.0, 520.0, 120.0);
        reader.arrange(&mut host, frame, frame);
        let mut scene = Scene::new();
        reader.paint(
            &mut scene,
            &mut host,
            frame,
            frame,
            Palette::from(Theme::LIGHT).into(),
        );

        let surface = reader.text_surface().unwrap();
        let p = surface.paragraph().unwrap();
        let origin = surface.origin();
        let dot_u16 = expected_copy.find('.').unwrap();
        let dot_rect = p.caret_rect(dot_u16, 1.0);
        let dot_x = origin.x + dot_rect.min_x();

        let pill_fill = decorations.fill(decorations.inline_code_fill, Palette::from(Theme::LIGHT));
        let pill = scene
            .primitives()
            .iter()
            .find_map(|prim| match prim {
                Primitive::Quad(q) if q.fill == pill_fill => Some(q.rect),
                _ => None,
            })
            .expect("inline code pill quad");

        assert!(
            pill.max_x() < dot_x - 0.5,
            "inline code pill right edge ({}) must not overlap trailing period at x={dot_x}",
            pill.max_x()
        );
        let space_u16 = expected_copy.find("Ridge").unwrap() - 1;
        let to_end_x = origin.x + p.caret_rect(space_u16, 1.0).min_x();
        assert!(
            pill.min_x() > to_end_x,
            "inline code pill left edge ({}) must not overlap preceding word ending at {to_end_x}",
            pill.min_x()
        );
        assert_eq!(surface.text(), expected_copy);
        set_markdown_style(MarkdownStyle::default());
    }

    #[test]
    fn code_block_header_renders_inside_unified_container_with_divider_and_intact_copy() {
        let profile = MarkdownProfile::default();
        let decorations = MarkdownDecorations::default();
        set_markdown_profile_with_decorations(profile.clone(), decorations.clone());
        let source = "Intro\n\n```rust\nlet stops = [\"Lake\", \"Ridge\"];\nlet count = stops.len();\n```\n\nOutro";
        let doc = RichDocument::from_styled_markdown(source);
        let expected_copy = doc.text().to_owned();
        let mut reader = RichContent::new("code-header", 1, doc)
            .unwrap()
            .with_markdown_preferences();
        let mut host = WrappingMockHost::new(1.0);
        let frame = Rect::new(20.0, 20.0, 480.0, 320.0);
        reader.arrange(&mut host, frame, frame);
        let mut scene = Scene::new();
        reader.paint(
            &mut scene,
            &mut host,
            frame,
            frame,
            Palette::from(Theme::DARK).into(),
        );

        let geometry = reader.block_geometry();
        let header_idx = reader
            .document()
            .blocks()
            .iter()
            .position(|b| matches!(b.decoration, Decoration::Header))
            .expect("header block");
        let code_idx = header_idx + 1;
        let header_frame = geometry[header_idx].frame;
        let code_frame = geometry[code_idx].frame;

        let palette = Palette::from(Theme::DARK);
        let code_fill = decorations.fill(profile.code_fill, palette);
        let rule_fill = decorations.fill(decorations.rule, palette);

        let container = scene
            .primitives()
            .iter()
            .find_map(|prim| match prim {
                Primitive::Quad(q) if q.fill == code_fill => Some(q),
                _ => None,
            })
            .expect("unified code block container quad");
        assert!(
            container.rect.min_y() < header_frame.min_y(),
            "unified code container top ({}) must enclose header text top ({})",
            container.rect.min_y(),
            header_frame.min_y()
        );
        assert!(
            (container.rect.max_y() - code_frame.max_y()).abs() < 0.01,
            "unified code container bottom ({}) must match code frame bottom ({})",
            container.rect.max_y(),
            code_frame.max_y()
        );
        assert_eq!(
            container.corner_radii,
            tekes_ui_scene::CornerRadii::uniform(profile.code_corner_radius),
            "unified container must keep shared rounded corners"
        );

        let code_text_top = code_frame.min_y() + profile.code_inset_vertical;
        let divider = scene
            .primitives()
            .iter()
            .find_map(|prim| match prim {
                Primitive::Quad(q)
                    if q.fill == rule_fill
                        && q.rect.min_y() >= header_frame.max_y()
                        && q.rect.max_y() <= code_text_top =>
                {
                    Some(q.rect)
                }
                _ => None,
            })
            .expect("hairline divider between code header and code body");
        assert!((divider.min_x() - container.rect.min_x()).abs() < 0.01);
        assert!((divider.size.width - container.rect.size.width).abs() < 0.01);
        assert!((divider.size.height - 1.0).abs() < 0.01);

        // Copy & selection remain untouched.
        reader
            .field
            .set_selection(0, expected_copy.encode_utf16().count());
        assert_eq!(reader.field.surface.input().selected_text(), expected_copy);

        // First-block code header never clips above surface origin.
        let first_doc = RichDocument::from_styled_markdown("```rust\nlet x = 1;\n```");
        let mut first_reader = RichContent::new("first-code", 1, first_doc)
            .unwrap()
            .with_markdown_preferences();
        first_reader.arrange(&mut host, frame, frame);
        let mut first_scene = Scene::new();
        first_reader.paint(
            &mut first_scene,
            &mut host,
            frame,
            frame,
            Palette::from(Theme::DARK).into(),
        );
        let first_origin_y = first_reader.text_surface().unwrap().origin().y;
        let first_container = first_scene
            .primitives()
            .iter()
            .find_map(|prim| match prim {
                Primitive::Quad(q) if q.fill == code_fill => Some(q.rect),
                _ => None,
            })
            .expect("first-block unified code container");
        assert!(
            first_container.min_y() >= first_origin_y - 0.01,
            "first-block code container ({}) must not escape above surface origin ({first_origin_y})",
            first_container.min_y()
        );
        set_markdown_style(MarkdownStyle::default());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn coretext_inline_code_and_table_layout_preserve_glyph_hit_and_copy_accuracy() {
        use tekes_ui_text::{
            ShapeOptions, Shaper,
            coretext::{CoreTextFonts, CoreTextShaper},
        };

        struct RealCoreTextHost {
            shaper: CoreTextShaper,
        }
        impl ButtonTextRenderer for RealCoreTextHost {
            fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
                Some(self)
            }
            fn measure(&mut self, s: &str, r: proposal::TextRole, w: f32) -> Size {
                let p = self.shape_surface(s, r, Some(w));
                Size::new(p.width as f32, p.height as f32)
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                _: &str,
                _: proposal::TextRole,
                _: Rect,
                _: ButtonTextAlign,
                _: Rgba,
            ) {
            }
        }
        impl TextSurfaceHost for RealCoreTextHost {
            fn shape_surface(
                &mut self,
                text: &str,
                role: proposal::TextRole,
                width: Option<f32>,
            ) -> Rc<Paragraph> {
                let m = role.style();
                let style = TextStyle::system(m.size).with_weight(m.weight);
                Rc::new(
                    self.shaper
                        .shape(
                            text,
                            &style,
                            &ShapeOptions {
                                width: width.map(f64::from),
                                line_spacing: 0.0,
                            },
                        )
                        .with_min_line_height(f64::from(m.line_height), 0.0),
                )
            }
            fn shape_styled_surface(
                &mut self,
                text: &str,
                style: &TextStyle,
                minimum_line_height: f32,
                width: Option<f32>,
            ) -> Option<Rc<Paragraph>> {
                Some(Rc::new(
                    self.shaper
                        .shape(
                            text,
                            style,
                            &ShapeOptions {
                                width: width.map(f64::from),
                                line_spacing: 0.0,
                            },
                        )
                        .with_min_line_height(f64::from(minimum_line_height), 0.0),
                ))
            }
            fn shape_styled_runs(
                &mut self,
                text: &str,
                style: &TextStyle,
                alternate: &TextStyle,
                spans: &[Range<usize>],
                minimum_line_height: f32,
                width: Option<f32>,
            ) -> Option<Rc<Paragraph>> {
                let p = self.shaper.shape_with_inline_font(
                    text,
                    style,
                    alternate,
                    spans,
                    &ShapeOptions {
                        width: width.map(f64::from),
                        line_spacing: 0.0,
                    },
                )?;
                Some(Rc::new(
                    p.with_min_line_height(f64::from(minimum_line_height), 0.0),
                ))
            }
            fn shape_styled_span_runs(
                &mut self,
                text: &str,
                style: &TextStyle,
                spans: &[(Range<usize>, TextStyle)],
                minimum_line_height: f32,
                width: Option<f32>,
            ) -> Option<Rc<Paragraph>> {
                let p = self.shaper.shape_with_styled_spans(
                    text,
                    style,
                    spans,
                    &ShapeOptions {
                        width: width.map(f64::from),
                        line_spacing: 0.0,
                    },
                )?;
                Some(Rc::new(
                    p.with_min_line_height(f64::from(minimum_line_height), 0.0),
                ))
            }
        }
        impl TextSurfaceTextRenderer for RealCoreTextHost {
            fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
        }

        let profile = MarkdownProfile::default();
        let decorations = MarkdownDecorations::default();
        set_markdown_profile_with_decorations(profile, decorations.clone());
        let doc = RichDocument::from_styled_markdown(
            "Follow the blue markers to `Ridge 3`.\n\n| Key | Details |\n| --- | --- |\n| ID | Real CoreText long description cell that wraps cleanly inside column two |",
        );
        let mut reader = RichContent::new("real-ct-md", 1, doc)
            .unwrap()
            .with_markdown_preferences();
        let mut host = RealCoreTextHost {
            shaper: CoreTextShaper::new(CoreTextFonts::new()),
        };
        let frame = Rect::new(0.0, 0.0, 420.0, 320.0);
        reader.arrange(&mut host, frame, frame);
        let mut scene = Scene::new();
        reader.paint(
            &mut scene,
            &mut host,
            frame,
            frame,
            Palette::from(Theme::LIGHT).into(),
        );

        let surface = reader.text_surface().unwrap();
        let p = surface.paragraph().unwrap();
        let origin = surface.origin();
        let dot_u16 = surface.text().find('.').unwrap();
        let dot_glyph_x = p.lines[0]
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .find(|g| g.utf16_index == dot_u16)
            .map(|g| origin.x + g.x as f32)
            .expect("period glyph");
        let pill_fill = decorations.fill(decorations.inline_code_fill, Palette::from(Theme::LIGHT));
        let pill = scene
            .primitives()
            .iter()
            .find_map(|prim| match prim {
                Primitive::Quad(q) if q.fill == pill_fill => Some(q.rect),
                _ => None,
            })
            .expect("inline code pill quad");
        assert!(
            pill.max_x() < dot_glyph_x - 0.5,
            "CoreText inline pill ({}) must stay clear of '.' glyph at x={dot_glyph_x}",
            pill.max_x()
        );
        let dot_hit = p.hit_test(Point::new(
            (dot_glyph_x - origin.x) + 1.0,
            (p.lines[0].top + p.lines[0].height * 0.5) as f32,
        ));
        assert!(dot_hit == dot_u16 || dot_hit == dot_u16 + 1);
        set_markdown_style(MarkdownStyle::default());
    }

    #[test]
    fn real_coretext_renders_cjk_inline_bold_italic_and_strikethrough() {
        use tekes_ui_text::{
            ShapeOptions, Shaper,
            coretext::{CoreTextFonts, CoreTextShaper},
        };

        struct RealCoreTextHost {
            shaper: CoreTextShaper,
        }
        impl ButtonTextRenderer for RealCoreTextHost {
            fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
                Some(self)
            }
            fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
                let p = self.shape_surface(text, role, Some(width));
                Size::new(p.width as f32, p.height as f32)
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                _: &str,
                _: proposal::TextRole,
                _: Rect,
                _: ButtonTextAlign,
                _: Rgba,
            ) {
            }
        }
        impl TextSurfaceHost for RealCoreTextHost {
            fn shape_surface(
                &mut self,
                text: &str,
                role: proposal::TextRole,
                width: Option<f32>,
            ) -> Rc<Paragraph> {
                let m = role.style();
                let style = TextStyle::system(m.size).with_weight(m.weight);
                Rc::new(
                    self.shaper
                        .shape(
                            text,
                            &style,
                            &ShapeOptions {
                                width: width.map(f64::from),
                                line_spacing: 0.0,
                            },
                        )
                        .with_min_line_height(f64::from(m.line_height), 0.0),
                )
            }
            fn shape_styled_surface(
                &mut self,
                text: &str,
                style: &TextStyle,
                minimum_line_height: f32,
                width: Option<f32>,
            ) -> Option<Rc<Paragraph>> {
                Some(Rc::new(
                    self.shaper
                        .shape(
                            text,
                            style,
                            &ShapeOptions {
                                width: width.map(f64::from),
                                line_spacing: 0.0,
                            },
                        )
                        .with_min_line_height(f64::from(minimum_line_height), 0.0),
                ))
            }
            fn shape_styled_span_runs(
                &mut self,
                text: &str,
                style: &TextStyle,
                spans: &[(Range<usize>, TextStyle)],
                minimum_line_height: f32,
                width: Option<f32>,
            ) -> Option<Rc<Paragraph>> {
                let p = self.shaper.shape_with_styled_spans(
                    text,
                    style,
                    spans,
                    &ShapeOptions {
                        width: width.map(f64::from),
                        line_spacing: 0.0,
                    },
                )?;
                Some(Rc::new(
                    p.with_min_line_height(f64::from(minimum_line_height), 0.0),
                ))
            }
        }
        impl TextSurfaceTextRenderer for RealCoreTextHost {
            fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
        }

        set_markdown_profile_with_decorations(
            MarkdownProfile::default(),
            MarkdownDecorations::default(),
        );
        let doc = RichDocument::from_styled_markdown("日本的首都是**东京**，*斜体*，~~删除~~。");
        let mut reader = RichContent::new("real-ct-inline", 1, doc)
            .unwrap()
            .with_markdown_preferences();
        let mut host = RealCoreTextHost {
            shaper: CoreTextShaper::new(CoreTextFonts::new()),
        };
        let frame = Rect::new(0.0, 0.0, 420.0, 120.0);
        reader.arrange(&mut host, frame, frame);
        let mut scene = Scene::new();
        let palette = Palette::from(Theme::LIGHT);
        reader.paint(&mut scene, &mut host, frame, frame, palette.into());

        let surface = reader.text_surface().unwrap();
        assert_eq!(surface.text(), "日本的首都是东京，斜体，删除。");
        let p = surface.paragraph().unwrap();
        assert!(
            p.fonts.len() >= 3,
            "regular, bold, and italic runs must produce distinct CoreText fonts: {:?}",
            p.fonts
        );
        let rule = proposal::metric("stroke", "stroke-rule").unwrap();
        let ink =
            tekes_ui_tokens::surface_palette::resolve_surface(palette, "canvas", "content", "rest")
                .unwrap()
                .text;
        assert!(
            scene.primitives().iter().any(|prim| {
                matches!(
                    prim,
                    Primitive::Quad(q)
                        if q.fill == ink
                            && (q.rect.size.height - rule).abs() < 0.01
                            && q.rect.size.width > 10.0
                )
            }),
            "strikethrough must paint a rule-height horizontal stroke quad"
        );
        set_markdown_style(MarkdownStyle::default());
    }

    #[cfg(target_os = "macos")]
    struct RealCoreTextHost {
        shaper: tekes_ui_text::coretext::CoreTextShaper,
        unbounded: Vec<String>,
    }

    #[cfg(target_os = "macos")]
    impl RealCoreTextHost {
        fn new() -> Self {
            use tekes_ui_text::coretext::{CoreTextFonts, CoreTextShaper};
            Self {
                shaper: CoreTextShaper::new(CoreTextFonts::new()),
                unbounded: Vec::new(),
            }
        }
    }

    #[cfg(target_os = "macos")]
    impl ButtonTextRenderer for RealCoreTextHost {
        fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
            Some(self)
        }
        fn measure(&mut self, s: &str, r: proposal::TextRole, w: f32) -> Size {
            let p = self.shape_surface(s, r, Some(w));
            Size::new(p.width as f32, p.height as f32)
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            _: Rgba,
        ) {
        }
    }

    #[cfg(target_os = "macos")]
    impl TextSurfaceHost for RealCoreTextHost {
        fn shape_surface(
            &mut self,
            text: &str,
            role: proposal::TextRole,
            width: Option<f32>,
        ) -> Rc<Paragraph> {
            use tekes_ui_text::{ShapeOptions, Shaper};
            if width.is_none() {
                self.unbounded.push(text.to_owned());
            }
            let m = role.style();
            let style = TextStyle::system(m.size).with_weight(m.weight);
            Rc::new(
                self.shaper
                    .shape(
                        text,
                        &style,
                        &ShapeOptions {
                            width: width.map(f64::from),
                            line_spacing: 0.0,
                        },
                    )
                    .with_min_line_height(f64::from(m.line_height), 0.0),
            )
        }
        fn shape_styled_surface(
            &mut self,
            text: &str,
            style: &TextStyle,
            minimum_line_height: f32,
            width: Option<f32>,
        ) -> Option<Rc<Paragraph>> {
            use tekes_ui_text::{ShapeOptions, Shaper};
            if width.is_none() {
                self.unbounded.push(text.to_owned());
            }
            Some(Rc::new(
                self.shaper
                    .shape(
                        text,
                        style,
                        &ShapeOptions {
                            width: width.map(f64::from),
                            line_spacing: 0.0,
                        },
                    )
                    .with_min_line_height(f64::from(minimum_line_height), 0.0),
            ))
        }
        fn shape_styled_runs(
            &mut self,
            text: &str,
            style: &TextStyle,
            alternate: &TextStyle,
            spans: &[Range<usize>],
            minimum_line_height: f32,
            width: Option<f32>,
        ) -> Option<Rc<Paragraph>> {
            use tekes_ui_text::ShapeOptions;
            if width.is_none() {
                self.unbounded.push(text.to_owned());
            }
            let p = self.shaper.shape_with_inline_font(
                text,
                style,
                alternate,
                spans,
                &ShapeOptions {
                    width: width.map(f64::from),
                    line_spacing: 0.0,
                },
            )?;
            Some(Rc::new(
                p.with_min_line_height(f64::from(minimum_line_height), 0.0),
            ))
        }
        fn shape_styled_span_runs(
            &mut self,
            text: &str,
            style: &TextStyle,
            spans: &[(Range<usize>, TextStyle)],
            minimum_line_height: f32,
            width: Option<f32>,
        ) -> Option<Rc<Paragraph>> {
            use tekes_ui_text::ShapeOptions;
            if width.is_none() {
                self.unbounded.push(text.to_owned());
            }
            let p = self.shaper.shape_with_styled_spans(
                text,
                style,
                spans,
                &ShapeOptions {
                    width: width.map(f64::from),
                    line_spacing: 0.0,
                },
            )?;
            Some(Rc::new(
                p.with_min_line_height(f64::from(minimum_line_height), 0.0),
            ))
        }
    }

    #[cfg(target_os = "macos")]
    impl TextSurfaceTextRenderer for RealCoreTextHost {
        fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn coretext_multiline_markdown_list_selection_is_tight_and_never_fills_viewport() {
        set_markdown_profile_with_decorations(
            MarkdownProfile::default(),
            MarkdownDecorations::default(),
        );
        let doc = RichDocument::from_styled_markdown(
            "87. **秋月城跡**：说明\n88. **三連水車**：说明\n89. **英彦山神宮**：说明",
        );
        let mut reader = RichContent::new("real-ct-list-sel", 1, doc)
            .unwrap()
            .with_markdown_preferences();
        let mut host = RealCoreTextHost::new();
        let frame = Rect::new(0.0, 0.0, 770.0, 240.0);
        reader.arrange(&mut host, frame, frame);
        let surface = reader.text_surface().unwrap();
        let utf16_len = surface.text().encode_utf16().count();
        let rects = surface.selection_rects(0..utf16_len);
        assert!(
            rects.len() >= 3,
            "expected selection rects for all 3 list lines, got {rects:?}"
        );
        assert!(
            rects.iter().all(|r| r.max_x() < 450.0),
            "multiline RichContent list selection must stay tight instead of filling 770pt: {rects:?}"
        );
        set_markdown_style(MarkdownStyle::default());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn list_marker_only_measurement_matches_full_unbounded_coretext_layout() {
        let profile = MarkdownProfile::default();
        let decorations = MarkdownDecorations::default();
        let cases = [
            ("- short item", 360.0_f32),
            (
                "- **bold** and *italic* item with enough words to wrap across multiple lines",
                200.0,
            ),
            (
                "1. ordered item using `inline_code()` and wrapping across two or more lines",
                220.0,
            ),
            (
                "87. **秋月城跡**：中文列表包含 `代码片段` 与 **加粗文本** 以及换行验证",
                210.0,
            ),
            ("12345. narrow fallback check", 16.0),
        ];
        for (markdown, width) in cases {
            let doc = RichDocument::from_styled_markdown(markdown);
            let block = &doc.blocks()[0];
            let spec = ShapedBlockSpec {
                display: block.display(),
                role: block.role(),
                kind: block.kind(),
                gap_after: false,
                extras: BlockExtras {
                    decoration: block.decoration.clone(),
                    inline: block.inline_code.clone(),
                    inline_styles: block.inline_styles.clone(),
                    image: None,
                },
            };
            let Decoration::List { marker_bytes, .. } = spec.extras.decoration else {
                panic!("expected list decoration for {markdown:?}");
            };
            let value = doc.text();
            let mut host = RealCoreTextHost::new();
            let actual = shape(
                &mut host,
                value,
                &spec,
                Some(width),
                &profile,
                Some(&decorations),
                None,
            );
            let mut ref_host = RealCoreTextHost::new();
            let face = profile.block(spec.kind);
            let base = font(face, 1.0);
            let code_font = font(&profile.code, 1.0);
            let ctx = InlineShapeContext {
                base: &base,
                code_font: &code_font,
                role: spec.role,
                height: base.size * face.line_height_multiple,
                decorations: Some(&decorations),
                scale: 1.0,
            };
            let mut split = value.to_owned();
            split.replace_range(marker_bytes..marker_bytes + 1, "\n");
            let full_nat = ctx.shape(
                &mut ref_host,
                &split,
                &spec.extras.inline,
                &spec.extras.inline_styles,
                None,
            );
            let mw = full_nat.lines.first().unwrap().width_trimmed;
            let column = f64::from(decorations.list_marker_column_width).max(mw);
            let offset = column + f64::from(decorations.list_marker_gap);
            let body_w = (f64::from(width) - offset).max(1.0);
            let expected = if body_w < mw {
                ctx.shape(
                    &mut ref_host,
                    value,
                    &spec.extras.inline,
                    &spec.extras.inline_styles,
                    Some(width),
                )
            } else {
                let mut p = ctx.shape(
                    &mut ref_host,
                    &split,
                    &spec.extras.inline,
                    &spec.extras.inline_styles,
                    Some(body_w as f32),
                );
                let inner = Rc::make_mut(&mut p);
                if inner.lines.len() < 2 {
                    ctx.shape(
                        &mut ref_host,
                        value,
                        &spec.extras.inline,
                        &spec.extras.inline_styles,
                        Some(width),
                    )
                } else {
                    translate(&mut inner.lines[0], column - mw);
                    for line in &mut inner.lines[1..] {
                        translate(line, offset);
                    }
                    let first_body = inner.lines.remove(1);
                    join(&mut inner.lines[0], first_body);
                    let mut y = 0.0;
                    for line in &mut inner.lines {
                        line.baseline_y += y - line.top;
                        line.top = y;
                        y += line.height;
                    }
                    p
                }
            };
            assert_eq!(host.unbounded, vec![value[..marker_bytes].to_owned()]);
            assert_eq!(actual.lines.len(), expected.lines.len(), "{markdown:?}");
            assert!((actual.height - expected.height).abs() < 1e-6);
            assert!((actual.width - expected.width).abs() < 1e-6);
            for (a, e) in actual.lines.iter().zip(expected.lines.iter()) {
                assert_eq!((&a.utf16, &a.bytes), (&e.utf16, &e.bytes));
                assert!((a.top - e.top).abs() < 1e-6);
                assert!((a.height - e.height).abs() < 1e-6);
                assert!((a.baseline_y - e.baseline_y).abs() < 1e-6);
                assert!((a.width - e.width).abs() < 1e-6);
                assert!((a.width_trimmed - e.width_trimmed).abs() < 1e-6);
                assert_eq!(a.carets.len(), e.carets.len());
                assert_eq!(a.graphemes.len(), e.graphemes.len());
                for ((ai, ax), (ei, ex)) in a.carets.iter().zip(e.carets.iter()) {
                    assert_eq!(ai, ei);
                    assert!((ax - ex).abs() < 1e-6);
                }
            }
        }
    }
}
