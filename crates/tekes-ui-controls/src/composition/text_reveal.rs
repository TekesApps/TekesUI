//! Opt-in, layout-neutral arrival-based text reveal state and glyph-cluster painter.
//!
//! Consumers attach a cloneable [`TextRevealState`] to `RichContent`, `TextContent`,
//! or `TextFieldContent`. Cloning shares the exact same animation state so rebuilding
//! a component across streaming revisions keeps already-timed batches intact without
//! any global static registry.
use std::{
    ops::Range,
    sync::{Arc, Mutex},
    time::Duration,
};
use tekes_ui_motion::typing::{ArrivalRevealConfig, ArrivalSpan, ArrivalTimeline};
use tekes_ui_scene::{Point, Rect, Scene};
use tekes_ui_text::{Line, Paragraph, ShapedRun};
use tekes_ui_tokens::Rgba;
use unicode_segmentation::UnicodeSegmentation;

use super::RichDocument;
use crate::{ControlMotionContext, TextSurfaceTextRenderer};

#[derive(Debug, Default)]
struct TextRevealInner {
    last_text: String,
    last_source: Option<String>,
    last_utf16_len: usize,
    timeline: ArrivalTimeline,
    last_clock: Option<Duration>,
}

/// Shared per-body state for declarative arrival-based text reveal.
///
/// `Default` starts with an empty baseline so the first non-empty arrival animates.
/// For restored history or remounted content, call [`TextRevealState::set_baseline`]
/// with the rendered display text (for Markdown, pass `document.text()`).
///
/// `Clone` shares the underlying state via `Arc<Mutex<_>>` so consumers that rebuild
/// components per batch keep existing reveal timers running without a global map.
#[derive(Clone, Debug, Default)]
pub struct TextRevealState {
    inner: Arc<Mutex<TextRevealInner>>,
}

