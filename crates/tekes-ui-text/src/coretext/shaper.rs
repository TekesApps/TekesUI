//! CoreText 排版与字体回退。
//!
//! 流程对照参照实现的多行 shaper（`MetalTextShaper.shape`）：
//!
//! 1. 以基础字体建一个属性字符串（只设字体属性，整串一个字体），字体回退完全交给
//!    CoreText 的自动级联：不调 `CTFontCreateForString`，不设级联列表；
//! 2. `CTTypesetterCreateWithAttributedString`，逐行 `CTTypesetterSuggestLineBreak`
//!    加 `CTTypesetterCreateLine`；
//! 3. 每行的 ascent/descent/leading/宽度取自 `CTLineGetTypographicBounds`，所以回退字体
//!    的度量会把所在行撑高；行高 `ceil(ascent + descent + max(0, leading))`；
//! 4. 基线 `= 行顶 + ascent`，不取整；行间距加在每行之后，没有段间距；
//! 5. 文本为空或以 `\n` 结尾时，补一个基础字体行高的空行。
//!
//! # 与参照实现的有意差异
//!
//! - 兜底前进：`SuggestLineBreak` 返回 0 时，参照实现强制前进 1 个 UTF-16 单元，
//!   可能切开代理对和组合字符；这里前进一个**字素簇**（`CFStringGetRangeOfComposedCharacterSequence`），
//!   不会把 emoji、组合字符序列切开。

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::ops::Range;
use std::ptr::NonNull;

use objc2_core_foundation::{
    CFArray, CFDictionary, CFMutableAttributedString, CFNumber, CFRange, CFRetained, CFString,
    CGPoint, CGSize,
};
use objc2_core_text::{
    CTFont, CTFontSymbolicTraits, CTLine, CTRun, CTRunStatus, CTTypesetter, kCTFontAttributeName,
    kCTKernAttributeName,
};

use super::fonts::CoreTextFonts;
use crate::model::{
    FontInfo, FontRun, GraphemeSpan, Line, Paragraph, ShapeOptions, ShapedGlyph, ShapedRun,
};
use crate::style::TextStyle;
use crate::traits::{FontFallback, Shaper};
use crate::utf16::Utf16Map;
use tekes_ui_scene::FontKey;

/// 参照实现传给 CoreText 的宽度下限（pt）：`max(1, width)`。
const MIN_WIDTH: f64 = 1.0;
/// 不换行时传给断行函数的宽度。
const UNBOUNDED_WIDTH: f64 = 1.0e7;
/// Font-size minimum line-height floor ratio applied when a face's natural
/// `ascent + descent + leading` is abnormally tight (keeps 13pt SF at 16pt).
const MIN_LINE_HEIGHT_RATIO: f64 = 1.2;
/// Negative kerning ratios (in em) applied to full-width CJK punctuation with
/// excessive trailing whitespace in proportional prose.
const CJK_STOP_KERN_EM: f64 = -0.35;
const CJK_COLON_KERN_EM: f64 = -0.25;

fn cjk_punctuation_kern_ratio(ch: char) -> Option<f64> {
    match ch {
        '、' | '，' | '。' => Some(CJK_STOP_KERN_EM),
        '：' | '；' | '！' => Some(CJK_COLON_KERN_EM),
        _ => None,
    }
}

fn font_is_monospace(font: &CTFont) -> bool {
    // SAFETY: read-only symbolic traits query on a valid CTFont.
    unsafe {
        font.symbolic_traits()
            .contains(CTFontSymbolicTraits::TraitMonoSpace)
    }
}

fn apply_cjk_punctuation_compression(
    attributed: &CFMutableAttributedString,
    text: &str,
    font: &CTFont,
) {
    if font_is_monospace(font) {
        return;
    }
    // SAFETY: read-only point size query on a valid CTFont.
    let size = unsafe { font.size() };
    if !size.is_finite() || size <= 0.0 {
        return;
    }
    let stop_kern = CFNumber::new_f64(size * CJK_STOP_KERN_EM);
    let colon_kern = CFNumber::new_f64(size * CJK_COLON_KERN_EM);
    let mut utf16_offset = 0isize;
    for ch in text.chars() {
        let len = ch.len_utf16() as isize;
        if let Some(ratio) = cjk_punctuation_kern_ratio(ch) {
            let kern = if ratio == CJK_STOP_KERN_EM {
                &stop_kern
            } else {
                &colon_kern
            };
            // SAFETY: `utf16_offset..utf16_offset + len` is inside `attributed`
            // and `kCTKernAttributeName` takes a `CFNumber`.
            unsafe {
                CFMutableAttributedString::set_attribute(
                    Some(attributed),
                    CFRange::new(utf16_offset, len),
                    Some(kCTKernAttributeName),
                    Some(kern.as_ref()),
                );
            }
        }
        utf16_offset += len;
    }
}

/// CoreText 排版器，同时实现 [`Shaper`] 与 [`FontFallback`]。
#[derive(Clone, Debug, Default)]
pub struct CoreTextShaper {
    fonts: CoreTextFonts,
}

impl CoreTextShaper {
    pub fn new(fonts: CoreTextFonts) -> CoreTextShaper {
        CoreTextShaper { fonts }
    }

    pub fn fonts(&self) -> &CoreTextFonts {
        &self.fonts
    }
}

/// Immutable document preparation, reusable across container widths. Keeping it
/// with the document avoids repeating CoreText fallback/shaping setup on resize.
/// It shares the same single-thread ownership as CoreTextFonts.
#[derive(Debug)]
pub struct PreparedText {
    text: String,
    base: CFRetained<CTFont>,
    typeset: Typeset,
    map: Utf16Map,
    grapheme_lengths: Vec<usize>,
    carets: RefCell<CaretCache>,
}

