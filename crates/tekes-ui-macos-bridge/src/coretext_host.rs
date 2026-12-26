//! Shared CoreText shaping, glyph-atlas rasterization, and composition text host adapter.

use std::{collections::HashMap, rc::Rc};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlMotionContext, TextSurfaceHost,
    TextSurfaceTextRenderer,
};
use tekes_ui_scene::{GlyphAtlas, Point, Rect, Scene, Size};
use tekes_ui_text::{
    LabelLayout, LabelOptions, Paragraph, SemanticLabel, ShapeOptions, Shaper, TextStyle,
    TypographyOptions,
    coretext::{CoreTextFonts, CoreTextRasterizer, CoreTextShaper, PreparedText},
    push_paragraph, push_paragraph_visible,
};
use tekes_ui_tokens::{Rgba, proposal};

/// Opt-in per-draw CPU observations, reset by [`CoreTextHost::begin_frame`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ParagraphLayoutDiagnostic {
    pub requests: u64,
    pub hits: u64,
    pub misses: u64,
    pub unique_entries: usize,
    pub prepare_count: u64,
    pub prepare_ns: u128,
    pub natural_count: u64,
    pub natural_ns: u128,
    pub bounded_count: u64,
    pub bounded_ns: u128,
}

/// Per-cache CPU hit/miss/entry counters, reset by [`CoreTextHost::begin_frame`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShapeCacheDiagnostic {
    pub requests: u64,
    pub hits: u64,
    pub misses: u64,
    pub unique_entries: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ParagraphLayoutKey {
    text: String,
    role: proposal::TextRole,
    type_scale: u32,
    width: u32,
    tabular: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct TextStyleKey {
    family: tekes_ui_text::FontFamily,
    size: u32,
    weight: u16,
    italic: bool,
}

impl TextStyleKey {
    fn from_style(style: &TextStyle) -> Self {
        Self {
            family: style.family.clone(),
            size: style.size.to_bits(),
            weight: style.weight,
            italic: style.italic,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct StyledRunsKey {
    text: String,
    style: TextStyleKey,
    alternate: TextStyleKey,
    spans: Vec<(usize, usize)>,
    minimum_line_height: u32,
    width: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct StyledSpanRunsKey {
    text: String,
    style: TextStyleKey,
    spans: Vec<(usize, usize, TextStyleKey)>,
    minimum_line_height: u32,
    width: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SystemTextKey {
    text: String,
    size: u32,
    weight: u16,
    width: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct LabelLayoutKey {
    text: String,
    role: proposal::TextRole,
    type_scale: u32,
    width: u32,
    options: LabelOptions,
    typography: TypographyOptions,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SemanticLabelLayoutKey {
    version: tekes_ui_text::LabelSourceVersion,
    text: String,
    runs: Vec<(usize, usize, tekes_ui_text::LabelForeground)>,
    role: proposal::TextRole,
    type_scale: u32,
    width: u32,
    options: LabelOptions,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum SurfaceFont {
    Role(proposal::TextRole, u32),
    Explicit {
        family: tekes_ui_text::FontFamily,
        size: u32,
        weight: u16,
        italic: bool,
        minimum_line_height: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SurfaceLayoutKey {
    text: String,
    font: SurfaceFont,
    width: Option<u32>,
}

const FRAME_CACHE_CAPACITY: usize = 2048;
const LRU_NONE: usize = usize::MAX;

struct LruEntry<K, V> {
    key: Rc<K>,
    value: V,
    prev: usize,
    next: usize,
}

/// Bounded O(1) cross-frame LRU cache keyed by layout/surface parameters.
struct BoundedLruCache<K, V> {
    capacity: usize,
    map: HashMap<Rc<K>, usize>,
    entries: Vec<LruEntry<K, V>>,
    head: usize,
    tail: usize,
}

impl<K: Eq + std::hash::Hash, V> BoundedLruCache<K, V> {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            map: HashMap::new(),
            entries: Vec::new(),
            head: LRU_NONE,
            tail: LRU_NONE,
        }
    }

    fn len(&self) -> usize {
        self.map.len()
    }

    fn clear(&mut self) {
        self.map.clear();
        self.entries.clear();
        self.head = LRU_NONE;
        self.tail = LRU_NONE;
    }

    fn unlink(&mut self, idx: usize) {
        let prev = self.entries[idx].prev;
        let next = self.entries[idx].next;
        if prev != LRU_NONE {
            self.entries[prev].next = next;
        } else {
            self.head = next;
        }
        if next != LRU_NONE {
            self.entries[next].prev = prev;
        } else {
            self.tail = prev;
        }
        self.entries[idx].prev = LRU_NONE;
        self.entries[idx].next = LRU_NONE;
    }

    fn push_front(&mut self, idx: usize) {
        self.entries[idx].prev = LRU_NONE;
        self.entries[idx].next = self.head;
        if self.head != LRU_NONE {
            self.entries[self.head].prev = idx;
        } else {
            self.tail = idx;
        }
        self.head = idx;
    }

    fn get(&mut self, key: &K) -> Option<&V> {
        let idx = *self.map.get(key)?;
        if idx != self.head {
            self.unlink(idx);
            self.push_front(idx);
        }
        Some(&self.entries[idx].value)
    }

    fn insert(&mut self, key: K, value: V) {
        if let Some(&idx) = self.map.get(&key) {
            self.entries[idx].value = value;
            if idx != self.head {
                self.unlink(idx);
                self.push_front(idx);
            }
            return;
        }
        // The index and eviction list share one copy of the text and style runs.
        let key = Rc::new(key);
        if self.entries.len() < self.capacity {
            let idx = self.entries.len();
            self.entries.push(LruEntry {
                key: key.clone(),
                value,
                prev: LRU_NONE,
                next: LRU_NONE,
            });
            self.push_front(idx);
            self.map.insert(key, idx);
        } else {
            let idx = self.tail;
            self.unlink(idx);
            self.map.remove(&self.entries[idx].key);
            self.entries[idx].key = key.clone();
            self.entries[idx].value = value;
            self.push_front(idx);
            self.map.insert(key, idx);
        }
    }
}

/// Resolve the system or monospace [`TextStyle`] for a token [`proposal::TextRole`] at `type_scale`.
pub fn role_style(role: proposal::TextRole, type_scale: f32) -> TextStyle {
    let metrics = role.style();
    let size = metrics.size * type_scale;
    let style = if proposal::text_family(role.id()) == Some("mono") {
        TextStyle::named("Menlo", size)
    } else {
        TextStyle::system(size)
    };
    style.with_weight(metrics.weight)
}

/// Return the widest non-trailing-whitespace line advance in `paragraph`.
pub fn trimmed_advance(paragraph: &Paragraph) -> f32 {
    paragraph
        .lines
        .iter()
        .map(|line| line.width_trimmed)
        .fold(0., f64::max) as f32
}

/// Normalize a shaped paragraph's line tops, heights, and baselines against `role` metrics.
pub fn normalize_role_paragraph(
    paragraph: Paragraph,
    role: proposal::TextRole,
    type_scale: f32,
) -> Paragraph {
    normalize_line_height(paragraph, f64::from(role.style().line_height * type_scale))
}

fn normalize_line_height(mut paragraph: Paragraph, minimum: f64) -> Paragraph {
    let mut top = 0.;
    for line in &mut paragraph.lines {
        let height = minimum.max(line.height);
        line.top = top;
        line.height = height;
        line.baseline_y = top + (height - line.ascent - line.descent) * 0.5 + line.ascent;
        top += height;
    }
    paragraph.height = top.max(minimum);
    paragraph.default_line_height = minimum;
    paragraph
}

/// Shape system UI text at an explicit final logical size and weight.
pub fn shape_system_text_with_weight(
    shaper: &mut CoreTextShaper,
    value: &str,
    final_logical_point_size: f32,
    weight: u16,
    width: Option<f32>,
) -> Option<Rc<Paragraph>> {
    Some(Rc::new(shaper.shape(
        value,
        &TextStyle::system(final_logical_point_size).with_weight(weight),
        &ShapeOptions {
            width: width.map(f64::from),
            line_spacing: 0.,
        },
    )))
}

/// Shape regular-weight system UI text at an explicit final logical size.
pub fn shape_system_text(
    shaper: &mut CoreTextShaper,
    value: &str,
    final_logical_point_size: f32,
    width: Option<f32>,
) -> Option<Rc<Paragraph>> {
    Some(Rc::new(shaper.shape(
        value,
        &TextStyle::system(final_logical_point_size),
        &ShapeOptions {
            width: width.map(f64::from),
            line_spacing: 0.,
        },
    )))
}

/// Shape a plain label at `role` and `type_scale`.
pub fn shape_label(
    shaper: &mut CoreTextShaper,
    value: &str,
    role: proposal::TextRole,
    type_scale: f32,
    width: f32,
    options: LabelOptions,
) -> Option<Rc<LabelLayout>> {
    let metrics = role.style();
    let style = role_style(role, type_scale);
    Some(Rc::new(
        shaper
            .shape_label(
                value,
                &style,
                &ShapeOptions::with_width(f64::from(width)),
                options,
            )
            .with_min_line_height(f64::from(metrics.line_height * type_scale)),
    ))
}

/// Shape a plain label with opt-in [`TypographyOptions`] at `role` and `type_scale`.
pub fn shape_label_with_typography(
    shaper: &mut CoreTextShaper,
    value: &str,
    role: proposal::TextRole,
    type_scale: f32,
    width: f32,
    options: LabelOptions,
    typography: TypographyOptions,
) -> Option<Rc<LabelLayout>> {
    let metrics = role.style();
    let style = role_style(role, type_scale);
    Some(Rc::new(
        shaper
            .shape_label_with_typography(
                value,
                &style,
                &ShapeOptions::with_width(f64::from(width)),
                options,
                typography,
            )
            .with_min_line_height(f64::from(metrics.line_height * type_scale)),
    ))
}

/// Shape a styled [`SemanticLabel`] at `role` and `type_scale`.
pub fn shape_semantic_label(
    shaper: &mut CoreTextShaper,
    value: &SemanticLabel,
    role: proposal::TextRole,
    type_scale: f32,
    width: f32,
    options: LabelOptions,
) -> Option<Rc<LabelLayout>> {
    let metrics = role.style();
    let style = role_style(role, type_scale);
    Some(Rc::new(
        shaper
            .shape_semantic_label(
                value,
                &style,
                &ShapeOptions::with_width(f64::from(width)),
                options,
            )
            .with_min_line_height(f64::from(metrics.line_height * type_scale)),
    ))
}

/// Shape and normalize a role-styled surface paragraph.
pub fn shape_surface(
    shaper: &mut CoreTextShaper,
    value: &str,
    role: proposal::TextRole,
    type_scale: f32,
    width: Option<f32>,
) -> Rc<Paragraph> {
    let style = role_style(role, type_scale);
    let paragraph = shaper.shape(
        value,
        &style,
        &ShapeOptions {
            width: width.map(f64::from),
            line_spacing: 0.,
        },
    );
    Rc::new(normalize_role_paragraph(paragraph, role, type_scale))
}

/// Prepare `text` once for multiple width-bounded reflows under `role` and `type_scale`.
pub fn prepare_role_text(
    shaper: &CoreTextShaper,
    text: &str,
    role: proposal::TextRole,
    type_scale: f32,
) -> PreparedText {
    let style = role_style(role, type_scale);
    shaper.prepare(text, &style)
}

/// Reflow already prepared text to an optional `width` and normalize line metrics for `role`.
pub fn reflow_role_text(
    shaper: &mut CoreTextShaper,
    prepared: &PreparedText,
    role: proposal::TextRole,
    type_scale: f32,
    width: Option<f32>,
) -> Paragraph {
    let paragraph = shaper.shape_prepared(
        prepared,
        &ShapeOptions {
            width: width.map(f64::from),
            line_spacing: 0.,
        },
    );
    normalize_role_paragraph(paragraph, role, type_scale)
}

/// Shared CoreText font registry, shaper, glyph rasterizer, and atlas host implementing
/// [`ButtonTextRenderer`], [`TextSurfaceHost`], and [`TextSurfaceTextRenderer`].
pub struct CoreTextHost {
    pub atlas: GlyphAtlas,
    pub shaper: CoreTextShaper,
    pub raster: CoreTextRasterizer,
    pub scale: f32,
    pub type_scale: f32,
    pub motion_context: Option<ControlMotionContext>,
    pub animation_requested: bool,
    pub services_enabled: bool,
    pub caret_visible: bool,
    pub paragraph_diagnostic: Option<ParagraphLayoutDiagnostic>,
    frame_paragraphs: Option<BoundedLruCache<ParagraphLayoutKey, (Rc<Paragraph>, f32)>>,
    frame_surfaces: Option<BoundedLruCache<SurfaceLayoutKey, Rc<Paragraph>>>,
    frame_labels: BoundedLruCache<LabelLayoutKey, Rc<LabelLayout>>,
    frame_semantic_labels: BoundedLruCache<SemanticLabelLayoutKey, Rc<LabelLayout>>,
    frame_styled_runs: BoundedLruCache<StyledRunsKey, Rc<Paragraph>>,
    frame_styled_span_runs: BoundedLruCache<StyledSpanRunsKey, Rc<Paragraph>>,
    frame_system_texts: BoundedLruCache<SystemTextKey, Rc<Paragraph>>,
    label_diagnostic: ShapeCacheDiagnostic,
    styled_runs_diagnostic: ShapeCacheDiagnostic,
    system_text_diagnostic: ShapeCacheDiagnostic,
}

impl std::fmt::Debug for CoreTextHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreTextHost")
            .field("scale", &self.scale)
            .field("type_scale", &self.type_scale)
            .field("services_enabled", &self.services_enabled)
            .finish_non_exhaustive()
    }
}

impl Default for CoreTextHost {
    fn default() -> Self {
        Self::new()
    }
}

impl CoreTextHost {
    /// Construct a standard production host with `scale = 1.0`, `type_scale = 1.0`, and text
    /// services enabled.
    pub fn new() -> Self {
        let fonts = CoreTextFonts::new();
        Self {
            atlas: GlyphAtlas::default(),
            shaper: CoreTextShaper::new(fonts.clone()),
            raster: CoreTextRasterizer::new(fonts),
            scale: 1.,
            type_scale: 1.,
            motion_context: None,
            animation_requested: false,
            services_enabled: true,
            caret_visible: true,
            paragraph_diagnostic: None,
            frame_paragraphs: None,
            frame_surfaces: None,
            frame_labels: BoundedLruCache::with_capacity(FRAME_CACHE_CAPACITY),
            frame_semantic_labels: BoundedLruCache::with_capacity(FRAME_CACHE_CAPACITY),
            frame_styled_runs: BoundedLruCache::with_capacity(FRAME_CACHE_CAPACITY),
            frame_styled_span_runs: BoundedLruCache::with_capacity(FRAME_CACHE_CAPACITY),
            frame_system_texts: BoundedLruCache::with_capacity(FRAME_CACHE_CAPACITY),
            label_diagnostic: ShapeCacheDiagnostic::default(),
            styled_runs_diagnostic: ShapeCacheDiagnostic::default(),
            system_text_diagnostic: ShapeCacheDiagnostic::default(),
        }
    }

    fn clear_all_caches(&mut self) {
        if let Some(cache) = &mut self.frame_paragraphs {
            cache.clear();
        }
        if let Some(cache) = &mut self.frame_surfaces {
            cache.clear();
        }
        self.frame_labels.clear();
        self.frame_semantic_labels.clear();
        self.frame_styled_runs.clear();
        self.frame_styled_span_runs.clear();
        self.frame_system_texts.clear();
        if let Some(stats) = &mut self.paragraph_diagnostic {
            stats.unique_entries = 0;
        }
        self.label_diagnostic.unique_entries = 0;
        self.styled_runs_diagnostic.unique_entries = 0;
        self.system_text_diagnostic.unique_entries = 0;
    }

    pub fn with_diagnostic(mut self, enabled: bool) -> Self {
        self.paragraph_diagnostic = enabled.then(ParagraphLayoutDiagnostic::default);
        self
    }

    pub fn with_type_scale(mut self, type_scale: f32) -> Self {
        if self.type_scale != type_scale {
            self.type_scale = type_scale;
            self.clear_all_caches();
        }
        self
    }

    pub fn with_backing_scale(mut self, scale: f32) -> Self {
        if self.scale != scale {
            self.scale = scale;
            self.clear_all_caches();
        }
        self
    }

    pub fn with_text_services(mut self, enabled: bool) -> Self {
        self.services_enabled = enabled;
        if enabled && self.motion_context.is_none() {
            self.motion_context = Some(ControlMotionContext {
                now: std::time::Duration::ZERO,
                reduced_motion: true,
            });
        }
        self
    }

    pub fn role_style(&self, role: proposal::TextRole) -> TextStyle {
        role_style(role, self.type_scale)
    }

    /// Shape a plain label with opt-in [`TypographyOptions`] using this host's shaper and type scale.
    pub fn shape_label_with_typography(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
        typography: TypographyOptions,
    ) -> Option<Rc<LabelLayout>> {
        self.cached_label_with_typography(value, role, width, options, typography)
    }

    fn cached_label_with_typography(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
        typography: TypographyOptions,
    ) -> Option<Rc<LabelLayout>> {
        let key = LabelLayoutKey {
            text: value.to_owned(),
            role,
            type_scale: self.type_scale.to_bits(),
            width: width.to_bits(),
            options,
            typography,
        };
        self.label_diagnostic.requests += 1;
        if let Some(layout) = self.frame_labels.get(&key).cloned() {
            self.label_diagnostic.hits += 1;
            self.label_diagnostic.unique_entries =
                self.frame_labels.len() + self.frame_semantic_labels.len();
            return Some(layout);
        }
        self.label_diagnostic.misses += 1;
        let layout = if typography == TypographyOptions::default() {
            shape_label(
                &mut self.shaper,
                value,
                role,
                self.type_scale,
                width,
                options,
            )?
        } else {
            shape_label_with_typography(
                &mut self.shaper,
                value,
                role,
                self.type_scale,
                width,
                options,
                typography,
            )?
        };
        self.frame_labels.insert(key, layout.clone());
        self.label_diagnostic.unique_entries =
            self.frame_labels.len() + self.frame_semantic_labels.len();
        Some(layout)
    }

    fn cached_semantic_label(
        &mut self,
        value: &SemanticLabel,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
    ) -> Option<Rc<LabelLayout>> {
        let key = SemanticLabelLayoutKey {
            version: value.version(),
            text: value.text().to_owned(),
            runs: value
                .runs()
                .iter()
                .map(|r| (r.utf16.start, r.utf16.end, r.foreground))
                .collect(),
            role,
            type_scale: self.type_scale.to_bits(),
            width: width.to_bits(),
            options,
        };
        self.label_diagnostic.requests += 1;
        if let Some(layout) = self.frame_semantic_labels.get(&key).cloned() {
            self.label_diagnostic.hits += 1;
            self.label_diagnostic.unique_entries =
                self.frame_labels.len() + self.frame_semantic_labels.len();
            return Some(layout);
        }
        self.label_diagnostic.misses += 1;
        let layout = shape_semantic_label(
            &mut self.shaper,
            value,
            role,
            self.type_scale,
            width,
            options,
        )?;
        self.frame_semantic_labels.insert(key, layout.clone());
        self.label_diagnostic.unique_entries =
            self.frame_labels.len() + self.frame_semantic_labels.len();
        Some(layout)
    }

    fn cached_system_text(
        &mut self,
        value: &str,
        final_logical_point_size: f32,
        weight: u16,
        width: Option<f32>,
    ) -> Option<Rc<Paragraph>> {
        let key = SystemTextKey {
            text: value.to_owned(),
            size: final_logical_point_size.to_bits(),
            weight,
            width: width.map(f32::to_bits),
        };
        self.system_text_diagnostic.requests += 1;
        if let Some(paragraph) = self.frame_system_texts.get(&key).cloned() {
            self.system_text_diagnostic.hits += 1;
            self.system_text_diagnostic.unique_entries = self.frame_system_texts.len();
            return Some(paragraph);
        }
        self.system_text_diagnostic.misses += 1;
        let paragraph = shape_system_text_with_weight(
            &mut self.shaper,
            value,
            final_logical_point_size,
            weight,
            width,
        )?;
        self.frame_system_texts.insert(key, paragraph.clone());
        self.system_text_diagnostic.unique_entries = self.frame_system_texts.len();
        Some(paragraph)
    }

    pub fn label_cache_diagnostic(&self) -> ShapeCacheDiagnostic {
        self.label_diagnostic
    }

    pub fn styled_runs_cache_diagnostic(&self) -> ShapeCacheDiagnostic {
        self.styled_runs_diagnostic
    }

    pub fn system_text_cache_diagnostic(&self) -> ShapeCacheDiagnostic {
        self.system_text_diagnostic
    }

    /// Shape or retrieve from the active frame cache the CoreText paragraph and trimmed/bounded slot.
    pub fn paragraph_layout(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
    ) -> (Rc<Paragraph>, f32) {
        self.paragraph_layout_with_tabular(value, role, width, false)
    }

    /// Shape or retrieve from the active frame cache with optional tabular digits (`tnum`).
    pub fn paragraph_layout_with_tabular(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
        tabular: bool,
    ) -> (Rc<Paragraph>, f32) {
        let key = self.frame_paragraphs.as_ref().map(|_| ParagraphLayoutKey {
            text: value.to_owned(),
            role,
            type_scale: self.type_scale.to_bits(),
            width: width.to_bits(),
            tabular,
        });
        if let Some(stats) = &mut self.paragraph_diagnostic {
            stats.requests += 1;
        }
        if let Some(layout) = key
            .as_ref()
            .and_then(|key| self.frame_paragraphs.as_mut()?.get(key).cloned())
        {
            if let Some(stats) = &mut self.paragraph_diagnostic {
                stats.hits += 1;
                if let Some(cache) = &self.frame_paragraphs {
                    stats.unique_entries = cache.len();
                }
            }
            return layout;
        }
        if let Some(stats) = &mut self.paragraph_diagnostic {
            stats.misses += 1;
        }
        let style = self.role_style(role);
        let begin = self.paragraph_diagnostic.map(|_| std::time::Instant::now());
        let prepared = if tabular {
            self.shaper.prepare_tabular(value, &style)
        } else {
            self.shaper.prepare(value, &style)
        };
        if let (Some(begin), Some(stats)) = (begin, &mut self.paragraph_diagnostic) {
            stats.prepare_count += 1;
            stats.prepare_ns += begin.elapsed().as_nanos();
        }
        let begin = self.paragraph_diagnostic.map(|_| std::time::Instant::now());
        let natural = self
            .shaper
            .shape_prepared(&prepared, &ShapeOptions::default());
        if let (Some(begin), Some(stats)) = (begin, &mut self.paragraph_diagnostic) {
            stats.natural_count += 1;
            stats.natural_ns += begin.elapsed().as_nanos();
        }
        let intrinsic = trimmed_advance(&natural);
        let (paragraph, slot) = if !width.is_finite() || intrinsic <= width.max(0.) + 1. / 64. {
            (natural, intrinsic)
        } else {
            let slot = width.max(1.);
            let begin = self.paragraph_diagnostic.map(|_| std::time::Instant::now());
            let bounded = self
                .shaper
                .shape_prepared(&prepared, &ShapeOptions::with_width(f64::from(slot)));
            if let (Some(begin), Some(stats)) = (begin, &mut self.paragraph_diagnostic) {
                stats.bounded_count += 1;
                stats.bounded_ns += begin.elapsed().as_nanos();
            }
            (bounded, slot)
        };
        let paragraph = Rc::new(paragraph);
        if let (Some(cache), Some(key)) = (&mut self.frame_paragraphs, key) {
            cache.insert(key, (paragraph.clone(), slot));
            if let Some(stats) = &mut self.paragraph_diagnostic {
                stats.unique_entries = cache.len();
            }
        }
        (paragraph, slot)
    }

    pub fn paragraph_layout_diagnostic(&self) -> Option<ParagraphLayoutDiagnostic> {
        self.paragraph_diagnostic
    }

    pub fn has_frame_paragraphs(&self) -> bool {
        self.frame_paragraphs.is_some()
    }

    pub fn frame_paragraph_count(&self) -> Option<usize> {
        self.frame_paragraphs.as_ref().map(BoundedLruCache::len)
    }

    pub fn begin_frame(&mut self, now: std::time::Duration, reduced_motion: bool) {
        self.motion_context = Some(ControlMotionContext {
            now,
            reduced_motion,
        });
        self.animation_requested = false;
        self.frame_paragraphs
            .get_or_insert_with(|| BoundedLruCache::with_capacity(FRAME_CACHE_CAPACITY));
        self.frame_surfaces
            .get_or_insert_with(|| BoundedLruCache::with_capacity(FRAME_CACHE_CAPACITY));
        if let Some(stats) = &mut self.paragraph_diagnostic {
            *stats = ParagraphLayoutDiagnostic::default();
        }
        self.label_diagnostic = ShapeCacheDiagnostic {
            unique_entries: self.frame_labels.len() + self.frame_semantic_labels.len(),
            ..Default::default()
        };
        self.styled_runs_diagnostic = ShapeCacheDiagnostic {
            unique_entries: self.frame_styled_runs.len(),
            ..Default::default()
        };
        self.system_text_diagnostic = ShapeCacheDiagnostic {
            unique_entries: self.frame_system_texts.len(),
            ..Default::default()
        };
    }

    pub fn set_body_size(&mut self, size: f32) -> bool {
        let scale = size / proposal::TextRole::UiBody.style().size;
        if !scale.is_finite() || scale <= 0. || self.type_scale == scale {
            return false;
        }
        self.type_scale = scale;
        self.clear_all_caches();
        true
    }
}

impl ButtonTextRenderer for CoreTextHost {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        self.services_enabled.then_some(self)
    }
    fn motion_context(&self) -> Option<ControlMotionContext> {
        self.services_enabled
            .then_some(self.motion_context)
            .flatten()
    }
    fn request_animation_frame(&mut self) {
        self.animation_requested = true;
    }
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        role.style().size * self.type_scale
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
        let (paragraph, slot) = self.paragraph_layout(text, role, width);
        Size::new(slot, paragraph.height as f32)
    }
    fn first_line_height(&mut self, text: &str, role: proposal::TextRole, width: f32) -> f32 {
        let (paragraph, _) = self.paragraph_layout(text, role, width);
        paragraph
            .lines
            .first()
            .map_or(paragraph.default_line_height as f32, |line| {
                line.height as f32
            })
    }
    fn backing_scale(&self) -> f32 {
        self.scale
    }
    fn cap_height(&mut self, role: proposal::TextRole) -> Option<f32> {
        let style = self.role_style(role);
        let font = self.shaper.fonts().create_font(&style);
        // SAFETY: `font` is a valid retained `CTFont` created by `CoreTextFonts`.
        let cap = unsafe { font.cap_height() } as f32;
        (cap.is_finite() && cap > 0.0).then_some(cap)
    }
    fn first_baseline(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Option<f32> {
        let (paragraph, _) = self.paragraph_layout(text, role, width);
        paragraph
            .lines
            .first()
            .map(|line| line.baseline_y as f32)
            .filter(|v| v.is_finite())
    }
    fn measure_tabular(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
        let (paragraph, slot) = self.paragraph_layout_with_tabular(text, role, width, true);
        Size::new(slot, paragraph.height as f32)
    }
    fn draw_tabular(
        &mut self,
        scene: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        r: Rect,
        align: ButtonTextAlign,
        color: Rgba,
    ) {
        self.draw_with_tabular(scene, text, role, r, align, color, true);
    }
    fn draw(
        &mut self,
        scene: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        r: Rect,
        align: ButtonTextAlign,
        color: Rgba,
    ) {
        self.draw_with_tabular(scene, text, role, r, align, color, false);
    }
}

impl CoreTextHost {
    #[allow(clippy::too_many_arguments)]
    fn draw_with_tabular(
        &mut self,
        scene: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        r: Rect,
        align: ButtonTextAlign,
        color: Rgba,
        tabular: bool,
    ) {
        let (p, _) = self.paragraph_layout_with_tabular(text, role, r.size.width, tabular);
        let x = if !r.size.width.is_finite() {
            r.min_x()
        } else if align == ButtonTextAlign::Center {
            r.min_x() + (r.size.width - trimmed_advance(&p)) * 0.5
        } else {
            r.min_x()
        };
        let y = if !r.size.height.is_finite() {
            r.min_y()
        } else {
            r.min_y() + (r.size.height - p.height as f32) * 0.5
        };
        let finite_clip = r.size.width.is_finite() && r.size.height.is_finite();
        if finite_clip {
            scene.push_clip(r);
        }
        push_paragraph(
            scene,
            &mut self.atlas,
            &mut self.raster,
            &p,
            Point::new(x.round(), y.round()),
            self.scale,
            color,
        );
        if finite_clip {
            scene.pop_clip();
        }
    }
}

impl TextSurfaceTextRenderer for CoreTextHost {
    fn push_visible(
        &mut self,
        scene: &mut Scene,
        paragraph: &Paragraph,
        origin: Point,
        color: Rgba,
        clip: Rect,
    ) {
        push_paragraph_visible(
            scene,
            &mut self.atlas,
            &mut self.raster,
            paragraph,
            origin,
            self.scale,
            color,
            clip.min_y()..clip.max_y(),
        );
    }
}

impl CoreTextHost {
    fn cached_surface(
        &mut self,
        value: &str,
        width: Option<f32>,
        font: impl FnOnce() -> SurfaceFont,
        shape: impl FnOnce(&mut CoreTextShaper) -> Rc<Paragraph>,
    ) -> Rc<Paragraph> {
        let key = self.frame_surfaces.as_ref().map(|_| SurfaceLayoutKey {
            text: value.to_owned(),
            font: font(),
            width: width.map(f32::to_bits),
        });
        if let Some(paragraph) = key
            .as_ref()
            .and_then(|key| self.frame_surfaces.as_mut()?.get(key).cloned())
        {
            return paragraph;
        }
        let paragraph = shape(&mut self.shaper);
        if let (Some(cache), Some(key)) = (&mut self.frame_surfaces, key) {
            cache.insert(key, paragraph.clone());
        }
        paragraph
    }
}

impl TextSurfaceHost for CoreTextHost {
    /// Use a second face inside the same wrapped paragraph. Ranges are local
    /// UTF-16 grapheme boundaries. Single-face hosts retain base typography.
    fn shape_styled_runs(
        &mut self,
        text: &str,
        style: &tekes_ui_text::TextStyle,
        alternate: &tekes_ui_text::TextStyle,
        spans: &[std::ops::Range<usize>],
        minimum_line_height: f32,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        let key = StyledRunsKey {
            text: text.to_owned(),
            style: TextStyleKey::from_style(style),
            alternate: TextStyleKey::from_style(alternate),
            spans: spans.iter().map(|r| (r.start, r.end)).collect(),
            minimum_line_height: minimum_line_height.to_bits(),
            width: width.map(f32::to_bits),
        };
        self.styled_runs_diagnostic.requests += 1;
        if let Some(paragraph) = self.frame_styled_runs.get(&key).cloned() {
            self.styled_runs_diagnostic.hits += 1;
            self.styled_runs_diagnostic.unique_entries = self.frame_styled_runs.len();
            return Some(paragraph);
        }
        self.styled_runs_diagnostic.misses += 1;
        let paragraph = self.shaper.shape_with_inline_font(
            text,
            style,
            alternate,
            spans,
            &ShapeOptions {
                width: width.map(f64::from),
                line_spacing: 0.,
            },
        )?;
        let paragraph = Rc::new(normalize_line_height(
            paragraph,
            f64::from(minimum_line_height),
        ));
        self.frame_styled_runs.insert(key, paragraph.clone());
        self.styled_runs_diagnostic.unique_entries = self.frame_styled_runs.len();
        Some(paragraph)
    }

    fn shape_styled_span_runs(
        &mut self,
        text: &str,
        style: &tekes_ui_text::TextStyle,
        spans: &[(std::ops::Range<usize>, tekes_ui_text::TextStyle)],
        minimum_line_height: f32,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        let key = StyledSpanRunsKey {
            text: text.to_owned(),
            style: TextStyleKey::from_style(style),
            spans: spans
                .iter()
                .map(|(r, s)| (r.start, r.end, TextStyleKey::from_style(s)))
                .collect(),
            minimum_line_height: minimum_line_height.to_bits(),
            width: width.map(f32::to_bits),
        };
        self.styled_runs_diagnostic.requests += 1;
        if let Some(paragraph) = self.frame_styled_span_runs.get(&key).cloned() {
            self.styled_runs_diagnostic.hits += 1;
            self.styled_runs_diagnostic.unique_entries =
                self.frame_styled_runs.len() + self.frame_styled_span_runs.len();
            return Some(paragraph);
        }
        self.styled_runs_diagnostic.misses += 1;
        let paragraph = self.shaper.shape_with_styled_spans(
            text,
            style,
            spans,
            &ShapeOptions {
                width: width.map(f64::from),
                line_spacing: 0.,
            },
        )?;
        let paragraph = Rc::new(normalize_line_height(
            paragraph,
            f64::from(minimum_line_height),
        ));
        self.frame_styled_span_runs.insert(key, paragraph.clone());
        self.styled_runs_diagnostic.unique_entries =
            self.frame_styled_runs.len() + self.frame_styled_span_runs.len();
        Some(paragraph)
    }

    fn shape_styled_surface(
        &mut self,
        value: &str,
        style: &TextStyle,
        minimum_line_height: f32,
        width: Option<f32>,
    ) -> Option<Rc<Paragraph>> {
        Some(self.cached_surface(
            value,
            width,
            || SurfaceFont::Explicit {
                family: style.family.clone(),
                size: style.size.to_bits(),
                weight: style.weight,
                italic: style.italic,
                minimum_line_height: minimum_line_height.to_bits(),
            },
            |shaper| {
                let paragraph = shaper.shape(
                    value,
                    style,
                    &ShapeOptions {
                        width: width.map(f64::from),
                        line_spacing: 0.,
                    },
                );
                Rc::new(normalize_line_height(
                    paragraph,
                    f64::from(minimum_line_height),
                ))
            },
        ))
    }
    fn shape_system_text_with_weight(
        &mut self,
        value: &str,
        final_logical_point_size: f32,
        weight: u16,
        width: Option<f32>,
    ) -> Option<Rc<Paragraph>> {
        self.cached_system_text(value, final_logical_point_size, weight, width)
    }
    fn shape_system_text(
        &mut self,
        value: &str,
        final_logical_point_size: f32,
        width: Option<f32>,
    ) -> Option<Rc<Paragraph>> {
        self.cached_system_text(value, final_logical_point_size, 400, width)
    }
    fn shape_label(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
    ) -> Option<Rc<LabelLayout>> {
        self.cached_label_with_typography(value, role, width, options, TypographyOptions::default())
    }
    fn shape_label_with_typography(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
        typography: TypographyOptions,
    ) -> Option<Rc<LabelLayout>> {
        self.cached_label_with_typography(value, role, width, options, typography)
    }
    fn shape_semantic_label(
        &mut self,
        value: &SemanticLabel,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
    ) -> Option<Rc<LabelLayout>> {
        self.cached_semantic_label(value, role, width, options)
    }
    fn type_scale(&self) -> f32 {
        self.type_scale
    }
    fn caret_visible(&self) -> bool {
        self.caret_visible
    }
    fn shape_surface(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> Rc<Paragraph> {
        let scale = self.type_scale;
        self.cached_surface(
            value,
            width,
            || SurfaceFont::Role(role, scale.to_bits()),
            |shaper| shape_surface(shaper, value, role, scale, width),
        )
    }
}

#[cfg(test)]
mod perf_cache_tests {
    use super::*;
    use tekes_ui_text::{LabelForeground, LabelForegroundRun, LabelOverflow, LabelSourceVersion};

    #[test]
    fn label_system_and_styled_runs_caches_hit_across_frames_and_invalidate_on_scale() {
        let mut host = CoreTextHost::new();
        host.begin_frame(std::time::Duration::ZERO, true);

        let opts = LabelOptions::single_line(LabelOverflow::TailEllipsis);
        let typo = TypographyOptions::default().with_widow_suppression(true);
        let semantic = SemanticLabel::new(
            LabelSourceVersion {
                source: 7,
                revision: 1,
            },
            "Status ready",
            vec![LabelForegroundRun {
                utf16: 0..6,
                foreground: LabelForeground::Positive,
            }],
        )
        .unwrap();
        let base_style = TextStyle::system(13.0);
        let mono_style = TextStyle::named("Menlo", 12.0);
        let span = 5..9;
        let spans = std::slice::from_ref(&span);

        // First frame: all 6 entry points miss once and populate bounded cross-frame caches.
        let l1 = TextSurfaceHost::shape_label(
            &mut host,
            "Hello",
            proposal::TextRole::UiBody,
            120.,
            opts,
        )
        .unwrap();
        let l2 = TextSurfaceHost::shape_label_with_typography(
            &mut host,
            "Hello world",
            proposal::TextRole::UiBody,
            120.,
            opts,
            typo,
        )
        .unwrap();
        let l3 = TextSurfaceHost::shape_semantic_label(
            &mut host,
            &semantic,
            proposal::TextRole::UiBody,
            120.,
            opts,
        )
        .unwrap();
        let s1 = TextSurfaceHost::shape_system_text(&mut host, "Badge", 12.0, Some(80.)).unwrap();
        let s2 = TextSurfaceHost::shape_system_text_with_weight(
            &mut host,
            "Badge",
            12.0,
            600,
            Some(80.),
        )
        .unwrap();
        let r1 = TextSurfaceHost::shape_styled_runs(
            &mut host,
            "Call foo() now",
            &base_style,
            &mono_style,
            spans,
            18.0,
            Some(200.),
        )
        .unwrap();

        assert_eq!(host.label_cache_diagnostic().misses, 3);
        assert_eq!(host.system_text_cache_diagnostic().misses, 2);
        assert_eq!(host.styled_runs_cache_diagnostic().misses, 1);

        // Next frame: begin_frame resets per-frame stats while preserving cross-frame caches.
        host.begin_frame(std::time::Duration::from_millis(16), true);
        let l1_again = TextSurfaceHost::shape_label(
            &mut host,
            "Hello",
            proposal::TextRole::UiBody,
            120.,
            opts,
        )
        .unwrap();
        let l2_again = TextSurfaceHost::shape_label_with_typography(
            &mut host,
            "Hello world",
            proposal::TextRole::UiBody,
            120.,
            opts,
            typo,
        )
        .unwrap();
        let l3_again = TextSurfaceHost::shape_semantic_label(
            &mut host,
            &semantic,
            proposal::TextRole::UiBody,
            120.,
            opts,
        )
        .unwrap();
        let s1_again =
            TextSurfaceHost::shape_system_text(&mut host, "Badge", 12.0, Some(80.)).unwrap();
        let s2_again = TextSurfaceHost::shape_system_text_with_weight(
            &mut host,
            "Badge",
            12.0,
            600,
            Some(80.),
        )
        .unwrap();
        let r1_again = TextSurfaceHost::shape_styled_runs(
            &mut host,
            "Call foo() now",
            &base_style,
            &mono_style,
            spans,
            18.0,
            Some(200.),
        )
        .unwrap();

        assert!(Rc::ptr_eq(&l1, &l1_again));
        assert!(Rc::ptr_eq(&l2, &l2_again));
        assert!(Rc::ptr_eq(&l3, &l3_again));
        assert!(Rc::ptr_eq(&s1, &s1_again));
        assert!(Rc::ptr_eq(&s2, &s2_again));
        assert!(Rc::ptr_eq(&r1, &r1_again));
        assert_eq!(host.label_cache_diagnostic().misses, 0);
        assert_eq!(host.label_cache_diagnostic().hits, 3);
        assert_eq!(host.system_text_cache_diagnostic().misses, 0);
        assert_eq!(host.system_text_cache_diagnostic().hits, 2);
        assert_eq!(host.styled_runs_cache_diagnostic().misses, 0);
        assert_eq!(host.styled_runs_cache_diagnostic().hits, 1);

        // Font size / type scale change invalidates all cross-frame caches.
        let base_size = proposal::TextRole::UiBody.style().size;
        assert!(host.set_body_size(base_size + 4.0));
        assert_eq!(host.label_cache_diagnostic().unique_entries, 0);
        assert_eq!(host.system_text_cache_diagnostic().unique_entries, 0);
        assert_eq!(host.styled_runs_cache_diagnostic().unique_entries, 0);

        host.begin_frame(std::time::Duration::from_millis(32), true);
        let l1_scaled = TextSurfaceHost::shape_label(
            &mut host,
            "Hello",
            proposal::TextRole::UiBody,
            120.,
            opts,
        )
        .unwrap();
        assert!(!Rc::ptr_eq(&l1, &l1_scaled));
        assert!(l1_scaled.width() > l1.width());
        assert_eq!(host.label_cache_diagnostic().misses, 1);

        // Backing scale change also invalidates caches cleanly.
        let mut host_2x = host.with_backing_scale(2.0);
        assert_eq!(host_2x.label_cache_diagnostic().unique_entries, 0);
        host_2x.begin_frame(std::time::Duration::from_millis(48), true);
        let _ = TextSurfaceHost::shape_label(
            &mut host_2x,
            "Hello",
            proposal::TextRole::UiBody,
            120.,
            opts,
        )
        .unwrap();
        assert_eq!(host_2x.label_cache_diagnostic().misses, 1);
    }

    #[test]
    fn label_lru_cache_is_bounded_and_evicts_least_recently_used() {
        let mut host = CoreTextHost::new();
        let opts = LabelOptions::single_line(LabelOverflow::Clip);
        for i in 0..(FRAME_CACHE_CAPACITY + 32) {
            let text = format!("item-{i}");
            let _ = TextSurfaceHost::shape_label(
                &mut host,
                &text,
                proposal::TextRole::UiBody,
                120.,
                opts,
            )
            .unwrap();
        }
        assert_eq!(
            host.label_cache_diagnostic().unique_entries,
            FRAME_CACHE_CAPACITY
        );

        // Entry 0 was evicted; the newest entry is still cached.
        host.begin_frame(std::time::Duration::ZERO, true);
        let _ = TextSurfaceHost::shape_label(
            &mut host,
            "item-0",
            proposal::TextRole::UiBody,
            120.,
            opts,
        )
        .unwrap();
        assert_eq!(host.label_cache_diagnostic().misses, 1);
        let newest = format!("item-{}", FRAME_CACHE_CAPACITY + 31);
        let _ = TextSurfaceHost::shape_label(
            &mut host,
            &newest,
            proposal::TextRole::UiBody,
            120.,
            opts,
        )
        .unwrap();
        assert_eq!(host.label_cache_diagnostic().hits, 1);
    }
}