impl TextRevealState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct state initialized with already-settled display text.
    pub fn with_baseline(display_text: &str) -> Self {
        let state = Self::new();
        state.set_baseline(display_text);
        state
    }

    /// Centralized timing and opacity configuration shared with `tekes-ui-motion`.
    pub fn config() -> ArrivalRevealConfig {
        ArrivalRevealConfig::default()
    }

    /// Mark existing display text as immediately settled (100% opaque, no animation).
    /// For `RichContent`, pass `document.text()`.
    pub fn set_baseline(&self, display_text: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_text.clear();
        guard.last_text.push_str(display_text);
        guard.last_source = None;
        guard.last_utf16_len = display_text.encode_utf16().count();
        guard.timeline.clear();
        guard.last_clock = None;
    }

    /// Reset to an empty baseline so subsequent arrivals animate again.
    pub fn reset(&self) {
        self.set_baseline("");
    }

    /// Whether any arrival span is currently active and still fading.
    pub fn is_animating(&self) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.timeline.is_active()
    }

    /// Number of currently active reveal spans (bounded by `MAX_ACTIVE_ARRIVAL_SPANS`).
    pub fn active_span_count(&self) -> usize {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.timeline.spans().len()
    }

    pub(crate) fn sync_and_sample(
        &self,
        display_text: &str,
        motion: Option<ControlMotionContext>,
        animation_frames_allowed: bool,
    ) -> RevealFrame {
        self.sync_impl(display_text, None, motion, animation_frames_allowed)
    }

    pub(crate) fn sync_rich_and_sample(
        &self,
        document: &RichDocument,
        motion: Option<ControlMotionContext>,
        animation_frames_allowed: bool,
    ) -> RevealFrame {
        self.sync_impl(
            document.text(),
            Some(document),
            motion,
            animation_frames_allowed,
        )
    }

    fn sync_impl(
        &self,
        display_text: &str,
        document: Option<&RichDocument>,
        motion: Option<ControlMotionContext>,
        animation_frames_allowed: bool,
    ) -> RevealFrame {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let set_source =
            |guard: &mut TextRevealInner, document: Option<&RichDocument>| match document {
                Some(doc) => {
                    let source = doc.source();
                    if let Some(existing) = guard.last_source.as_mut() {
                        if existing.as_str() != source {
                            if let Some(appended) = source.strip_prefix(existing.as_str()) {
                                existing.push_str(appended);
                            } else {
                                existing.clear();
                                existing.push_str(source);
                            }
                        }
                    } else {
                        guard.last_source = Some(source.to_owned());
                    }
                }
                None => {
                    guard.last_source = None;
                }
            };
        let Some(ctx) = motion else {
            if guard.last_text != display_text {
                guard.last_text.clear();
                guard.last_text.push_str(display_text);
                guard.last_utf16_len = display_text.encode_utf16().count();
            }
            set_source(&mut guard, document);
            guard.timeline.settle();
            return RevealFrame::settled();
        };
        let now = guard.last_clock.map_or(ctx.now, |prev| prev.max(ctx.now));
        guard.last_clock = Some(now);
        if !animation_frames_allowed {
            if guard.last_text != display_text {
                guard.last_text.clear();
                guard.last_text.push_str(display_text);
                guard.last_utf16_len = display_text.encode_utf16().count();
            }
            set_source(&mut guard, document);
            guard.timeline.settle();
            return RevealFrame::settled();
        }
        if display_text == guard.last_text {
            set_source(&mut guard, document);
            let _ = guard.timeline.advance(now, ctx.reduced_motion);
        } else if let Some(appended) = display_text.strip_prefix(guard.last_text.as_str()) {
            let start_utf16 = guard.last_utf16_len;
            let added_utf16 = appended.encode_utf16().count();
            let end_utf16 = start_utf16 + added_utf16;
            guard.last_text.push_str(appended);
            guard.last_utf16_len = end_utf16;
            set_source(&mut guard, document);
            if !appended.trim().is_empty() && start_utf16 < end_utf16 {
                let units = appended.graphemes(true).count().max(1);
                let _ = guard.timeline.record_arrival_units(
                    start_utf16..end_utf16,
                    units,
                    now,
                    ctx.reduced_motion,
                );
            } else {
                let _ = guard.timeline.advance(now, ctx.reduced_motion);
            }
        } else {
            // Non-append revision (replacement, deletion, middle edit, or Markdown
            // delimiter collapse): preserve any still-fading ranges within the
            // unchanged grapheme prefix, and never replay rewritten text.
            // If a styled RichDocument purely appended source bytes (e.g. closing
            // `**bold` and appending ` next` in the same batch), fade only the
            // genuinely newly introduced visible display range.
            let mapped_append = document.and_then(|doc| {
                let prev_source = guard.last_source.as_deref()?;
                doc.appended_display_range(prev_source)
            });
            let common_utf16 = common_grapheme_prefix_utf16(&guard.last_text, display_text);
            guard.timeline.truncate_to(common_utf16);
            if let Some(range) = mapped_append
                && slice_has_non_whitespace_utf16(display_text, &range)
            {
                let units = count_graphemes_utf16(display_text, &range).max(1);
                let _ = guard
                    .timeline
                    .record_arrival_units(range, units, now, ctx.reduced_motion);
            } else {
                let _ = guard.timeline.advance(now, ctx.reduced_motion);
            }
            guard.last_text.clear();
            guard.last_text.push_str(display_text);
            guard.last_utf16_len = display_text.encode_utf16().count();
            set_source(&mut guard, document);
        }
        if !guard.timeline.is_active() {
            return RevealFrame::settled();
        }
        let spans: Vec<ArrivalSpan> = guard
            .timeline
            .spans()
            .iter()
            .filter(|span| !span.is_complete(now) && !span.range.is_empty())
            .cloned()
            .collect();
        if spans.is_empty() {
            return RevealFrame::settled();
        }
        RevealFrame { now, spans }
    }
}

fn slice_has_non_whitespace_utf16(text: &str, range: &Range<usize>) -> bool {
    let mut offset = 0usize;
    for ch in text.chars() {
        let end = offset + ch.len_utf16();
        if end > range.start && offset < range.end && !ch.is_whitespace() {
            return true;
        }
        offset = end;
        if offset >= range.end {
            break;
        }
    }
    false
}

fn count_graphemes_utf16(text: &str, range: &Range<usize>) -> usize {
    let mut offset = 0usize;
    let mut count = 0usize;
    for g in text.graphemes(true) {
        let end = offset + g.encode_utf16().count();
        if end > range.start && offset < range.end {
            count += 1;
        }
        offset = end;
        if offset >= range.end {
            break;
        }
    }
    count
}