#[derive(Clone, Debug)]
struct CachedLineGeometry {
    carets: Vec<(usize, f64)>,
    graphemes: Vec<GraphemeSpan>,
}

/// Width-independent CTLine caret geometry, keyed by the exact typesetter
/// range. Bounded by caret entries, not by width count. No font-registry keys,
/// selection state or visible-only data are cached here.
#[derive(Debug, Default)]
struct CaretCache {
    entries: HashMap<(usize, usize), CachedLineGeometry>,
    order: VecDeque<(usize, usize)>,
    size: usize,
}
impl CaretCache {
    fn insert(&mut self, key: (usize, usize), value: CachedLineGeometry, budget: usize) {
        let weight = value.carets.len();
        if weight > budget {
            return;
        }
        while self.size + weight > budget {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.entries.remove(&old) {
                self.size -= removed.carets.len();
            }
        }
        self.size += weight;
        self.entries.insert(key, value);
        self.order.push_back(key);
    }
}

#[derive(Clone, Debug)]
struct RunSpan {
    start: usize,
    end: usize,
    is_rtl: bool,
    left: f64,
    right: f64,
    /// Exact rendered glyph x-offsets by UTF-16 index for multi-glyph LTR
    /// kerned runs, avoiding CoreText's half-kern split in `offset_for_string_index`.
    kerned_glyph_x: Vec<(usize, f64)>,
}

fn run_has_kern(run: &CTRun) -> bool {
    // SAFETY: read-only dictionary lookup on immutable CTRun attributes.
    unsafe {
        let attrs: CFRetained<CFDictionary> = run.attributes();
        let key = kCTKernAttributeName as *const CFString as *const c_void;
        !attrs.value(key).is_null()
    }
}

fn line_run_spans(line: &CTLine, trailing_whitespace: f64) -> Vec<RunSpan> {
    let runs = runs_of(line);
    let mut cursor = 0.0_f64;
    if trailing_whitespace > 0.0
        && let Some(first) = runs.first()
    {
        // SAFETY: read-only queries on immutable `CTRun` owned by `line`.
        unsafe {
            if first.status().contains(CTRunStatus::RightToLeft) && first.glyph_count() > 0 {
                let mut pos = CGPoint { x: 0.0, y: 0.0 };
                let mut adv = CGSize {
                    width: 0.0,
                    height: 0.0,
                };
                first.positions(CFRange::new(0, 1), NonNull::from(&mut pos));
                first.advances(CFRange::new(0, 1), NonNull::from(&mut adv));
                if pos.x < -1e-3 && pos.x + adv.width <= 1e-3 {
                    let rw = first.typographic_bounds(
                        CFRange::new(0, 0),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    );
                    if rw.is_finite() {
                        cursor = -rw;
                    }
                }
            }
        }
    }
    let mut spans = Vec::with_capacity(runs.len());
    for run in runs {
        // SAFETY: read-only queries on an immutable `CTRun` owned by `line`.
        let (glyph_count, string_range, status, rw) = unsafe {
            (
                run.glyph_count(),
                run.string_range(),
                run.status(),
                run.typographic_bounds(
                    CFRange::new(0, 0),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ),
            )
        };
        let width = if rw.is_finite() { rw.max(0.0) } else { 0.0 };
        let left = cursor;
        let right = cursor + width;
        cursor = right;
        if glyph_count <= 0 || string_range.location < 0 || string_range.length <= 0 {
            continue;
        }
        let start = string_range.location as usize;
        let end = start + string_range.length as usize;
        let is_rtl = status.contains(CTRunStatus::RightToLeft);
        let mut kerned_glyph_x = Vec::new();
        if !is_rtl && glyph_count > 1 && run_has_kern(&run) {
            let count = glyph_count as usize;
            let mut positions = vec![CGPoint { x: 0.0, y: 0.0 }; count];
            let mut indices = vec![0isize; count];
            // SAFETY: buffers match `glyph_count`; CFRange(0, 0) covers the whole run.
            unsafe {
                run.positions(
                    CFRange::new(0, 0),
                    NonNull::new(positions.as_mut_ptr()).unwrap(),
                );
                run.string_indices(
                    CFRange::new(0, 0),
                    NonNull::new(indices.as_mut_ptr()).unwrap(),
                );
            }
            kerned_glyph_x.reserve(count);
            for (pos, idx) in positions.into_iter().zip(indices) {
                if idx >= 0 && pos.x.is_finite() {
                    kerned_glyph_x.push((idx as usize, pos.x));
                }
            }
        }
        spans.push(RunSpan {
            start,
            end,
            is_rtl,
            left,
            right,
            kerned_glyph_x,
        });
    }
    spans
}

fn run_edge_for_index(line: &CTLine, run: &RunSpan, index: usize) -> f64 {
    if index == run.start {
        if run.is_rtl { run.right } else { run.left }
    } else if index == run.end {
        if run.is_rtl { run.left } else { run.right }
    } else if let Some(&(_, x)) = run.kerned_glyph_x.iter().find(|&&(i, _)| i == index) {
        x.clamp(run.left, run.right)
    } else {
        // Strictly inside a single directional `CTRun`: primary offset is unambiguous.
        // SAFETY: `index` lies strictly within `run.start..run.end` of `line`.
        unsafe {
            let x = line.offset_for_string_index(index as isize, std::ptr::null_mut());
            x.clamp(run.left, run.right)
        }
    }
}

