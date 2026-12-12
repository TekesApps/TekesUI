//! Opt-in, read-only label layout. The original source remains separate from
//! visible glyphs; this result is not an editable caret/selection document.
mod semantic;
use crate::Paragraph;
pub use semantic::{
    LabelForeground, LabelForegroundRun, LabelSourceVersion, MAX_SEMANTIC_LABEL_RUNS,
    MAX_SEMANTIC_LABEL_UTF16, SemanticLabel, SemanticLabelError,
};
use std::{borrow::Cow, num::NonZeroUsize, ops::Range};
/// Behaviour at the last visible line, or an indivisible glyph wider than its slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LabelOverflow {
    #[default]
    Clip,
    TailEllipsis,
}
/// Defaults preserve the existing unlimited wrapping path. Limits are positive;
/// caller-provided zero cannot silently turn into an arbitrary line count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LabelOptions {
    pub max_lines: Option<NonZeroUsize>,
    pub overflow: LabelOverflow,
}
impl LabelOptions {
    pub fn single_line(overflow: LabelOverflow) -> Self {
        Self {
            max_lines: NonZeroUsize::new(1),
            overflow,
        }
    }
}
/// Opt-in typographic craft options for read-only labels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TypographyOptions {
    pub widow_suppression: bool,
    pub hanging_punctuation: bool,
    pub optical_sizing: bool,
}
impl TypographyOptions {
    pub const fn with_widow_suppression(mut self, enabled: bool) -> Self {
        self.widow_suppression = enabled;
        self
    }
    pub const fn with_hanging_punctuation(mut self, enabled: bool) -> Self {
        self.hanging_punctuation = enabled;
        self
    }
    pub const fn with_optical_sizing(mut self, enabled: bool) -> Self {
        self.optical_sizing = enabled;
        self
    }
}
/// Per-line optical overhang distances (in points) for hanging punctuation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineOpticalOverhang {
    pub leading: f64,
    pub trailing: f64,
}
fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}
fn is_cjk_trailing_punct(ch: char) -> bool {
    matches!(
        ch,
        '。' | '，'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '」'
            | '』'
            | '）'
            | '》'
            | '】'
            | '”'
            | '’'
            | '…'
            | '—'
            | '．'
            | '·'
    )
}
/// Prevent a lone trailing word or orphan CJK glyph from wrapping onto the final
/// line of a `\n`-delimited paragraph while preserving exact line boundaries.
pub fn suppress_widow(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for (idx, para) in text.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = para.trim_end_matches([' ', '\t']);
        let suffix = &para[trimmed.len()..];
        let word_count = trimmed.split_whitespace().count();
        if word_count >= 3
            && let Some((head, tail)) = trimmed.rsplit_once(' ')
            && !tail.is_empty()
            && tail.chars().count() <= 16
        {
            out.push_str(head);
            out.push('\u{00A0}');
            out.push_str(tail);
            out.push_str(suffix);
            continue;
        }
        if trimmed.chars().any(is_cjk) && trimmed.chars().count() >= 4 {
            let mut iter = trimmed.char_indices().rev().peekable();
            while let Some(&(_, ch)) = iter.peek() {
                if is_cjk_trailing_punct(ch) {
                    iter.next();
                } else {
                    break;
                }
            }
            if let Some((split_idx, last_cjk)) = iter.next()
                && is_cjk(last_cjk)
                && let Some((_, prev_ch)) = iter.next()
                && !prev_ch.is_whitespace()
                && prev_ch != '\u{2060}'
                && prev_ch != '\u{00A0}'
            {
                out.push_str(&trimmed[..split_idx]);
                out.push('\u{2060}');
                out.push_str(&trimmed[split_idx..]);
                out.push_str(suffix);
                continue;
            }
        }
        out.push_str(para);
    }
    out
}
/// Inspect the leading character of a shaped line for optical overhang ratio.
pub fn leading_hanging_punctuation(line_text: &str) -> Option<(char, f64)> {
    let ch = line_text.chars().next()?;
    match ch {
        '「' | '『' | '（' | '《' | '【' | '“' | '‘' => Some((ch, 0.5)),
        '"' | '\'' | '«' => Some((ch, 0.7)),
        _ => None,
    }
}
/// Inspect the trailing character of a shaped line (ignoring line breaks and
/// trailing ASCII spaces) for optical overhang ratio.
pub fn trailing_hanging_punctuation(line_text: &str) -> Option<(char, f64)> {
    let ch = line_text
        .trim_end_matches(['\n', '\r', '\u{2028}', '\u{2029}', ' '])
        .chars()
        .next_back()?;
    match ch {
        '」' | '』' | '）' | '》' | '】' | '”' | '’' | '。' | '，' | '、' | '；' | '：' | '！'
        | '？' => Some((ch, 0.5)),
        '"' | '\'' | '»' => Some((ch, 0.7)),
        '.' | ',' | ';' | ':' | '-' => Some((ch, 0.5)),
        _ => None,
    }
}
fn capped_overhang_advance(raw: Option<f64>, width_trimmed: f64, fallback_cap: f64) -> f64 {
    let adv = match raw {
        Some(v) => v.max(0.0),
        None if width_trimmed > 0.0 => fallback_cap,
        None => 0.0,
    };
    if fallback_cap > 0.0 {
        adv.min(fallback_cap)
    } else {
        adv
    }
}
pub(crate) fn apply_hanging_punctuation(
    paragraph: &mut Paragraph,
    source: &str,
) -> Vec<LineOpticalOverhang> {
    let fallback_cap = (paragraph.default_line_height * 0.8).max(0.0);
    let mut overhangs = Vec::with_capacity(paragraph.lines.len());
    for line in &mut paragraph.lines {
        let line_str = source.get(line.bytes.clone()).unwrap_or("");
        let leading_ratio = leading_hanging_punctuation(line_str).map(|(_, r)| r);
        let trailing_ratio = trailing_hanging_punctuation(line_str).map(|(_, r)| r);
        let mut first_x = None;
        let mut second_x = None;
        for (idx, g) in line.runs.iter().flat_map(|r| r.glyphs.iter()).enumerate() {
            if idx == 0 {
                first_x = Some(g.x);
            } else {
                second_x = Some(g.x);
                break;
            }
        }
        let leading = if let Some(ratio) = leading_ratio {
            let raw = match (first_x, second_x) {
                (Some(x0), Some(x1)) => Some(x1 - x0),
                (Some(x0), None) => Some(line.width_trimmed - x0),
                (None, _) => None,
            };
            capped_overhang_advance(raw, line.width_trimmed, fallback_cap) * ratio
        } else {
            0.0
        };
        let trailing = if let Some(ratio) = trailing_ratio {
            let trimmed = line_str.trim_end_matches(['\n', '\r', '\u{2028}', '\u{2029}', ' ']);
            let trimmed_end_utf16 = line.utf16.start + trimmed.encode_utf16().count();
            let last_glyph_x = line
                .runs
                .iter()
                .flat_map(|r| r.glyphs.iter())
                .filter(|g| g.utf16_index < trimmed_end_utf16)
                .map(|g| g.x)
                .next_back()
                .or_else(|| {
                    line.runs
                        .iter()
                        .flat_map(|r| r.glyphs.iter())
                        .map(|g| g.x)
                        .next_back()
                });
            let raw = last_glyph_x.map(|x_last| line.width_trimmed - x_last);
            capped_overhang_advance(raw, line.width_trimmed, fallback_cap) * ratio
        } else {
            0.0
        };
        if leading > 0.0 {
            for run in &mut line.runs {
                for glyph in &mut run.glyphs {
                    glyph.x -= leading;
                }
            }
            for (_, x) in &mut line.carets {
                *x -= leading;
            }
            for grapheme in &mut line.graphemes {
                grapheme.x_start -= leading;
                grapheme.x_end -= leading;
            }
        }
        overhangs.push(LineOpticalOverhang { leading, trailing });
    }
    overhangs
}
pub(crate) fn finish_typography_label<F>(
    text: &str,
    typography: TypographyOptions,
    shape_fn: F,
) -> LabelLayout
where
    F: FnOnce(&str, bool) -> LabelLayout,
{
    if typography == TypographyOptions::default() {
        return shape_fn(text, false);
    }
    let effective = if typography.widow_suppression {
        Cow::Owned(suppress_widow(text))
    } else {
        Cow::Borrowed(text)
    };
    let mut layout = shape_fn(&effective, typography.optical_sizing);
    layout.source = text.into();
    if typography.hanging_punctuation {
        layout.optical_overhangs = apply_hanging_punctuation(&mut layout.paragraph, &effective);
    }
    layout
}
/// Immutable label result: measure and glyph paint consume the same paragraph.
/// Synthetic ellipsis glyphs have a zero-length source cluster at their cut;
/// `elided_utf16` records omitted source. Never use this as editor geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelLayout {
    pub(crate) source: String,
    pub(crate) paragraph: Paragraph,
    pub(crate) width: f64,
    pub(crate) line_spacing: f64,
    pub(crate) elided_utf16: Vec<Range<usize>>,
    pub(crate) optical_overhangs: Vec<LineOpticalOverhang>,
}
impl LabelLayout {
    /// Construct a [`LabelLayout`] from any [`crate::Shaper`] backend's shaped [`Paragraph`].
    pub fn new(
        source: impl Into<String>,
        paragraph: Paragraph,
        width: f64,
        line_spacing: f64,
        elided_utf16: Vec<Range<usize>>,
    ) -> Self {
        Self {
            source: source.into(),
            paragraph,
            width,
            line_spacing,
            elided_utf16,
            optical_overhangs: Vec::new(),
        }
    }