fn common_grapheme_prefix_utf16(a: &str, b: &str) -> usize {
    let mut utf16 = 0usize;
    for (ga, gb) in a.graphemes(true).zip(b.graphemes(true)) {
        if ga != gb {
            break;
        }
        utf16 += ga.encode_utf16().count();
    }
    utf16
}

const MAX_ACTIVE_ALPHA_BUCKETS: usize = 32;

/// Lock-free snapshot of active reveal spans for one paint pass.
#[derive(Clone, Debug, Default)]
pub(crate) struct RevealFrame {
    now: Duration,
    spans: Vec<ArrivalSpan>,
}

impl RevealFrame {
    pub(crate) fn settled() -> Self {
        Self {
            now: Duration::ZERO,
            spans: Vec::new(),
        }
    }

    pub(crate) fn is_settled(&self) -> bool {
        self.spans.is_empty()
    }

    pub(crate) fn needs_frame(&self) -> bool {
        !self.spans.is_empty()
    }

    pub(crate) fn first_active_utf16(&self) -> Option<usize> {
        self.spans.first().map(|span| span.range.start)
    }

    fn alpha_for_utf16(&self, utf16: usize) -> f32 {
        let idx = self.spans.partition_point(|span| span.range.end <= utf16);
        self.spans
            .get(idx)
            .filter(|span| span.range.contains(&utf16))
            .map_or(1.0, |span| span.opacity_at_index(utf16, self.now))
    }

    /// Opacity multiplier for a decoration spanning `range`.
    /// Tracks the newest overlapping active display unit so decorations never
    /// jump to full opacity ahead of their covered text, or `1.0` when settled.
    pub(crate) fn opacity_for_range(&self, range: &Range<usize>) -> f32 {
        if self.spans.is_empty() || range.is_empty() {
            return 1.0;
        }
        let mut alpha = 1.0_f32;
        for span in &self.spans {
            let overlap_start = span.range.start.max(range.start);
            let overlap_end = span.range.end.min(range.end);
            if overlap_start < overlap_end {
                alpha = alpha.min(span.opacity_at_index(overlap_end - 1, self.now));
            }
        }
        alpha.clamp(0.0, 1.0)
    }

    /// Fallback scalar alpha for legacy label-only hosts without `TextSurfaceHost`.
    pub(crate) fn fallback_alpha(&self) -> f32 {
        self.spans
            .last()
            .map_or(1.0, |span| span.opacity_at_fraction(0.5, self.now))
    }
}

fn build_alpha_palette(
    visible: &[Line],
    first_active: usize,
    reveal: &RevealFrame,
) -> (Vec<f32>, Option<(f32, f32)>) {
    let mut active_alphas: Vec<f32> = Vec::new();
    let mut overflow = false;
    let mut min_alpha = 1.0_f32;
    let mut max_alpha = 0.0_f32;
    for line in visible {
        if line.utf16.end <= first_active
            && line.runs.iter().all(|run| {
                run.glyphs.iter().all(|g| {
                    let key = if g.cluster_utf16.is_empty() {
                        g.utf16_index
                    } else {
                        g.cluster_utf16.start
                    };
                    key < first_active
                })
            })
        {
            continue;
        }
        for run in &line.runs {
            for glyph in &run.glyphs {
                let cluster_key = if glyph.cluster_utf16.is_empty() {
                    glyph.utf16_index
                } else {
                    glyph.cluster_utf16.start
                };
                if cluster_key < first_active {
                    continue;
                }
                let alpha = reveal.alpha_for_utf16(cluster_key);
                if alpha >= 1.0 - 1e-6 {
                    continue;
                }
                min_alpha = min_alpha.min(alpha);
                max_alpha = max_alpha.max(alpha);
                if !overflow
                    && !active_alphas
                        .iter()
                        .any(|existing| (*existing - alpha).abs() < 1e-6)
                {
                    if active_alphas.len() < MAX_ACTIVE_ALPHA_BUCKETS {
                        active_alphas.push(alpha);
                    } else {
                        overflow = true;
                    }
                }
            }
        }
    }
    if overflow && max_alpha > min_alpha {
        let span = max_alpha - min_alpha;
        let last = (MAX_ACTIVE_ALPHA_BUCKETS - 1) as f32;
        active_alphas.clear();
        for i in 0..MAX_ACTIVE_ALPHA_BUCKETS {
            active_alphas.push(min_alpha + span * (i as f32 / last));
        }
        (active_alphas, Some((min_alpha, max_alpha)))
    } else {
        (active_alphas, None)
    }
}