fn compute_line_geometry(
    line: &CTLine,
    utf16: Range<usize>,
    grapheme_lengths: &[usize],
    cf_text: &CFString,
    trailing_whitespace: f64,
) -> CachedLineGeometry {
    let run_spans = line_run_spans(line, trailing_whitespace);
    let mut graphemes = Vec::new();
    let mut index = utf16.start;
    while index < utf16.end {
        let len = grapheme_lengths[index];
        let step = if len == 0 {
            grapheme_len_at(cf_text, index)
        } else {
            len
        };
        let g0 = index;
        let g1 = (index + step).min(utf16.end);
        let overlapping: Vec<&RunSpan> = run_spans
            .iter()
            .filter(|r| r.start < g1 && r.end > g0)
            .collect();
        let (x_start, x_end) = if overlapping.len() == 1 {
            let r = overlapping[0];
            (
                run_edge_for_index(line, r, g0),
                run_edge_for_index(line, r, g1),
            )
        } else if !overlapping.is_empty() {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for r in &overlapping {
                let s = g0.max(r.start);
                let e = g1.min(r.end);
                let xa = run_edge_for_index(line, r, s);
                let xb = run_edge_for_index(line, r, e);
                lo = lo.min(xa.min(xb));
                hi = hi.max(xa.max(xb));
            }
            if overlapping[0].is_rtl {
                (hi, lo)
            } else {
                (lo, hi)
            }
        } else {
            // Line-end control characters without glyph runs (e.g., hard newline).
            // SAFETY: `g0` is within `line`'s string range.
            let x = unsafe { line.offset_for_string_index(g0 as isize, std::ptr::null_mut()) };
            (x, x)
        };
        graphemes.push(GraphemeSpan {
            start: g0,
            end: g1,
            x_start,
            x_end,
        });
        index = g1;
    }

    let carets = if let Some(first) = graphemes.first() {
        let mut out = Vec::with_capacity(graphemes.len() + 2);
        out.push((first.start, first.x_start));
        for i in 0..graphemes.len() {
            if i + 1 < graphemes.len() {
                let b = graphemes[i].end;
                let x_in = graphemes[i].x_end;
                let x_out = graphemes[i + 1].x_start;
                out.push((b, x_in));
                if (x_in - x_out).abs() > 1e-4 {
                    out.push((b, x_out));
                }
            } else {
                out.push((graphemes[i].end, graphemes[i].x_end));
            }
        }
        out
    } else {
        // SAFETY: `utf16.start` is valid on empty line.
        let x = unsafe { line.offset_for_string_index(utf16.start as isize, std::ptr::null_mut()) };
        vec![(utf16.start, x)]
    };

    CachedLineGeometry { carets, graphemes }
}

/// Read-only viewport layout. It retains full line geometry, but copies glyphs
/// only for visible lines plus overscan and never builds editing/caret maps.
/// Use `shape_prepared` for editing, selection, hit testing and accessibility.
#[derive(Debug)]
pub struct DisplayParagraph {
    paragraph: Paragraph,
    visible_y: Range<f32>,
}
impl DisplayParagraph {
    pub fn line_count(&self) -> usize {
        self.paragraph.lines.len()
    }
    pub fn height(&self) -> f64 {
        self.paragraph.height
    }
    pub fn width(&self) -> f64 {
        self.paragraph.width
    }
    pub fn push<R: crate::Rasterizer + ?Sized>(
        &self,
        scene: &mut tekes_ui_scene::Scene,
        atlas: &mut tekes_ui_scene::GlyphAtlas,
        raster: &mut R,
        origin: tekes_ui_scene::Point,
        scale: f32,
        color: tekes_ui_tokens::Rgba,
    ) {
        crate::push_paragraph_visible(
            scene,
            atlas,
            raster,
            &self.paragraph,
            origin,
            scale,
            color,
            origin.y + self.visible_y.start..origin.y + self.visible_y.end,
        );
    }
}

/// 一个属性字符串和它的排版器。
#[derive(Debug)]
pub(crate) struct Typeset {
    pub cf_text: CFRetained<CFString>,
    pub attributed: CFRetained<CFMutableAttributedString>,
    pub typesetter: CFRetained<CTTypesetter>,
    pub utf16_len: usize,
}

pub(crate) fn typeset(text: &str, font: &CTFont) -> Typeset {
    let cf_text = CFString::from_str(text);
    let utf16_len = cf_text.length() as usize;
    let attributed = CFMutableAttributedString::new(None, 0).expect("创建属性字符串失败");
    // SAFETY: attributed 与 cf_text 有效；范围在字符串之内；字体属性的值是 CTFont。
    unsafe {
        CFMutableAttributedString::replace_string(
            Some(&attributed),
            CFRange::new(0, 0),
            Some(&cf_text),
        );
        CFMutableAttributedString::set_attribute(
            Some(&attributed),
            CFRange::new(0, utf16_len as isize),
            Some(kCTFontAttributeName),
            Some(font.as_ref()),
        );
    }
    apply_cjk_punctuation_compression(&attributed, text, font);
    // SAFETY: 属性字符串有效。
    let typesetter = unsafe { CTTypesetter::with_attributed_string(&attributed) };
    Typeset {
        cf_text,
        attributed,
        typesetter,
        utf16_len,
    }
}

/// Native foreground attributes split shaping runs before glyph collection,
/// including a foreground boundary inside an optional fi/ffi ligature. These
/// distinct marker colors are never painted: actual ink is resolved from the
/// current Palette by the readonly label adapter after layout.
pub(super) fn apply_label_foregrounds(
    attributed: &CFMutableAttributedString,
    label: &crate::SemanticLabel,
    source: Range<usize>,
) {
    for run in label.runs() {
        let start = run.utf16.start.max(source.start);
        let end = run.utf16.end.min(source.end);
        if start >= end {
            continue;
        }
        let marker = match run.foreground {
            crate::LabelForeground::Inherited => continue,
            crate::LabelForeground::Secondary => 0.25,
            crate::LabelForeground::Positive => 0.5,
            crate::LabelForeground::Negative => 0.75,
        };
        let color = objc2_core_graphics::CGColor::new_generic_rgb(marker, 0., 0., 1.);
        // SAFETY: validated UTF-16/grapheme source ranges, intersected with this
        // exact native substring; CoreText retains the valid CGColor attribute.
        unsafe {
            CFMutableAttributedString::set_attribute(
                Some(attributed),
                CFRange::new((start - source.start) as isize, (end - start) as isize),
                Some(objc2_core_text::kCTForegroundColorAttributeName),
                Some(color.as_ref()),
            );
        }
    }
}