    /// Apply the host design system's minimum line box without changing glyph
    /// advances, visible rows, source identity or native fallback-font metrics.
    pub fn with_min_line_height(mut self, minimum: f64) -> Self {
        if !minimum.is_finite() || minimum <= 0. {
            return self;
        }
        let mut top = 0.;
        let count = self.paragraph.lines.len();
        for (idx, line) in self.paragraph.lines.iter_mut().enumerate() {
            let height = line.height.max(minimum);
            line.top = top;
            line.height = height;
            line.baseline_y = top + (height - line.ascent - line.descent) * 0.5 + line.ascent;
            top += height;
            if idx + 1 < count {
                top += self.line_spacing;
            }
        }
        let default_lh = self.paragraph.default_line_height.max(minimum);
        self.paragraph.default_line_height = default_lh;
        self.paragraph.height = default_lh.max(top);
        self
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn paragraph(&self) -> &Paragraph {
        &self.paragraph
    }
    /// Slot-constrained measured width; Clip may retain glyphs beyond it.
    pub fn width(&self) -> f64 {
        self.width
    }
    pub fn height(&self) -> f64 {
        self.paragraph.height
    }
    pub fn elided_utf16(&self) -> &[Range<usize>] {
        &self.elided_utf16
    }
    pub fn is_truncated(&self) -> bool {
        !self.elided_utf16.is_empty() || self.paragraph.width > self.width
    }
    pub fn line_overhang(&self, line_index: usize) -> LineOpticalOverhang {
        self.optical_overhangs
            .get(line_index)
            .copied()
            .unwrap_or_default()
    }
    pub fn optical_overhangs(&self) -> &[LineOpticalOverhang] {
        &self.optical_overhangs
    }
    pub fn with_optical_overhangs(mut self, overhangs: Vec<LineOpticalOverhang>) -> Self {
        self.optical_overhangs = overhangs;
        self
    }
}