fn bucket_for_alpha(alpha: f32, active_alphas: &[f32], quantized: Option<(f32, f32)>) -> usize {
    if alpha >= 1.0 - 1e-6 || active_alphas.is_empty() {
        return 0;
    }
    if let Some((min_alpha, max_alpha)) = quantized
        && max_alpha > min_alpha
    {
        let t = ((alpha - min_alpha) / (max_alpha - min_alpha)).clamp(0.0, 1.0);
        let idx = (t * (active_alphas.len() - 1) as f32).round() as usize;
        return 1 + idx.min(active_alphas.len() - 1);
    }
    if let Some(pos) = active_alphas
        .iter()
        .position(|existing| (*existing - alpha).abs() < 1e-6)
    {
        return 1 + pos;
    }
    0
}

/// Push `paragraph` through `host`, splitting only visible glyphs that intersect
/// active arrival spans so positions stay bit-identical to the settled layout.
pub(crate) fn push_paragraph_revealed(
    host: &mut dyn TextSurfaceTextRenderer,
    scene: &mut Scene,
    paragraph: &Paragraph,
    origin: Point,
    color: Rgba,
    clip: Rect,
    reveal: &RevealFrame,
) {
    let Some(first_active) = reveal.first_active_utf16() else {
        host.push_visible(scene, paragraph, origin, color, clip);
        return;
    };
    if paragraph.lines.is_empty()
        || clip.min_y().is_nan()
        || clip.max_y().is_nan()
        || clip.min_y() > clip.max_y()
        || !origin.x.is_finite()
        || !origin.y.is_finite()
    {
        return;
    }
    let start = paragraph
        .lines
        .partition_point(|line| origin.y + ((line.top + line.height) as f32) < clip.min_y());
    let end = paragraph
        .lines
        .partition_point(|line| origin.y + line.top as f32 <= clip.max_y());
    let end = (end + 1).min(paragraph.lines.len());
    let start = start.saturating_sub(1).min(end);
    let visible = &paragraph.lines[start..end];
    if visible.is_empty() {
        return;
    }
    if visible.iter().all(|line| {
        line.utf16.end <= first_active
            && line.runs.iter().all(|run| {
                run.glyphs.iter().all(|g| {
                    let key = if g.cluster_utf16.is_empty() {
                        g.utf16_index
                    } else {
                        g.cluster_utf16.start
                    };
                    key < first_active
                })
            })
    }) {
        host.push_visible(scene, paragraph, origin, color, clip);
        return;
    }

    let (active_alphas, quantized) = build_alpha_palette(visible, first_active, reveal);
    if active_alphas.is_empty() {
        host.push_visible(scene, paragraph, origin, color, clip);
        return;
    }

    let bucket_count = 1 + active_alphas.len();
    let mut buckets: Vec<Vec<Line>> = vec![Vec::new(); bucket_count];
    let mut scratch: Vec<Vec<tekes_ui_text::ShapedGlyph>> = vec![Vec::new(); bucket_count];
    let mut per_bucket_runs: Vec<Vec<ShapedRun>> = vec![Vec::new(); bucket_count];

    for line in visible {
        if line.utf16.end <= first_active
            && line.runs.iter().all(|run| {
                run.glyphs.iter().all(|g| {
                    let key = if g.cluster_utf16.is_empty() {
                        g.utf16_index
                    } else {
                        g.cluster_utf16.start
                    };
                    key < first_active
                })
            })
        {
            buckets[0].push(paint_only_line(line, line.runs.clone()));
            continue;
        }
        for runs in &mut per_bucket_runs {
            runs.clear();
        }
        for run in &line.runs {
            for glyphs in &mut scratch {
                glyphs.clear();
            }
            for glyph in &run.glyphs {
                let cluster_key = if glyph.cluster_utf16.is_empty() {
                    glyph.utf16_index
                } else {
                    glyph.cluster_utf16.start
                };
                let bucket = if cluster_key < first_active {
                    0
                } else {
                    let alpha = reveal.alpha_for_utf16(cluster_key);
                    bucket_for_alpha(alpha, &active_alphas, quantized)
                };
                scratch[bucket].push(glyph.clone());
            }
            for (bucket, glyphs) in scratch.iter_mut().enumerate() {
                if !glyphs.is_empty() {
                    per_bucket_runs[bucket].push(ShapedRun {
                        font: run.font,
                        utf16: run.utf16.clone(),
                        glyphs: std::mem::take(glyphs),
                    });
                }
            }
        }
        for (bucket, runs) in per_bucket_runs.iter_mut().enumerate() {
            if !runs.is_empty() {
                buckets[bucket].push(paint_only_line(line, std::mem::take(runs)));
            }
        }
    }

    for (bucket, lines) in buckets.into_iter().enumerate() {
        if lines.is_empty() {
            continue;
        }
        let bucket_color = if bucket == 0 {
            color
        } else {
            let alpha = active_alphas[bucket - 1];
            color.with_alpha((color.a * alpha).clamp(0.0, 1.0))
        };
        let batch = Paragraph {
            lines,
            height: paragraph.height,
            width: paragraph.width,
            default_line_height: paragraph.default_line_height,
            fonts: paragraph.fonts.clone(),
            utf16_len: paragraph.utf16_len,
        };
        host.push_visible(scene, &batch, origin, bucket_color, clip);
    }
}