/// 从 `location` 起的下一个字素簇的 UTF-16 长度，至少为 1。
pub(crate) fn grapheme_len_at(text: &CFString, location: usize) -> usize {
    // SAFETY: location 在字符串之内（调用方保证）。
    let r = unsafe { text.range_of_composed_characters_at_index(location as isize) };
    (r.length.max(1)) as usize
}

pub(crate) struct LineMetrics {
    pub ascent: f64,
    pub descent: f64,
    pub leading: f64,
    pub width: f64,
    pub trailing_whitespace: f64,
}

pub(crate) fn base_font_metrics(base: &CTFont) -> (f64, f64, f64, f64) {
    // SAFETY: read-only font metric queries on a valid CTFont.
    unsafe {
        (
            base.ascent(),
            base.descent(),
            base.leading().max(0.0),
            base.size().max(0.0),
        )
    }
}

pub(crate) fn line_metrics(line: &CTLine, base: &CTFont) -> LineMetrics {
    let (mut ascent, mut descent, mut leading) = (0.0_f64, 0.0_f64, 0.0_f64);
    // SAFETY: 三个指针都指向本地变量。
    let width = unsafe { line.typographic_bounds(&mut ascent, &mut descent, &mut leading) };
    // SAFETY: 只读查询。
    let trailing_whitespace = unsafe { line.trailing_whitespace_width() };
    let (base_ascent, base_descent, base_leading, _) = base_font_metrics(base);
    if ascent + descent <= 0.0 {
        ascent = base_ascent;
        descent = base_descent;
        leading = base_leading;
    } else {
        // Keep every line at least as tall as the base font metrics and prevent
        // fallback fonts (e.g. HiraginoSansGB's +0.5em lineGap) from injecting
        // per-line leading spikes above the base font's own leading.
        ascent = ascent.max(base_ascent);
        descent = descent.max(base_descent);
        leading = leading.max(0.0).min(base_leading);
    }
    LineMetrics {
        ascent,
        descent,
        leading,
        width,
        trailing_whitespace,
    }
}

pub(crate) fn line_height(m: &LineMetrics) -> f64 {
    (m.ascent + m.descent + m.leading.max(0.0)).ceil()
}

pub(crate) fn base_line_height(base: &CTFont) -> f64 {
    let (a, d, l, size) = base_font_metrics(base);
    (a + d + l)
        .ceil()
        .max((size * MIN_LINE_HEIGHT_RATIO).ceil())
}

/// Normalize all lines of a shaped paragraph to a uniform line height (at least
/// the base font's minimum floor) and a stable baseline offset so mixed
/// Latin/CJK lines never jump vertically relative to pure-Latin lines.
pub(crate) fn normalize_paragraph_lines(
    lines: &mut [Line],
    base: &CTFont,
    line_spacing: f64,
) -> (f64, f64) {
    let (base_ascent, base_descent, base_leading, _) = base_font_metrics(base);
    let min_height = base_line_height(base);
    let mut uniform_ascent = base_ascent;
    let mut uniform_descent = base_descent;
    let mut uniform_leading = base_leading;
    let mut uniform_height = min_height;
    for line in lines.iter() {
        uniform_ascent = uniform_ascent.max(line.ascent);
        uniform_descent = uniform_descent.max(line.descent);
        uniform_leading = uniform_leading.max(line.leading.max(0.0));
        uniform_height = uniform_height.max(line.height);
    }
    let natural_height = (uniform_ascent + uniform_descent + uniform_leading).ceil();
    uniform_height = uniform_height.max(natural_height);
    let baseline_offset = if uniform_height > natural_height {
        (uniform_height - uniform_ascent - uniform_descent).max(0.0) * 0.5 + uniform_ascent
    } else {
        uniform_ascent
    };
    let mut cursor_y = 0.0_f64;
    let count = lines.len();
    for (idx, line) in lines.iter_mut().enumerate() {
        line.ascent = uniform_ascent;
        line.descent = uniform_descent;
        line.leading = uniform_leading;
        line.height = uniform_height;
        line.top = cursor_y;
        line.baseline_y = cursor_y + baseline_offset;
        cursor_y += uniform_height;
        if idx + 1 < count {
            cursor_y += line_spacing;
        }
    }
    (uniform_height, uniform_height.max(cursor_y))
}

/// 取一行里的全部 CTRun。
pub(super) fn runs_of(line: &CTLine) -> Vec<CFRetained<CTRun>> {
    // SAFETY: glyph_runs 返回元素为 CTRun 的数组。
    let array = unsafe { line.glyph_runs() };
    // SAFETY: 数组元素类型确实是 CTRun。
    let array = unsafe { CFRetained::cast_unchecked::<CFArray<CTRun>>(array) };
    array.iter().collect()
}

/// CTRun 的字体。
fn run_font(run: &CTRun) -> Option<CFRetained<CTFont>> {
    // SAFETY: attributes 返回有效字典；kCTFontAttributeName 对应的值是 CTFont 或缺失。
    unsafe {
        let attrs: CFRetained<CFDictionary> = run.attributes();
        let key = kCTFontAttributeName as *const CFString as *const c_void;
        let value = attrs.value(key);
        NonNull::new(value as *mut CTFont).map(|p| CFRetained::retain(p))
    }
}

