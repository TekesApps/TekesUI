//! Caret, hit-test and selection rectangles share the very same shaped line boxes.
use crate::Paragraph;
use std::ops::Range;
use tekes_ui_scene::{Point, Rect};
impl Paragraph {
    pub fn caret_rect(&self, index: usize, width: f32) -> Rect {
        let Some(line) = self
            .lines
            .iter()
            .find(|l| index >= l.utf16.start && index < l.utf16.end)
            .or_else(|| self.lines.last())
        else {
            return Rect::default();
        };
        let x = line
            .graphemes
            .iter()
            .find(|g| g.start == index)
            .map(|g| g.x_start)
            .or_else(|| {
                (index == line.utf16.end)
                    .then(|| line.graphemes.last().map(|g| g.x_end))
                    .flatten()
            })
            .or_else(|| line.carets.iter().find(|v| v.0 == index).map(|v| v.1))
            .unwrap_or(line.width);
        Rect::new(x as f32, line.top as f32, width, line.height as f32)
    }
    /// Hit-test a document-local point. An explicit newline belongs to its old
    /// line; clicking to the right of text must not jump to the next line.
    pub fn hit_test(&self, point: Point) -> usize {
        let Some(line) = self
            .lines
            .iter()
            .find(|l| f64::from(point.y) < l.top + l.height)
            .or_else(|| self.lines.last())
        else {
            return 0;
        };
        let px = f64::from(point.x);
        if !line.graphemes.is_empty() {
            let valid_spans = line
                .graphemes
                .iter()
                .filter(|g| !line.has_newline || g.end < line.utf16.end);
            for g in valid_spans.clone() {
                let lo = g.x_start.min(g.x_end);
                let hi = g.x_start.max(g.x_end);
                if px >= lo && px <= hi {
                    return if (g.x_start - px).abs() <= (g.x_end - px).abs() {
                        g.start
                    } else {
                        g.end
                    };
                }
            }
            return valid_spans
                .flat_map(|g| [(g.start, g.x_start), (g.end, g.x_end)])
                .min_by(|a, b| (a.1 - px).abs().total_cmp(&(b.1 - px).abs()))
                .map_or(line.utf16.start, |v| v.0);
        }
        for pair in line.carets.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.0 >= b.0 || (line.has_newline && b.0 == line.utf16.end) {
                continue;
            }
            let lo = a.1.min(b.1);
            let hi = a.1.max(b.1);
            if px >= lo && px <= hi {
                return if (a.1 - px).abs() <= (b.1 - px).abs() {
                    a.0
                } else {
                    b.0
                };
            }
        }
        line.carets
            .iter()
            .filter(|v| !line.has_newline || v.0 < line.utf16.end)
            .min_by(|a, b| (a.1 - px).abs().total_cmp(&(b.1 - px).abs()))
            .map_or(line.utf16.start, |v| v.0)
    }
    /// Tight advance-width rectangles per selected visual span. Explicit newlines
    /// do not stretch across trailing blank viewport space; selected empty lines
    /// and standalone newline-only selections emit a narrow indicator.
    pub fn selection_rects(&self, range: Range<usize>, viewport: Rect) -> Vec<Rect> {
        let mut out = Vec::new();
        for line in &self.lines {
            let y = line.top as f32;
            let height = line.height as f32;
            if range.end <= line.utf16.start
                || range.start >= line.utf16.end
                || y + height < viewport.min_y()
                || y > viewport.max_y()
            {
                continue;
            }
            let mut intervals: Vec<(f32, f32)> = if !line.graphemes.is_empty() {
                line.graphemes
                    .iter()
                    .filter(|g| g.start >= range.start && g.end <= range.end)
                    .map(|g| {
                        let a = g.x_start as f32;
                        let b = g.x_end as f32;
                        (a.min(b), a.max(b))
                    })
                    .filter(|(a, b)| b > a)
                    .collect()
            } else {
                line.carets
                    .windows(2)
                    .filter(|pair| {
                        pair[0].0 < pair[1].0 && pair[0].0 >= range.start && pair[1].0 <= range.end
                    })
                    .map(|pair| {
                        let a = pair[0].1 as f32;
                        let b = pair[1].1 as f32;
                        (a.min(b), a.max(b))
                    })
                    .filter(|(a, b)| b > a)
                    .collect()
            };
            if intervals.is_empty() && line.has_newline && range.end >= line.utf16.end {
                let newline_span = if !line.graphemes.is_empty() {
                    line.graphemes
                        .last()
                        .filter(|g| g.end == line.utf16.end && g.start >= range.start)
                        .map(|g| (g.start, g.end, g.x_start as f32))
                } else {
                    line.carets
                        .windows(2)
                        .rev()
                        .find(|pair| {
                            pair[1].0 == line.utf16.end
                                && pair[0].0 < pair[1].0
                                && pair[0].0 >= range.start
                        })
                        .map(|pair| (pair[0].0, pair[1].0, pair[0].1 as f32))
                };
                if let Some((nl_start, nl_end, nl_x)) = newline_span {
                    let is_empty_line = nl_start == line.utf16.start;
                    let is_newline_only_selection = range.start == nl_start && range.end == nl_end;
                    if is_empty_line || is_newline_only_selection {
                        let indicator_w = (height * 0.25).clamp(4.0, 6.0);
                        intervals.push((nl_x, nl_x + indicator_w));
                    }
                }
            }
            intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut merged: Vec<(f32, f32)> = Vec::new();
            for (x, end) in intervals {
                if let Some(last) = merged.last_mut()
                    && x <= last.1 + 0.01
                {
                    last.1 = last.1.max(end);
                } else {
                    merged.push((x, end));
                }
            }
            for (x, end) in merged {
                out.push(Rect::new(x, y, end - x, height));
            }
        }
        out
    }
    /// Single-line controls center their typographic line box vertically. Multiline
    /// documents remain top aligned. Text is left aligned to the padded content edge.
    pub fn origin_in(&self, viewport: Rect, center_vertically: bool) -> Point {
        Point::new(
            viewport.min_x(),
            viewport.min_y()
                + if center_vertically {
                    (viewport.size.height - self.height as f32).max(0.0) * 0.5
                } else {
                    0.0
                },
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::{Line, Paragraph};
    use std::ops::Range;
    use tekes_ui_scene::Rect;

    fn carets_line(
        index: usize,
        utf16: Range<usize>,
        top: f64,
        height: f64,
        width: f64,
        carets: Vec<(usize, f64)>,
        has_newline: bool,
    ) -> Line {
        Line {
            index,
            utf16: utf16.clone(),
            bytes: utf16,
            ascent: height * 0.8,
            descent: height * 0.2,
            leading: 0.0,
            height,
            top,
            baseline_y: top + height * 0.8,
            width,
            width_trimmed: width,
            runs: Vec::new(),
            carets,
            graphemes: Vec::new(),
            has_newline,
        }
    }

    #[test]
    fn carets_fallback_multiline_selection_is_tight_and_marks_empty_or_newline_only() {
        let viewport = Rect::new(0.0, 0.0, 770.0, 600.0);

        // Case 1: Three non-empty newline-terminated lines stay tight to line width.
        let p_multi = Paragraph {
            lines: vec![
                carets_line(
                    0,
                    0..4,
                    0.0,
                    20.0,
                    60.0,
                    vec![(0, 0.0), (3, 60.0), (4, 60.0)],
                    true,
                ),
                carets_line(
                    1,
                    4..9,
                    20.0,
                    20.0,
                    80.0,
                    vec![(4, 0.0), (8, 80.0), (9, 80.0)],
                    true,
                ),
                carets_line(
                    2,
                    9..12,
                    40.0,
                    20.0,
                    45.0,
                    vec![(9, 0.0), (12, 45.0)],
                    false,
                ),
            ],
            height: 60.0,
            width: 80.0,
            default_line_height: 20.0,
            fonts: Vec::new(),
            utf16_len: 12,
        };
        let rects = p_multi.selection_rects(0..12, viewport);
        assert_eq!(rects.len(), 3);
        assert!((rects[0].max_x() - 60.0).abs() < 0.01);
        assert!((rects[1].max_x() - 80.0).abs() < 0.01);
        assert!((rects[2].max_x() - 45.0).abs() < 0.01);

        // Case 2: Empty middle line gets a narrow 4..=6pt indicator; neighbors stay tight.
        let p_empty = Paragraph {
            lines: vec![
                carets_line(
                    0,
                    0..4,
                    0.0,
                    20.0,
                    50.0,
                    vec![(0, 0.0), (3, 50.0), (4, 50.0)],
                    true,
                ),
                carets_line(1, 4..5, 20.0, 20.0, 0.0, vec![(4, 0.0), (5, 0.0)], true),
                carets_line(2, 5..8, 40.0, 20.0, 70.0, vec![(5, 0.0), (8, 70.0)], false),
            ],
            height: 60.0,
            width: 70.0,
            default_line_height: 20.0,
            fonts: Vec::new(),
            utf16_len: 8,
        };
        let empty_rects = p_empty.selection_rects(0..8, viewport);
        assert_eq!(empty_rects.len(), 3);
        assert!((empty_rects[0].max_x() - 50.0).abs() < 0.01);
        assert_eq!(empty_rects[1].min_x(), 0.0);
        assert!((4.0..=6.0).contains(&empty_rects[1].size.width));
        assert!((empty_rects[2].max_x() - 70.0).abs() < 0.01);

        // Case 3: Selection starting at trailing newline of line 1 into line 2 emits only line 2.
        let tail_to_next = p_multi.selection_rects(3..12, viewport);
        assert_eq!(tail_to_next.len(), 2);
        assert_eq!(tail_to_next[0].min_y(), 20.0);
        assert_eq!(tail_to_next[1].min_y(), 40.0);

        // Case 4: Selection covering solely the trailing newline emits a narrow indicator at line end.
        let nl_only = p_multi.selection_rects(3..4, viewport);
        assert_eq!(nl_only.len(), 1);
        assert_eq!(nl_only[0].min_y(), 0.0);
        assert!((nl_only[0].min_x() - 60.0).abs() < 0.01);
        assert!((4.0..=6.0).contains(&nl_only[0].size.width));
    }
}