fn paint_only_line(line: &Line, runs: Vec<ShapedRun>) -> Line {
    Line {
        index: line.index,
        utf16: line.utf16.clone(),
        bytes: line.bytes.clone(),
        ascent: line.ascent,
        descent: line.descent,
        leading: line.leading,
        height: line.height,
        top: line.top,
        baseline_y: line.baseline_y,
        width: line.width,
        width_trimmed: line.width_trimmed,
        runs,
        carets: Vec::new(),
        graphemes: Vec::new(),
        has_newline: line.has_newline,
    }
}

/// Lightweight `TextSurfaceTextRenderer` wrapper applying active arrival opacities.
pub(crate) struct RevealSurfaceRenderer<'a> {
    host: &'a mut dyn TextSurfaceTextRenderer,
    reveal: &'a RevealFrame,
}

impl<'a> RevealSurfaceRenderer<'a> {
    pub(crate) fn new(host: &'a mut dyn TextSurfaceTextRenderer, reveal: &'a RevealFrame) -> Self {
        Self { host, reveal }
    }
}

impl TextSurfaceTextRenderer for RevealSurfaceRenderer<'_> {
    fn push_visible(
        &mut self,
        scene: &mut Scene,
        paragraph: &Paragraph,
        origin: Point,
        color: Rgba,
        clip: Rect,
    ) {
        push_paragraph_revealed(
            self.host,
            scene,
            paragraph,
            origin,
            color,
            clip,
            self.reveal,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tekes_ui_scene::FontKey;
    use tekes_ui_text::ShapedGlyph;

    fn assert_send_sync<T: Send + Sync + Clone + Default + std::fmt::Debug>() {}

    fn motion(ms: u64, reduced_motion: bool) -> Option<ControlMotionContext> {
        Some(ControlMotionContext {
            now: Duration::from_millis(ms),
            reduced_motion,
        })
    }

    type CapturedGlyph = (usize, u16, f64, f64);

    #[derive(Default)]
    struct CaptureRenderer {
        calls: Vec<(Rgba, Vec<CapturedGlyph>)>,
    }

    impl TextSurfaceTextRenderer for CaptureRenderer {
        fn push_visible(
            &mut self,
            _: &mut Scene,
            paragraph: &Paragraph,
            _: Point,
            color: Rgba,
            _: Rect,
        ) {
            let mut glyphs = Vec::new();
            for line in &paragraph.lines {
                for run in &line.runs {
                    for g in &run.glyphs {
                        glyphs.push((g.cluster_utf16.start, g.id, g.x, line.baseline_y + g.y));
                    }
                }
            }
            self.calls.push((color, glyphs));
        }
    }

    #[test]
    fn state_traits_clone_sharing_and_empty_initial_arrival() {
        assert_send_sync::<TextRevealState>();
        let state = TextRevealState::new();
        let shared = state.clone();

        let f0 = state.sync_and_sample("Hello", motion(0, false), true);
        assert!(f0.needs_frame());
        assert!(shared.is_animating());
        assert_eq!(shared.active_span_count(), 1);
        assert!((f0.opacity_for_range(&(0..5)) - 0.16).abs() < 1e-5);

        // Appending on the clone keeps the first batch's timer intact.
        let f1 = shared.sync_and_sample("Hello world", motion(80, false), true);
        assert!(f1.needs_frame());
        assert_eq!(state.active_span_count(), 2);
        let first_mid = f1.opacity_for_range(&(0..5));
        assert!(first_mid > 0.16 && first_mid < 0.30);
        assert!((f1.opacity_for_range(&(5..11)) - 0.16).abs() < 1e-5);

        // After 230ms + 40ms stagger from batch 1, batch 1 is settled; batch 2 continues.
        let f2 = state.sync_and_sample("Hello world", motion(270, false), true);
        assert_eq!(f2.opacity_for_range(&(0..5)), 1.0);
        assert!(f2.opacity_for_range(&(5..11)) < 1.0);
        assert!(f2.needs_frame());

        // Batch 2 (6 units -> 50ms stagger) settles at 80 + 230 + 50 = 360ms.
        let f3 = shared.sync_and_sample("Hello world", motion(360, false), true);
        assert!(!f3.needs_frame());
        assert!(!state.is_animating());
        assert_eq!(state.active_span_count(), 0);
    }

    #[test]
    fn baseline_non_append_graphemes_whitespace_and_inactive_guard() {
        let state = TextRevealState::with_baseline("历史 e\u{0301} 👩🏽‍💻");
        assert!(!state.is_animating());
        let settled = state.sync_and_sample("历史 e\u{0301} 👩🏽‍💻", motion(0, false), true);
        assert!(!settled.needs_frame());

        // Whitespace-only append must not start a spin.
        let ws = state.sync_and_sample("历史 e\u{0301} 👩🏽‍💻  \n", motion(10, false), true);
        assert!(!ws.needs_frame());

        // Non-append replacement never replays rewritten content.
        let repl = state.sync_and_sample("替换内容", motion(20, false), true);
        assert!(!repl.needs_frame());

        // Inactive window / missing clock settles cleanly without stuck dim text.
        let active = TextRevealState::new();
        assert!(
            active
                .sync_and_sample("abc", motion(0, false), true)
                .needs_frame()
        );
        assert!(
            !active
                .sync_and_sample("abcdef", motion(10, false), false)
                .needs_frame()
        );
        assert!(!active.is_animating());
    }

    #[test]
    fn push_paragraph_revealed_preserves_positions_and_clusters() {
        let state = TextRevealState::new();
        let _ = state.sync_and_sample("ab", motion(0, false), true);
        let reveal = state.sync_and_sample("ab👩🏽‍💻", motion(100, false), true);
        let emoji_start = "ab".encode_utf16().count();
        let emoji_end = emoji_start + "👩🏽‍💻".encode_utf16().count();
        let paragraph = Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..emoji_end,
                bytes: 0.."ab👩🏽‍💻".len(),
                ascent: 10.0,
                descent: 2.0,
                leading: 0.0,
                height: 16.0,
                top: 0.0,
                baseline_y: 10.0,
                width: 40.0,
                width_trimmed: 40.0,
                runs: vec![ShapedRun {
                    font: FontKey(1),
                    utf16: 0..emoji_end,
                    glyphs: vec![
                        ShapedGlyph {
                            id: 1,
                            x: 0.0,
                            y: 0.0,
                            utf16_index: 0,
                            cluster_utf16: 0..1,
                        },
                        ShapedGlyph {
                            id: 2,
                            x: 8.0,
                            y: 0.0,
                            utf16_index: 1,
                            cluster_utf16: 1..2,
                        },
                        ShapedGlyph {
                            id: 3,
                            x: 16.0,
                            y: 0.0,
                            utf16_index: emoji_start,
                            cluster_utf16: emoji_start..emoji_end,
                        },
                    ],
                }],
                carets: Vec::new(),
                graphemes: Vec::new(),
                has_newline: false,
            }],
            height: 16.0,
            width: 40.0,
            default_line_height: 16.0,
            fonts: Vec::new(),
            utf16_len: emoji_end,
        };
        let mut capture = CaptureRenderer::default();
        let base_color = Rgba::new(0.1, 0.2, 0.3, 1.0);
        push_paragraph_revealed(
            &mut capture,
            &mut Scene::new(),
            &paragraph,
            Point::new(0.0, 0.0),
            base_color,
            Rect::new(0.0, 0.0, 100.0, 40.0),
            &reveal,
        );
        assert_eq!(capture.calls.len(), 3);
        // Intra-batch stagger puts 'a' ahead of 'b'; newly arrived multi-unit Emoji stays one intact cluster at 0.16.
        assert_eq!(capture.calls[0].0.r, base_color.r);
        assert_eq!(capture.calls[1].0.r, base_color.r);
        assert_eq!(capture.calls[2].0.r, base_color.r);
        assert!(capture.calls[0].0.a > capture.calls[1].0.a);
        assert!(capture.calls[1].0.a > capture.calls[2].0.a);
        assert!((capture.calls[2].0.a - 0.16).abs() < 1e-5);
        assert_eq!(capture.calls[0].1, vec![(0, 1, 0.0, 10.0)]);
        assert_eq!(capture.calls[1].1, vec![(1, 2, 8.0, 10.0)]);
        assert_eq!(capture.calls[2].1, vec![(emoji_start, 3, 16.0, 10.0)]);
    }

    #[test]
    fn rich_source_cache_skips_unchanged_and_reuses_capacity_on_update() {
        let state = TextRevealState::new();
        let bold = RichDocument::from_styled_markdown("hello **world**");
        let italic = RichDocument::from_styled_markdown("hello *world*");
        assert_eq!(bold.text(), italic.text());
        assert_ne!(bold.source(), italic.source());

        let _ = state.sync_rich_and_sample(&bold, motion(0, false), true);
        let (ptr0, cap0) = {
            let guard = state.inner.lock().unwrap();
            let src = guard.last_source.as_ref().unwrap();
            (src.as_ptr(), src.capacity())
        };

        // Unchanged source on repeated static/animation frames keeps the exact buffer without realloc/copy.
        let _ = state.sync_rich_and_sample(&bold, motion(16, false), true);
        {
            let guard = state.inner.lock().unwrap();
            let src = guard.last_source.as_ref().unwrap();
            assert_eq!(src.as_ptr(), ptr0);
            assert_eq!(src.capacity(), cap0);
            assert_eq!(src.as_str(), "hello **world**");
        }

        // Identical display_text with a different source still updates last_source and reuses capacity.
        let _ = state.sync_rich_and_sample(&italic, motion(200, false), true);
        {
            let guard = state.inner.lock().unwrap();
            let src = guard.last_source.as_ref().unwrap();
            assert_eq!(src.as_ptr(), ptr0);
            assert_eq!(src.capacity(), cap0);
            assert_eq!(src.as_str(), "hello *world*");
        }

        // Subsequent closed-delimiter + new-suffix append uses the updated source cleanly.
        let open = RichDocument::from_styled_markdown("hello *world* **x");
        let _ = state.sync_rich_and_sample(&open, motion(220, false), true);
        let settled_open = state.sync_rich_and_sample(&open, motion(550, false), true);
        assert!(!settled_open.needs_frame());
        let closed_plus = RichDocument::from_styled_markdown("hello *world* **x** ok");
        assert_eq!(closed_plus.text(), "hello world x ok");
        let f = state.sync_rich_and_sample(&closed_plus, motion(570, false), true);
        assert!(f.needs_frame());
        assert_eq!(f.opacity_for_range(&(0..13)), 1.0);
        assert!((f.opacity_for_range(&(14..16)) - 0.16).abs() < 1e-5);

        // Switching the same handle to plain text clears last_source.
        let _ = state.sync_and_sample("plain", motion(900, false), true);
        assert!(state.inner.lock().unwrap().last_source.is_none());
    }
}