fn cf_range(r: &Range<usize>) -> CFRange {
    CFRange::new(r.start as isize, (r.end - r.start) as isize)
}

impl CoreTextShaper {
    pub(super) fn collect_runs(
        &self,
        line: &CTLine,
        base_key: FontKey,
        fonts_used: &mut Vec<FontInfo>,
        total_len: usize,
    ) -> Vec<ShapedRun> {
        let mut out = Vec::new();
        for run in runs_of(line) {
            // SAFETY: 以下全是对有效 run 的只读查询，缓冲区大小与字形数一致。
            let (glyph_count, string_range) =
                unsafe { (run.glyph_count() as usize, run.string_range()) };
            let font_key = match run_font(&run) {
                Some(f) => self.fonts.key_for(&f),
                None => base_key,
            };
            if !fonts_used.iter().any(|f| f.key == font_key)
                && let Some(info) = self.fonts.info(font_key)
            {
                fonts_used.push(info);
            }
            let mut glyphs = vec![0u16; glyph_count];
            let mut positions = vec![CGPoint { x: 0.0, y: 0.0 }; glyph_count];
            let mut indices = vec![0isize; glyph_count];
            if glyph_count > 0 {
                // SAFETY: 缓冲区各有 glyph_count 个元素；CFRange(0, 0) 表示整个 run。
                unsafe {
                    run.glyphs(
                        CFRange::new(0, 0),
                        NonNull::new(glyphs.as_mut_ptr()).unwrap(),
                    );
                    run.positions(
                        CFRange::new(0, 0),
                        NonNull::new(positions.as_mut_ptr()).unwrap(),
                    );
                    run.string_indices(
                        CFRange::new(0, 0),
                        NonNull::new(indices.as_mut_ptr()).unwrap(),
                    );
                }
            }
            let run_start = string_range.location as usize;
            let run_end = (string_range.location + string_range.length) as usize;
            // 簇边界：本 run 里出现过的全部索引，加上 run 的末端。
            let mut boundaries: Vec<usize> = indices.iter().map(|&i| i as usize).collect();
            boundaries.push(run_end.min(total_len));
            boundaries.sort_unstable();
            boundaries.dedup();
            let glyphs = (0..glyph_count)
                .map(|i| {
                    let start = indices[i] as usize;
                    let next = boundaries
                        .get(boundaries.partition_point(|&b| b <= start))
                        .copied()
                        .unwrap_or(start);
                    ShapedGlyph {
                        id: glyphs[i],
                        x: positions[i].x,
                        // CoreText 的 y 向上；段落坐标系 y 向下。
                        y: -positions[i].y,
                        utf16_index: start,
                        cluster_utf16: start..next,
                    }
                })
                .collect();
            out.push(ShapedRun {
                font: font_key,
                utf16: run_start..run_end.min(total_len),
                glyphs,
            });
        }
        out
    }
}

impl Shaper for CoreTextShaper {
    fn shape(&mut self, text: &str, style: &TextStyle, options: &ShapeOptions) -> Paragraph {
        self.shape_with_font(text, self.fonts.create_font(style), options)
    }

    fn shape_tabular(
        &mut self,
        text: &str,
        style: &TextStyle,
        options: &ShapeOptions,
    ) -> Paragraph {
        self.shape_prepared(&self.prepare_tabular(text, style), options)
    }

    fn shape_label(
        &mut self,
        text: &str,
        style: &TextStyle,
        shape: &ShapeOptions,
        options: crate::LabelOptions,
    ) -> crate::LabelLayout {
        self.shape_label_inner(text, style, shape, options, None, false)
    }

    fn shape_semantic_label(
        &mut self,
        label: &crate::SemanticLabel,
        style: &TextStyle,
        shape: &ShapeOptions,
        options: crate::LabelOptions,
    ) -> crate::LabelLayout {
        self.shape_label_inner(label.text(), style, shape, options, Some(label), false)
    }

    fn shape_label_with_typography(
        &mut self,
        text: &str,
        style: &TextStyle,
        shape: &ShapeOptions,
        options: crate::LabelOptions,
        typography: crate::TypographyOptions,
    ) -> crate::LabelLayout {
        CoreTextShaper::shape_label_with_typography(self, text, style, shape, options, typography)
    }
}

impl crate::PreparedShaper for CoreTextShaper {
    type Prepared = PreparedText;

    fn prepare(&self, text: &str, style: &TextStyle) -> Self::Prepared {
        CoreTextShaper::prepare(self, text, style)
    }

    fn shape_prepared(&mut self, prepared: &Self::Prepared, options: &ShapeOptions) -> Paragraph {
        CoreTextShaper::shape_prepared(self, prepared, options)
    }
}

impl CoreTextShaper {
    pub fn prepare(&self, text: &str, style: &TextStyle) -> PreparedText {
        self.prepare_with_font(text, self.fonts.create_font(style))
    }

    /// Prepare `text` using tabular (monospaced) digits for `style`.
    pub fn prepare_tabular(&self, text: &str, style: &TextStyle) -> PreparedText {
        self.prepare_with_font(text, self.fonts.create_tabular_font(style))
    }

    pub(super) fn shape_with_font(
        &mut self,
        text: &str,
        base: CFRetained<CTFont>,
        options: &ShapeOptions,
    ) -> Paragraph {
        self.shape_prepared(&self.prepare_with_font(text, base), options)
    }

    fn prepare_with_font(&self, text: &str, base: CFRetained<CTFont>) -> PreparedText {
        let typeset = typeset(text, &base);
        let mut grapheme_lengths = vec![0; typeset.utf16_len];
        let mut index = 0;
        while index < typeset.utf16_len {
            let length = grapheme_len_at(&typeset.cf_text, index);
            grapheme_lengths[index] = length;
            index += length;
        }
        PreparedText {
            text: text.into(),
            typeset,
            map: Utf16Map::new(text),
            base,
            grapheme_lengths,
            carets: RefCell::new(CaretCache::default()),
        }
    }

    pub(super) fn prepare_semantic_label(
        &self,
        label: &crate::SemanticLabel,
        style: &TextStyle,
        optical_sizing: bool,
    ) -> PreparedText {
        let base = if optical_sizing {
            self.fonts.create_optical_font(style)
        } else {
            self.fonts.create_font(style)
        };
        let mut prepared = self.prepare_with_font(label.text(), base);
        apply_label_foregrounds(
            &prepared.typeset.attributed,
            label,
            0..prepared.typeset.utf16_len,
        );
        // CoreText typesetters snapshot the complete attributed string.
        prepared.typeset.typesetter =
            unsafe { CTTypesetter::with_attributed_string(&prepared.typeset.attributed) };
        prepared
    }

    /// Shape a paragraph with an alternate face on complete UTF-16 spans.
    /// Reject out-of-bounds or split grapheme ranges before entering CoreText.
    pub fn shape_with_inline_font(
        &mut self,
        text: &str,
        base: &TextStyle,
        alternate: &TextStyle,
        spans: &[Range<usize>],
        options: &ShapeOptions,
    ) -> Option<Paragraph> {
        let styled: Vec<_> = spans
            .iter()
            .map(|span| (span.clone(), alternate.clone()))
            .collect();
        self.shape_with_styled_spans(text, base, &styled, options)
    }

    /// Shape a paragraph with per-span `TextStyle` overrides on complete UTF-16 spans.
    /// Reject out-of-bounds or split grapheme ranges before entering CoreText.
    pub fn shape_with_styled_spans(
        &mut self,
        text: &str,
        base: &TextStyle,
        spans: &[(Range<usize>, TextStyle)],
        options: &ShapeOptions,
    ) -> Option<Paragraph> {
        let prepared = &mut self.prepare(text, base);
        let boundary = |i: usize| {
            i == prepared.typeset.utf16_len
                || prepared.grapheme_lengths.get(i).is_some_and(|&len| len > 0)
        };
        if spans
            .iter()
            .any(|(span, _)| span.is_empty() || !boundary(span.start) || !boundary(span.end))
        {
            return None;
        }
        let mut fonts_cache: Vec<(&TextStyle, objc2_core_foundation::CFRetained<CTFont>, bool)> =
            Vec::new();
        for (span, style) in spans {
            let pos = if let Some(pos) = fonts_cache.iter().position(|(s, _, _)| *s == style) {
                pos
            } else {
                let font = self.fonts.create_font(style);
                let mono = font_is_monospace(&font);
                fonts_cache.push((style, font, mono));
                fonts_cache.len() - 1
            };
            let (_, font, is_mono) = &fonts_cache[pos];
            // SAFETY: the checked ranges are inside this attributed string and
            // the alternate CTFont is retained while installing attributes.
            unsafe {
                CFMutableAttributedString::set_attribute(
                    Some(&prepared.typeset.attributed),
                    cf_range(span),
                    Some(kCTFontAttributeName),
                    Some(font.as_ref()),
                );
                if *is_mono {
                    CFMutableAttributedString::remove_attribute(
                        Some(&prepared.typeset.attributed),
                        cf_range(span),
                        Some(kCTKernAttributeName),
                    );
                }
            }
        }
        // SAFETY: the attributed string and its retained fonts are valid.
        prepared.typeset.typesetter =
            unsafe { CTTypesetter::with_attributed_string(&prepared.typeset.attributed) };
        Some(self.shape_prepared(prepared, options))
    }

    /// Recompute line breaks and geometry without replacing the document's
    /// attributed string or typesetter. Font registration stays in this shaper.
    pub fn shape_prepared(&mut self, prepared: &PreparedText, options: &ShapeOptions) -> Paragraph {
        self.layout_prepared(prepared, options, None)
    }

    /// Opt-in read-only layout; viewport coordinates are local paragraph points.
    /// A changed viewport requires a new layout before drawing its new region.
    pub fn shape_prepared_display(
        &mut self,
        prepared: &PreparedText,
        options: &ShapeOptions,
        visible_y: Range<f32>,
    ) -> DisplayParagraph {
        DisplayParagraph {
            paragraph: self.layout_prepared(prepared, options, Some(&visible_y)),
            visible_y,
        }
    }

    fn layout_prepared(
        &mut self,
        prepared: &PreparedText,
        options: &ShapeOptions,
        display_viewport: Option<&Range<f32>>,
    ) -> Paragraph {
        let text = prepared.text.as_str();
        let base = &prepared.base;
        let base_key = self.fonts.key_for(base);
        let ts = &prepared.typeset;
        let map = &prepared.map;
        let n = ts.utf16_len;
        let default_line_height = base_line_height(base);
        let line_spacing = options.line_spacing.max(0.0);
        let width = options.width.map_or(UNBOUNDED_WIDTH, |w| w.max(MIN_WIDTH));

        let mut fonts_used = vec![self.fonts.info(base_key).expect("基础字体已登记")];
        let mut lines: Vec<Line> = Vec::new();
        let mut location = 0usize;
        let mut native_lines = Vec::new();
        while location < n {
            // SAFETY: location < n，排版器有效。
            let suggested = unsafe { ts.typesetter.suggest_line_break(location as isize, width) };
            let mut length = if suggested <= 0 {
                // 有意差异：按字素簇前进，而不是参照实现的 1 个 UTF-16 单元。
                grapheme_len_at(&ts.cf_text, location)
            } else {
                suggested as usize
            };
            length = length.min(n - location);
            let utf16 = location..location + length;
            // SAFETY: 范围在字符串之内。
            let line = unsafe { ts.typesetter.line(cf_range(&utf16)) };
            let m = line_metrics(&line, base);
            let height = line_height(&m);
            let runs = if display_viewport.is_none() {
                self.collect_runs(&line, base_key, &mut fonts_used, n)
            } else {
                Vec::new()
            };
            let (carets, graphemes) = if display_viewport.is_none() {
                let key = (utf16.start, utf16.end);
                let cached = prepared.carets.borrow().entries.get(&key).cloned();
                if let Some(cached) = cached {
                    (cached.carets, cached.graphemes)
                } else {
                    let computed = compute_line_geometry(
                        &line,
                        utf16.clone(),
                        &prepared.grapheme_lengths,
                        &ts.cf_text,
                        m.trailing_whitespace,
                    );
                    prepared.carets.borrow_mut().insert(
                        key,
                        computed.clone(),
                        n.saturating_mul(4).max(64),
                    );
                    (computed.carets, computed.graphemes)
                }
            } else {
                (Vec::new(), Vec::new())
            };
            let has_newline =
                text[map.byte_range(utf16.clone())].ends_with(['\n', '\r', '\u{2028}', '\u{2029}']);
            lines.push(Line {
                has_newline,
                carets,
                graphemes,
                index: lines.len(),
                bytes: map.byte_range(utf16.clone()),
                utf16,
                ascent: m.ascent,
                descent: m.descent,
                leading: m.leading,
                height,
                top: 0.0,
                baseline_y: m.ascent,
                width: m.width,
                width_trimmed: m.width - m.trailing_whitespace,
                runs,
            });
            location += length;
            if display_viewport.is_some() {
                native_lines.push(line);
            }
        }
        if n == 0 || text.ends_with(['\n', '\r', '\u{2028}', '\u{2029}']) {
            let (ascent, descent, leading, _) = base_font_metrics(base);
            lines.push(Line {
                index: lines.len(),
                utf16: n..n,
                bytes: text.len()..text.len(),
                ascent,
                descent,
                leading,
                height: default_line_height,
                top: 0.0,
                baseline_y: ascent,
                width: 0.0,
                width_trimmed: 0.0,
                runs: Vec::new(),
                carets: vec![(n, 0.0)],
                graphemes: Vec::new(),
                has_newline: false,
            });
        }
        let (default_line_height, height) =
            normalize_paragraph_lines(&mut lines, base, line_spacing);
        if let Some(visible) = display_viewport {
            // Same interval and one-line overscan as push_paragraph_visible.
            let start = lines
                .partition_point(|line| ((line.top + line.height) as f32) < visible.start)
                .saturating_sub(1);
            let end = (lines.partition_point(|line| line.top as f32 <= visible.end) + 1)
                .min(native_lines.len());
            for i in start.min(end)..end {
                lines[i].runs = self.collect_runs(&native_lines[i], base_key, &mut fonts_used, n);
            }
        }
        let width = lines.iter().map(|l| l.width).fold(0.0, f64::max);
        Paragraph {
            lines,
            height,
            width,
            default_line_height,
            fonts: fonts_used,
            utf16_len: n,
        }
    }
}

impl FontFallback for CoreTextShaper {
    fn font_runs(&mut self, text: &str, style: &TextStyle) -> Vec<FontRun> {
        let base = self.fonts.create_font(style);
        let base_key = self.fonts.key_for(&base);
        let ts = typeset(text, &base);
        let map = Utf16Map::new(text);
        let n = ts.utf16_len;
        if n == 0 {
            return Vec::new();
        }
        // 整串排成一行（不断行），读每个 run 的字体和字符范围。
        // SAFETY: 范围覆盖整个字符串。
        let line = unsafe { ts.typesetter.line(CFRange::new(0, n as isize)) };
        let mut out: Vec<FontRun> = Vec::new();
        for run in runs_of(&line) {
            // SAFETY: 只读查询。
            let sr = unsafe { run.string_range() };
            let range = sr.location as usize..(sr.location + sr.length) as usize;
            let key = run_font(&run).map_or(base_key, |f| self.fonts.key_for(&f));
            let info = self.fonts.info(key).expect("字体已登记");
            if let Some(last) = out.last_mut()
                && last.font.key == key
                && last.utf16.end == range.start
            {
                last.utf16.end = range.end;
                last.bytes.end = map.byte_of(range.end);
                continue;
            }
            out.push(FontRun {
                bytes: map.byte_range(range.clone()),
                utf16: range,
                font: info,
            });
        }
        // 双向文本的 run 不一定按逻辑顺序排列，按起点排序后再合并相邻同字体段。
        out.sort_by_key(|r| r.utf16.start);
        let mut merged: Vec<FontRun> = Vec::new();
        for r in out {
            if let Some(last) = merged.last_mut()
                && last.font.key == r.font.key
                && last.utf16.end == r.utf16.start
            {
                last.utf16.end = r.utf16.end;
                last.bytes.end = r.bytes.end;
                continue;
            }
            merged.push(r);
        }
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn len_at(text: &str, utf16: usize) -> usize {
        grapheme_len_at(&CFString::from_str(text), utf16)
    }

    #[test]
    fn inline_font_rejects_split_surrogates_and_combining_marks_before_coretext() {
        let mut shaper = CoreTextShaper::new(CoreTextFonts::new());
        let mut shape = |range| {
            shaper.shape_with_inline_font(
                "🦀e\u{301}code",
                &TextStyle::system(14.),
                &TextStyle::named("Menlo", 14.),
                std::slice::from_ref(&range),
                &ShapeOptions::default(),
            )
        };
        assert!(shape(1..4).is_none());
        assert!(shape(2..3).is_none());
        assert!(shape(4..9).is_none());
        let complete = shape(4..8).unwrap();
        assert!(
            complete
                .fonts
                .iter()
                .any(|font| font.post_script_name.starts_with("Menlo"))
        );
    }

    #[test]
    fn display_viewport_preserves_full_geometry_and_visible_unicode_glyphs() {
        let mut shaper = CoreTextShaper::new(CoreTextFonts::new());
        for text in [
            "中文和 English e\u{301} 👨‍👩‍👧‍👦\nالعربية אבג\n".repeat(30),
            String::new(),
        ] {
            let prepared = shaper.prepare(&text, &TextStyle::system(15.));
            for width in [41., 180., 400.] {
                let options = ShapeOptions {
                    width: Some(width),
                    line_spacing: 5.,
                };
                let full = shaper.shape_prepared(&prepared, &options);
                for viewport in [0.0..120.0, 57.0..210.0, 10000.0..10200.0] {
                    let display =
                        shaper.shape_prepared_display(&prepared, &options, viewport.clone());
                    assert_eq!(display.line_count(), full.lines.len());
                    assert_eq!(display.height(), full.height);
                    assert_eq!(display.width(), full.width);
                    let start = full
                        .lines
                        .partition_point(|line| ((line.top + line.height) as f32) < viewport.start)
                        .saturating_sub(1);
                    let end = (full
                        .lines
                        .partition_point(|line| line.top as f32 <= viewport.end)
                        + 1)
                    .min(full.lines.len());
                    for (i, (a, b)) in full.lines.iter().zip(&display.paragraph.lines).enumerate() {
                        assert_eq!(
                            (a.top, a.height, a.width, a.baseline_y),
                            (b.top, b.height, b.width, b.baseline_y)
                        );
                        assert_eq!((&a.utf16, &a.bytes), (&b.utf16, &b.bytes));
                        if (start..end).contains(&i) {
                            assert_eq!(a.runs, b.runs);
                        } else {
                            assert!(b.runs.is_empty());
                        }
                        if !b.utf16.is_empty() {
                            assert!(b.carets.is_empty());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn cached_editable_carets_match_coretext_at_every_boundary_and_stay_bounded() {
        let mut shaper = CoreTextShaper::new(CoreTextFonts::new());
        let text = "office ffi 中文 e\u{301} 😀 👨‍👩‍👧‍👦 👍🏽 العربية עברית\r\n".repeat(12);
        let prepared = shaper.prepare(&text, &TextStyle::system(15.));
        for width in (20..420).step_by(13).chain((20..420).step_by(13).rev()) {
            let options = ShapeOptions {
                width: Some(width as f64),
                line_spacing: 3.,
            };
            let paragraph = shaper.shape_prepared(&prepared, &options);
            let again = shaper.shape_prepared(&prepared, &options);
            assert_eq!(paragraph, again);
            for shaped in &paragraph.lines {
                if shaped.utf16.is_empty() {
                    continue;
                }
                let mut index = shaped.utf16.start;
                while index < shaped.utf16.end {
                    assert!(
                        shaped.carets.iter().any(|(c, _)| *c == index),
                        "missing caret for grapheme start {index}"
                    );
                    let caret = paragraph.caret_rect(index, 1.);
                    assert!(caret.origin.x.is_finite() && caret.origin.y.is_finite());
                    index += grapheme_len_at(&prepared.typeset.cf_text, index);
                }
                assert!(
                    shaped.carets.iter().any(|(c, _)| *c == shaped.utf16.end),
                    "missing caret for line end {}",
                    shaped.utf16.end
                );
                let caret = paragraph.caret_rect(shaped.utf16.end, 1.);
                assert!(caret.origin.x.is_finite() && caret.origin.y.is_finite());

                let mut visual: Vec<(f64, f64)> = shaped
                    .graphemes
                    .iter()
                    .map(|g| {
                        assert!(g.x_start.is_finite() && g.x_end.is_finite());
                        (g.x_start.min(g.x_end), g.x_start.max(g.x_end))
                    })
                    .collect();
                visual.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut covered = 0.0_f64;
                for (lo, hi) in visual {
                    assert!(
                        lo >= -1e-3 && lo <= covered + 1e-2,
                        "grapheme span gap at [{lo}, {hi}] after {covered} on {:?}",
                        shaped.utf16
                    );
                    covered = covered.max(hi);
                }
                assert!(
                    (covered - shaped.width_trimmed).abs() < 1e-2
                        || (covered >= shaped.width_trimmed - 1e-2
                            && covered <= shaped.width + 1e-2),
                    "grapheme span total {covered} vs width_trimmed={} width={}",
                    shaped.width_trimmed,
                    shaped.width
                );
            }
            let cache = prepared.carets.borrow();
            assert!(cache.size <= prepared.typeset.utf16_len * 4);
            assert_eq!(
                cache.size,
                cache
                    .entries
                    .values()
                    .map(|entry| entry.carets.len())
                    .sum::<usize>()
            );
            assert_eq!(cache.order.len(), cache.entries.len());
        }
    }

    #[test]
    fn forced_progress_advances_by_a_whole_grapheme() {
        // 参照实现这里前进 1 个 UTF-16 单元，会切开代理对和组合字符；我们前进整个字素簇。
        assert_eq!(len_at("ab", 0), 1);
        assert_eq!(len_at("😀x", 0), 2);
        assert_eq!(len_at("e\u{301}x", 0), 2);
        assert_eq!(len_at("🇨🇳x", 0), 4);
        assert_eq!(len_at("👨\u{200D}👩\u{200D}👧x", 0), 8);
        assert_eq!(len_at("a😀", 1), 2);
    }

    #[test]
    fn forced_progress_is_at_least_one() {
        // 即使 CoreText 返回 0 长度，也要保证前进。
        assert!(len_at("a", 0) >= 1);
    }
}
