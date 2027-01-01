//! One readonly text owner. Block typography is composed from the original host
//! shaper into the one Paragraph retained by TextSurface; no second hit engine.
use super::*;
use crate::{
    DraftRevision, ExternalSelection, ExternalUndo, ExternalValueConflict, ExternalValueResult,
    TextSurface, TextSurfaceHost, TextSurfaceTextRenderer,
};
use std::{
    ops::Range,
    rc::{Rc, Weak},
};
use tekes_ui_text::Paragraph;

mod decorated;
use super::rich_document::Decoration;
mod profile;
pub use profile::{
    MarkdownBlockStyle, MarkdownColor, MarkdownDecorations, MarkdownInk, MarkdownProfile,
};
pub(super) mod syntax;
use syntax::CodeSpan;
pub use syntax::warm_syntax_highlighting;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RichInk {
    Default,
    DiffAdded,
    DiffRemoved,
    CodeToken(&'static str),
    Block(RichBlockKind),
    Secondary,
}

impl RichInk {
    fn from_diff(kind: RichBlockKind) -> Self {
        match kind {
            RichBlockKind::Diff {
                kind: crate::extended::DiffKind::Added,
            } => Self::DiffAdded,
            RichBlockKind::Diff {
                kind: crate::extended::DiffKind::Removed,
            } => Self::DiffRemoved,
            _ => Self::Default,
        }
    }

    fn resolve(self, palette: Palette, default_ink: Rgba, preferences: &ReaderPreferences) -> Rgba {
        let profile = preferences.profile.as_deref();
        if let Some(style) = profile {
            match self {
                Self::Block(kind) => return style.block(kind).ink.resolve(palette),
                Self::Secondary => return MarkdownInk::Secondary.resolve(palette),
                Self::CodeToken(key) => {
                    return match key {
                        "c-code-keyword" => style.code_keyword,
                        "c-code-string" => style.code_string,
                        "c-code-number" => style.code_number,
                        "c-code-comment" => {
                            if let Some(d) = preferences.decorations.as_ref() {
                                return d.fill(style.code_comment, palette);
                            }
                            style.code_comment
                        }
                        "c-code-type" => style.code_type,
                        "c-code-function" => style.code_function,
                        _ => unreachable!("known syntax category"),
                    }
                    .resolve(palette);
                }
                _ => {}
            }
        }
        match self {
            Self::Default | Self::Block(_) | Self::Secondary => default_ink,
            Self::DiffAdded => palette.color("status-succeeded").unwrap(),
            Self::DiffRemoved => palette.color("status-failed").unwrap(),
            Self::CodeToken(key) => palette.color(key).expect("shared code token"),
        }
    }
}

#[derive(Debug)]
pub(super) struct CachedRichPaint {
    source: Weak<Paragraph>,
    plain: bool,
    batches: Vec<(RichInk, Paragraph)>,
}

impl CachedRichPaint {
    pub(super) fn matches(&self, paragraph: &Paragraph) -> bool {
        self.source.strong_count() > 0 && std::ptr::eq(self.source.as_ptr(), paragraph)
    }

    pub(super) fn build_ranges(
        paragraph: &Rc<Paragraph>,
        blocks: &[(Range<usize>, RichBlockKind)],
        code_spans: &[CodeSpan],
    ) -> Self {
        Self::build_ranges_with_weak(
            Rc::downgrade(paragraph),
            paragraph,
            blocks,
            code_spans,
            false,
            &[],
        )
    }

    pub(super) fn build_ranges_with_weak(
        source: Weak<Paragraph>,
        paragraph: &Paragraph,
        blocks: &[(Range<usize>, RichBlockKind)],
        code_spans: &[CodeSpan],
        detailed: bool,
        specs: &[ShapedBlockSpec],
    ) -> Self {
        let has_diff_ink = blocks.iter().any(|(_, kind)| {
            matches!(
                kind,
                RichBlockKind::Diff {
                    kind: crate::extended::DiffKind::Added | crate::extended::DiffKind::Removed
                }
            )
        });
        if !detailed && code_spans.is_empty() && !has_diff_ink {
            return Self {
                source,
                plain: true,
                batches: Vec::new(),
            };
        }

        let mut buckets: Vec<(RichInk, Vec<tekes_ui_text::Line>)> = Vec::new();
        let mut push = |ink: RichInk, line| {
            if let Some((_, lines)) = buckets.iter_mut().find(|(key, _)| *key == ink) {
                lines.push(line);
            } else {
                buckets.push((ink, vec![line]));
            }
        };
        let mut block_idx = 0usize;
        let mut span_idx = 0usize;
        let mut cached_block_idx = usize::MAX;
        let mut block_span_range = 0..0usize;

        for line in &paragraph.lines {
            while block_idx < blocks.len() && blocks[block_idx].0.end <= line.utf16.start {
                block_idx += 1;
            }
            let Some((block_display, block_kind)) = blocks.get(block_idx) else {
                push(RichInk::Default, line.clone());
                continue;
            };
            if !(line.utf16.start < block_display.end && line.utf16.end > block_display.start) {
                push(RichInk::Default, line.clone());
                continue;
            }
            if cached_block_idx != block_idx {
                cached_block_idx = block_idx;
                while span_idx < code_spans.len()
                    && code_spans[span_idx].display.end <= block_display.start
                {
                    span_idx += 1;
                }
                let mut end = span_idx;
                while end < code_spans.len() && code_spans[end].display.start < block_display.end {
                    end += 1;
                }
                block_span_range = span_idx..end;
                span_idx = end;
            }
            let base_ink = if detailed && !matches!(block_kind, RichBlockKind::Diff { .. }) {
                if specs.get(block_idx).is_some_and(|b| {
                    matches!(b.extras.decoration, Decoration::Header | Decoration::Quote)
                }) {
                    RichInk::Secondary
                } else {
                    RichInk::Block(*block_kind)
                }
            } else {
                RichInk::from_diff(*block_kind)
            };
            let block_spans = &code_spans[block_span_range.clone()];
            if block_spans.is_empty() {
                push(base_ink, line.clone());
                continue;
            }

            let mut line_runs: [Vec<tekes_ui_text::ShapedRun>; 7] = Default::default();
            for run in &line.runs {
                let mut split_glyphs: [Vec<tekes_ui_text::ShapedGlyph>; 7] = Default::default();
                for glyph in &run.glyphs {
                    let cluster_start = glyph.cluster_utf16.start;
                    let found =
                        block_spans.partition_point(|span| span.display.end <= cluster_start);
                    let token_slot = block_spans
                        .get(found)
                        .filter(|span| span.display.contains(&cluster_start))
                        .map_or(0, |span| match span.token {
                            "c-code-keyword" => 1,
                            "c-code-string" => 2,
                            "c-code-number" => 3,
                            "c-code-comment" => 4,
                            "c-code-type" if detailed => 5,
                            "c-code-function" if detailed => 6,
                            _ => 0,
                        });
                    split_glyphs[token_slot].push(glyph.clone());
                }
                for (slot, glyphs) in split_glyphs.into_iter().enumerate() {
                    if !glyphs.is_empty() {
                        line_runs[slot].push(tekes_ui_text::ShapedRun {
                            font: run.font,
                            utf16: run.utf16.clone(),
                            glyphs,
                        });
                    }
                }
            }
            for (slot, runs) in line_runs.into_iter().enumerate() {
                if runs.is_empty() {
                    continue;
                }
                let target_ink = match slot {
                    0 => base_ink,
                    1 => RichInk::CodeToken("c-code-keyword"),
                    2 => RichInk::CodeToken("c-code-string"),
                    3 => RichInk::CodeToken("c-code-number"),
                    4 => RichInk::CodeToken("c-code-comment"),
                    5 => RichInk::CodeToken("c-code-type"),
                    6 => RichInk::CodeToken("c-code-function"),
                    _ => unreachable!(),
                };
                push(
                    target_ink,
                    tekes_ui_text::Line {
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
                        carets: line.carets.clone(),
                        graphemes: line.graphemes.clone(),
                        has_newline: line.has_newline,
                    },
                );
            }
        }

        let batches = buckets
            .into_iter()
            .map(|(ink, lines)| {
                (
                    ink,
                    Paragraph {
                        lines,
                        height: paragraph.height,
                        width: paragraph.width,
                        default_line_height: paragraph.default_line_height,
                        fonts: paragraph.fonts.clone(),
                        utf16_len: paragraph.utf16_len,
                    },
                )
            })
            .collect();

        Self {
            source,
            plain: false,
            batches,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichContentVersion {
    identity: String,
    revision: u64,
    binding: Vec<u8>,
}
impl RichContentVersion {
    pub fn identity(&self) -> &str {
        &self.identity
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RichContentError {
    InvalidIdentity,
    WrongDocument,
    StaleVersion,
    PartCapacity,
    /// A recognized code language could not be parsed. No update was applied.
    Syntax(String),
    Input(ExternalValueConflict),
}
#[derive(Clone, Debug, PartialEq)]
pub struct RichBlockGeometry {
    pub index: usize,
    pub display: Range<usize>,
    pub frame: Rect,
    pub visible: Option<Rect>,
}
/// An owned callback value from the original document, never a request to open
/// a URL or access the system. Drain once after dispatch; the host decides policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichLinkAction {
    pub document: String,
    pub revision: u64,
    pub target: String,
    pub display: Range<usize>,
    pub source_range: Range<usize>,
    pub source: ContentActionSource,
}

/// Type roles and whole-point spacing at the reader's normal scale.
/// The last heading role covers heading levels four through six.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkdownStyle {
    pub body: proposal::TextRole,
    pub headings: [proposal::TextRole; 4],
    pub bullet: proposal::TextRole,
    pub code: proposal::TextRole,
    pub block_gap: u8,
    pub code_inset: u8,
}

impl Default for MarkdownStyle {
    fn default() -> Self {
        let spacing =
            proposal::metric("spacing", "space-relaxed").expect("code surface inset") as u8;
        Self {
            body: proposal::TextRole::UiBody,
            headings: [proposal::TextRole::UiHeading; 4],
            bullet: proposal::TextRole::UiBody,
            code: proposal::TextRole::Code,
            block_gap: spacing,
            code_inset: spacing,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct ReaderPreferences {
    roles: MarkdownStyle,
    profile: Option<Rc<MarkdownProfile>>,
    decorations: Option<Rc<MarkdownDecorations>>,
}

mod preferences {
    thread_local! {
        pub(super) static STYLE: std::cell::RefCell<super::ReaderPreferences> = std::cell::RefCell::default();
    }
}

/// Install role-based preferences for opted-in readers on this UI thread,
/// replacing any detailed profile. Request layout in the host after changes.
pub fn set_markdown_style(style: MarkdownStyle) {
    preferences::STYLE.replace(ReaderPreferences {
        roles: style,
        profile: None,
        decorations: None,
    });
}

/// Install resolved block styles for opted-in Markdown readers on this UI thread.
/// Request layout after changing preferences. Hosts without styled text shaping
/// use role-based fonts with the profile's geometry and colors.
pub fn set_markdown_profile(profile: MarkdownProfile) {
    preferences::STYLE.replace(ReaderPreferences {
        roles: MarkdownStyle::default(),
        profile: Some(Rc::new(profile)),
        decorations: None,
    });
}

/// Install the typography and the additional geometry of styled Markdown in one update.
/// Use with RichDocument::from_styled_markdown and request layout after a change.
pub fn set_markdown_profile_with_decorations(
    profile: MarkdownProfile,
    decorations: MarkdownDecorations,
) {
    preferences::STYLE.replace(ReaderPreferences {
        roles: MarkdownStyle::default(),
        profile: Some(Rc::new(profile)),
        decorations: Some(Rc::new(decorations)),
    });
}

#[derive(Debug)]
pub struct RichContent {
    #[cfg(feature = "bitmap-images")]
    images: std::collections::HashMap<String, ImageContent>,
    preferences: Option<ReaderPreferences>,
    field: TextFieldContent,
    code_spans: Vec<CodeSpan>,
    paint_cache: Option<CachedRichPaint>,
    document: RichDocument,
    identity: String,
    revision: u64,
    text_reveal: Option<crate::TextRevealState>,
    links: Vec<RichLinkAction>,
    pressed_link: Option<(usize, Point)>,
    link_part_base: usize,
    next_link_part: usize,
}
impl RichContent {
    pub fn new(
        identity: impl Into<String>,
        revision: u64,
        document: RichDocument,
    ) -> Result<Self, RichContentError> {
        let identity = identity.into();
        if identity.trim().is_empty() || revision == 0 {
            return Err(RichContentError::InvalidIdentity);
        }
        let code_spans = syntax::parse(&document).map_err(RichContentError::Syntax)?;
        let mut field = TextFieldContent::read_only_content(
            "Document",
            document.text(),
            proposal::TextRole::UiBody,
        );
        let value = DraftRevision {
            identity: identity.clone(),
            version: revision,
            payload: document.text().into(),
        };
        let baseline = field.surface.input.external_baseline();
        if let ExternalValueResult::Conflict(error) = field.surface.apply_external_value(
            &baseline,
            &value,
            ExternalSelection::Preserve,
            ExternalUndo::Reset,
        ) {
            return Err(RichContentError::Input(error));
        }
        let next_link_part = document.links().len();
        Ok(Self {
            #[cfg(feature = "bitmap-images")]
            images: Default::default(),
            preferences: None,
            field,
            code_spans,
            paint_cache: None,
            document,
            identity,
            revision,
            text_reveal: None,
            links: Vec::new(),
            pressed_link: None,
            link_part_base: 0,
            next_link_part,
        })
    }
    /// Supply an already authorized bitmap. Markdown targets are opaque lookup keys.
    #[cfg(feature = "bitmap-images")]
    pub fn set_markdown_image(&mut self, key: impl Into<String>, image: ImageContent) {
        self.images.insert(key.into(), image);
        self.field.surface.invalidate_text_layout();
        self.paint_cache = None;
    }

    #[cfg(feature = "bitmap-images")]
    pub fn with_markdown_image(mut self, key: impl Into<String>, image: ImageContent) -> Self {
        self.set_markdown_image(key, image);
        self
    }

    /// Follow the UI thread's Markdown style on each layout and paint.
    /// Plain readers, the editor and diff views need no preferences.
    pub fn with_markdown_preferences(mut self) -> Self {
        self.preferences = Some(preferences::STYLE.with_borrow(Clone::clone));
        self.field.surface.invalidate_text_layout();
        self
    }

    /// Opt in to arrival-based text reveal using a shared, cloneable state handle.
    /// Static documents remain off by default. For restored history, call
    /// `state.set_baseline(document.text())` before rendering.
    pub fn with_text_reveal(mut self, state: crate::TextRevealState) -> Self {
        self.text_reveal = Some(state);
        self
    }

    /// Attach, replace, or disable arrival-based text reveal on this reader.
    pub fn set_text_reveal(&mut self, state: Option<crate::TextRevealState>) {
        self.text_reveal = state;
    }

    /// Read the currently attached arrival-reveal state handle, if any.
    pub fn text_reveal(&self) -> Option<&crate::TextRevealState> {
        self.text_reveal.as_ref()
    }

    fn specs(&mut self) -> Vec<ShapedBlockSpec> {
        if let Some(style) = &mut self.preferences {
            let latest = preferences::STYLE.with_borrow(Clone::clone);
            if latest != *style {
                *style = latest;
                self.field.surface.invalidate_text_layout();
                self.paint_cache = None;
            }
        }
        let specs = document_specs(&self.document, self.preferences.as_ref().map(|p| p.roles));
        #[cfg(feature = "bitmap-images")]
        let specs = {
            let mut specs = specs;
            for spec in &mut specs {
                if let Decoration::Image(key) = &spec.extras.decoration {
                    spec.extras.image = self
                        .images
                        .get(key)
                        .and_then(ImageContent::displayed_logical_size);
                }
            }
            specs
        };
        specs
    }

    pub fn document(&self) -> &RichDocument {
        &self.document
    }
    pub fn version(&self) -> RichContentVersion {
        RichContentVersion {
            identity: self.identity.clone(),
            revision: self.revision,
            binding: ContentTextInput::local_binding(&self.field.surface),
        }
    }
    /// Synchronous expected-version update. Original grapheme-prefix/suffix
    /// mapping preserves directed selection; removed text collapses to the end
    /// of its replacement. A document switch requires a new component.
    pub fn update(
        &mut self,
        expected: &RichContentVersion,
        revision: u64,
        document: RichDocument,
    ) -> Result<RichContentVersion, RichContentError> {
        if expected.identity != self.identity {
            return Err(RichContentError::WrongDocument);
        }
        if *expected != self.version() || revision <= self.revision {
            return Err(RichContentError::StaleVersion);
        }
        let code_spans = syntax::parse(&document).map_err(RichContentError::Syntax)?;
        let next_link_part = self
            .next_link_part
            .checked_add(document.links().len())
            .ok_or(RichContentError::PartCapacity)?;
        let baseline = self.field.surface.input.external_baseline();
        let value = DraftRevision {
            identity: self.identity.clone(),
            version: revision,
            payload: document.text().into(),
        };
        if let ExternalValueResult::Conflict(error) = self.field.surface.apply_external_value(
            &baseline,
            &value,
            ExternalSelection::Preserve,
            ExternalUndo::Reset,
        ) {
            return Err(RichContentError::Input(error));
        }
        self.field.surface.invalidate_text_layout();
        self.paint_cache = None;
        self.document = document;
        self.code_spans = code_spans;
        self.link_part_base = self.next_link_part;
        self.next_link_part = next_link_part;
        self.revision = revision;
        Ok(self.version())
    }
    pub fn has_link_actions(&self) -> bool {
        !self.links.is_empty()
    }
    pub fn drain_link_actions(&mut self) -> Vec<RichLinkAction> {
        std::mem::take(&mut self.links)
    }
    fn emit_link(&mut self, index: usize, source: ContentActionSource) -> bool {
        let Some(link) = self.document.links().get(index) else {
            return false;
        };
        self.links.push(RichLinkAction {
            document: self.identity.clone(),
            revision: self.revision,
            target: link.target.clone(),
            display: link.display.clone(),
            source_range: link.source.clone(),
            source,
        });
        true
    }
    /// Original paragraph geometry, in host coordinates. Use this with the
    /// existing Content reading transaction; no consumer pixel compensation.
    pub fn block_geometry(&self) -> Vec<RichBlockGeometry> {
        let ranges: Vec<_> = self
            .document
            .blocks()
            .iter()
            .map(|b| (b.display.clone(), b.kind))
            .collect();
        let mut geometry = block_geometry_for_ranges(
            &self.field.surface,
            &ranges,
            self.preferences.as_ref().map_or_else(
                || f32::from(MarkdownStyle::default().code_inset),
                |style| {
                    style
                        .profile
                        .as_ref()
                        .map_or(f32::from(style.roles.code_inset), |profile| {
                            profile.code_inset_vertical * self.field.surface.type_scale()
                        })
                },
            ),
        );
        self.expand_decorated_frames(&mut geometry);
        geometry
    }
    fn link_rects(&self, index: usize) -> Vec<Rect> {
        self.document
            .links()
            .get(index)
            .map_or_else(Vec::new, |link| {
                surface_link_rects(&self.field.surface, &link.display)
            })
    }
}

impl RichContent {
    pub(super) fn owner_field(&self) -> &TextFieldContent {
        &self.field
    }
    pub(super) fn owner_field_mut(&mut self) -> &mut TextFieldContent {
        &mut self.field
    }
}
impl Component for RichContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        self.field.curve_subtree_capability()
    }
    fn has_stable_hooks(&self) -> bool {
        self.field.has_stable_hooks()
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        self.field.supports_prepared_lifecycle()
    }
    fn requires_text_services(&self) -> bool {
        true
    }
    fn text_surface(&self) -> Option<&TextSurface> {
        Some(&self.field.surface)
    }
    fn text_input_snapshot(&self) -> Option<ContentTextInput> {
        let mut input = ContentTextInput::from_surface(&self.field.surface);
        order_document_carets(&mut input.carets);
        Some(input)
    }
    fn semantic_text_layout(&self) -> Option<ContentTextLayout> {
        let mut layout = ContentTextLayout::from_surface(&self.field.surface)?;
        order_document_carets(&mut layout.carets);
        order_document_carets(&mut layout.input.carets);
        Some(layout)
    }
    fn measure(&mut self, t: &mut dyn ButtonTextRenderer, a: Size) -> MeasuredChild {
        let specs = self.specs();
        self.field.measure(
            &mut RichRenderer::new(t, &specs, &[], &self.code_spans, None, None)
                .with_style(self.preferences.as_ref()),
            a,
        )
    }
    fn arrange(&mut self, t: &mut dyn ButtonTextRenderer, f: Rect, c: Rect) {
        let specs = self.specs();
        self.field.arrange(
            &mut RichRenderer::new(t, &specs, &[], &self.code_spans, None, None)
                .with_style(self.preferences.as_ref()),
            f,
            c,
        )
    }
    fn prepare_text_input(&mut self, t: &mut dyn ButtonTextRenderer, f: Rect, c: Rect) {
        let specs = self.specs();
        self.field.prepare_text_input(
            &mut RichRenderer::new(t, &specs, &[], &self.code_spans, None, None)
                .with_style(self.preferences.as_ref()),
            f,
            c,
        );
        if let Some(paragraph) = self.field.surface.paragraph.as_ref() {
            if self
                .paint_cache
                .as_ref()
                .is_none_or(|cache| !cache.matches(paragraph))
            {
                let ranges: Vec<_> = self
                    .document
                    .blocks()
                    .iter()
                    .map(|b| (b.display.clone(), b.kind))
                    .collect();
                self.paint_cache = Some(CachedRichPaint::build_ranges_with_weak(
                    Rc::downgrade(paragraph),
                    paragraph,
                    &ranges,
                    &self.code_spans,
                    self.preferences
                        .as_ref()
                        .is_some_and(|p| p.profile.is_some()),
                    &specs,
                ));
            }
        } else {
            self.paint_cache = None;
        }
    }
    fn paint(
        &mut self,
        s: &mut Scene,
        t: &mut dyn ButtonTextRenderer,
        f: Rect,
        c: Rect,
        theme: ContentTheme,
    ) {
        // Prepare the same retained layout before painting surfaces. TextSurface
        // paints selection before glyphs, so backgrounds must precede its paint.
        self.prepare_text_input(t, f, c);
        let reveal_frame = self.text_reveal.as_ref().map(|state| {
            let frame = state.sync_rich_and_sample(
                &self.document,
                t.motion_context(),
                t.animation_frames_allowed(),
            );
            if frame.needs_frame() {
                t.request_animation_frame();
            }
            frame
        });
        let active_reveal = reveal_frame.as_ref().filter(|frame| !frame.is_settled());
        let geometry = self.block_geometry();
        self.paint_markdown_decorations(s, t, theme, &geometry);
        if !self.paint_decorated_code_containers(s, theme, &geometry) {
            paint_code_surfaces(
                s,
                t,
                theme,
                &geometry,
                self.preferences.as_ref().and_then(|p| {
                    p.profile.as_ref().map(|profile| {
                        let fill = p.decorations.as_ref().map_or_else(
                            || profile.code_fill.resolve(theme.palette),
                            |d| d.fill(profile.code_fill, theme.palette),
                        );
                        (fill, profile.code_corner_radius)
                    })
                }),
                |index| self.document.blocks()[index].kind,
            );
        }
        let block_ranges: Vec<_> = self
            .document
            .blocks()
            .iter()
            .map(|b| (b.display.clone(), b.kind))
            .collect();
        let specs = self.specs();
        self.field.paint(
            s,
            &mut RichRenderer::new(
                t,
                &specs,
                &block_ranges,
                &self.code_spans,
                self.paint_cache.as_ref(),
                Some(theme.palette),
            )
            .with_style(self.preferences.as_ref())
            .with_text_reveal(active_reveal),
            f,
            c,
            theme,
        );
        let preferences = self.preferences.clone().unwrap_or_default();
        let numbered: Vec<_> = self
            .document
            .blocks()
            .iter()
            .filter(|b| {
                matches!(b.kind, RichBlockKind::Diff { .. })
                    || (b.kind == RichBlockKind::Code && preferences.profile.is_none())
            })
            .map(|b| (b.display.clone(), b.kind))
            .collect();
        paint_code_line_numbers_with_reveal(
            s,
            t,
            &self.field.surface,
            c,
            theme,
            &numbered,
            preferences.roles.code_inset,
            active_reveal,
        );
        paint_link_underlines_with_reveal(
            s,
            &self.field.surface,
            c,
            theme,
            self.document.links().iter().map(|link| &link.display),
            active_reveal,
        );
        paint_strikethrough_lines_with_reveal(
            s,
            &self.field.surface,
            c,
            theme,
            self.document.blocks(),
            active_reveal,
        );
    }
    fn focusable(&self) -> bool {
        self.field.focusable()
    }
    fn set_focus(&mut self, f: bool, k: bool) {
        self.field.set_focus(f, k)
    }
    fn text_cursor_regions(&self) -> Vec<Rect> {
        if self.field.surface.input.disabled {
            return Vec::new();
        }
        let Some(clip) = self.field.surface.visible_frame() else {
            return Vec::new();
        };
        let Some(p) = self
            .field
            .surface
            .paragraph
            .as_ref()
            .filter(|_| self.field.surface.shaped == self.field.surface.input.text)
        else {
            return self
                .field
                .surface
                .visible_content()
                .filter(|r| !r.is_empty())
                .into_iter()
                .collect();
        };
        let origin = self.field.surface.origin();
        let mut out = Vec::new();
        for line in &p.lines {
            let y = origin.y + line.top as f32;
            let h = line.height as f32;
            if h <= 0.0 || y + h <= clip.min_y() || y >= clip.max_y() {
                continue;
            }
            if line.width_trimmed <= 0.0 {
                continue;
            }
            let x_min = line
                .graphemes
                .first()
                .map_or(0.0, |g| g.x_start.min(g.x_end) as f32);
            let x_max = (x_min + line.width_trimmed as f32).max(x_min);
            if x_max <= x_min {
                continue;
            }
            let line_rect = Rect::new(origin.x + x_min, y, x_max - x_min, h);
            if let Some(vis) = line_rect.intersection(&clip)
                && !vis.is_empty()
            {
                out.push(vis);
            }
        }
        out
    }
    fn pointer_hand_cursor_regions(&self) -> Vec<Rect> {
        if self.document.links().is_empty() || self.field.surface.visible_frame().is_none() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for link in self.document.links() {
            for rect in surface_link_rects(&self.field.surface, &link.display) {
                if !rect.is_empty() {
                    out.push(rect);
                }
            }
        }
        out
    }
    fn window_active_changed(&mut self, active: bool) {
        if !active {
            self.pressed_link = None;
        }
        self.field.window_active_changed(active);
    }
    fn presentation_runnable_changed(&mut self, runnable: bool) {
        self.field.presentation_runnable_changed(runnable);
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.pressed_link = None;
        }
        self.field.lifecycle(event);
    }
    fn semantics(&self) -> ContentSemantics {
        self.field.semantics()
    }
    fn semantic_frame(&self, f: Rect) -> Rect {
        self.field.semantic_frame(f)
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        link_semantic_parts(
            &self.field.surface,
            self.document.links(),
            self.link_part_base,
        )
    }
    fn semantic_part_preserves_activation_focus(&self, _: usize) -> bool {
        true
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        if let Some(part) = part {
            let Some(index) = part
                .checked_sub(self.link_part_base)
                .filter(|index| *index < self.document.links().len())
            else {
                return ContentResponse::default();
            };
            if matches!(action, AccessibilityAction::Press) && !self.link_rects(index).is_empty() {
                return ContentResponse::consumed(
                    self.emit_link(index, ContentActionSource::Accessibility),
                );
            }
            return ContentResponse::default();
        }
        self.field.accessibility_action(None, action)
    }
    fn key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        if key.down && !key.repeat && key.key == Some(ControlKey::Enter) && key.modifiers.command {
            let caret = self.field.surface.input.caret;
            if let Some(index) = self
                .document
                .links()
                .iter()
                .position(|link| link.display.contains(&caret))
            {
                return ContentResponse::consumed(
                    self.emit_link(index, ContentActionSource::Keyboard),
                );
            }
        }
        self.field.key_event(key)
    }
    fn pointer_event(&mut self, p: &PointerEvent) -> ContentResponse {
        let hit_link = |this: &Self, pos: Point| {
            this.document
                .links()
                .iter()
                .enumerate()
                .find_map(|(index, _)| {
                    this.link_rects(index)
                        .iter()
                        .any(|r| r.contains(pos))
                        .then_some(index)
                })
        };
        let plain_mods =
            !p.modifiers.command && !p.modifiers.shift && !p.modifiers.alt && !p.modifiers.control;
        // Cmd-click opens a host callback immediately.
        if p.is_primary()
            && p.phase == PointerPhase::Down
            && p.modifiers.command
            && let Some(index) = hit_link(self, p.position)
        {
            self.pressed_link = None;
            return ContentResponse::consumed(self.emit_link(index, ContentActionSource::Pointer));
        }
        // Plain non-drag click opens links on pointer-up while preserving drag selection.
        match p.phase {
            PointerPhase::Down if p.is_primary() && plain_mods => {
                self.pressed_link = hit_link(self, p.position).map(|idx| (idx, p.position));
            }
            PointerPhase::Down => {
                self.pressed_link = None;
            }
            PointerPhase::Move | PointerPhase::Drag => {
                if let Some((_, down_pos)) = self.pressed_link {
                    let dx = p.position.x - down_pos.x;
                    let dy = p.position.y - down_pos.y;
                    if dx * dx + dy * dy > 16.0 {
                        self.pressed_link = None;
                    }
                }
            }
            PointerPhase::Up if p.is_primary() => {
                let armed = self.pressed_link.take();
                let mut resp = self.field.pointer_event(p);
                if let Some((index, down_pos)) = armed {
                    let dx = p.position.x - down_pos.x;
                    let dy = p.position.y - down_pos.y;
                    let no_selection =
                        self.field.surface.input.anchor == self.field.surface.input.caret;
                    if dx * dx + dy * dy <= 16.0
                        && no_selection
                        && self
                            .link_rects(index)
                            .iter()
                            .any(|r| r.contains(p.position))
                    {
                        let emitted = self.emit_link(index, ContentActionSource::Pointer);
                        resp.consumed = true;
                        resp.changed |= emitted;
                    }
                }
                return resp;
            }
            PointerPhase::Exit => {
                self.pressed_link = None;
            }
            _ => {}
        }
        self.field.pointer_event(p)
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        if matches!(event, ContentEvent::Cancel) {
            self.pressed_link = None;
        }
        self.field.event(event)
    }
}

pub(super) struct RichRenderer<'a> {
    style: ReaderPreferences,
    host: &'a mut dyn ButtonTextRenderer,
    specs: &'a [ShapedBlockSpec],
    block_ranges: &'a [(Range<usize>, RichBlockKind)],
    code_spans: &'a [CodeSpan],
    paint_cache: Option<&'a CachedRichPaint>,
    palette: Option<Palette>,
    type_scale: f32,
    caret_visible: bool,
    text_reveal: Option<&'a text_reveal::RevealFrame>,
}
impl ButtonTextRenderer for RichRenderer<'_> {
    fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
        self.host.measure(text, role, width)
    }
    fn draw(
        &mut self,
        s: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        rect: Rect,
        align: ButtonTextAlign,
        ink: Rgba,
    ) {
        self.host.draw(s, text, role, rect, align, ink)
    }
    fn backing_scale(&self) -> f32 {
        self.host.backing_scale()
    }
    fn motion_context(&self) -> Option<crate::ControlMotionContext> {
        self.host.motion_context()
    }
    fn animation_frames_allowed(&self) -> bool {
        self.host.animation_frames_allowed()
    }
    fn request_animation_frame(&mut self) {
        self.host.request_animation_frame()
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        if self.host.text_surface_host().is_some() {
            Some(self)
        } else {
            None
        }
    }
}
impl TextSurfaceHost for RichRenderer<'_> {
    fn type_scale(&self) -> f32 {
        self.type_scale
    }
    fn caret_visible(&self) -> bool {
        self.caret_visible
    }
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> Rc<Paragraph> {
        let host = self.host.text_surface_host().expect("checked text service");
        if self.specs.is_empty() {
            return host.shape_surface(text, role, width);
        }
        Rc::new(shape_block_sequence(
            host,
            text,
            self.specs,
            width,
            &self.style,
        ))
    }
}
impl<'a> RichRenderer<'a> {
    fn with_style(mut self, style: Option<&ReaderPreferences>) -> Self {
        if let Some(style) = style {
            self.style = style.clone();
        }
        self
    }
    pub(super) fn with_text_reveal(mut self, reveal: Option<&'a text_reveal::RevealFrame>) -> Self {
        self.text_reveal = reveal;
        self
    }
    pub(super) fn new(
        host: &'a mut dyn ButtonTextRenderer,
        specs: &'a [ShapedBlockSpec],
        block_ranges: &'a [(Range<usize>, RichBlockKind)],
        code_spans: &'a [CodeSpan],
        paint_cache: Option<&'a CachedRichPaint>,
        palette: Option<Palette>,
    ) -> RichRenderer<'a> {
        let (type_scale, caret_visible) = host
            .text_surface_host()
            .map_or((1., true), |text| (text.type_scale(), text.caret_visible()));
        RichRenderer {
            style: ReaderPreferences::default(),
            host,
            specs,
            block_ranges,
            code_spans,
            paint_cache,
            palette,
            type_scale,
            caret_visible,
            text_reveal: None,
        }
    }
}
impl TextSurfaceTextRenderer for RichRenderer<'_> {
    fn push_visible(&mut self, s: &mut Scene, p: &Paragraph, origin: Point, ink: Rgba, clip: Rect) {
        let host = self.host.text_surface_host().expect("checked text service");
        let emit = |host: &mut dyn TextSurfaceHost,
                    s: &mut Scene,
                    paragraph: &Paragraph,
                    origin: Point,
                    color: Rgba,
                    clip: Rect,
                    reveal: Option<&text_reveal::RevealFrame>| {
            if let Some(reveal) = reveal.filter(|frame| !frame.is_settled()) {
                text_reveal::push_paragraph_revealed(
                    host, s, paragraph, origin, color, clip, reveal,
                );
            } else {
                host.push_visible(s, paragraph, origin, color, clip);
            }
        };
        // Recolor the actual retained runs; never shape a second paint layout.
        if let Some(palette) = self.palette {
            let fallback;
            let cache = if let Some(cached) = self.paint_cache.filter(|c| c.matches(p)) {
                cached
            } else {
                fallback = CachedRichPaint::build_ranges_with_weak(
                    Weak::new(),
                    p,
                    self.block_ranges,
                    self.code_spans,
                    self.style.profile.is_some(),
                    self.specs,
                );
                &fallback
            };
            if cache.plain {
                emit(host, s, p, origin, ink, clip, self.text_reveal);
                return;
            }
            for (rich_ink, batch) in &cache.batches {
                emit(
                    host,
                    s,
                    batch,
                    origin,
                    rich_ink.resolve(palette, ink, &self.style),
                    clip,
                    self.text_reveal,
                );
            }
        } else {
            emit(host, s, p, origin, ink, clip, self.text_reveal);
        }
    }
}

pub(super) fn block_lines<'a>(
    lines: &'a [tekes_ui_text::Line],
    display: &Range<usize>,
) -> &'a [tekes_ui_text::Line] {
    let start = lines.partition_point(|line| {
        line.utf16.end < display.start
            || (line.utf16.end == display.start
                && !(display.is_empty() && line.utf16.start == display.start))
    });
    let len = lines[start..].partition_point(|line| {
        (line.utf16.start < display.end && line.utf16.end > display.start)
            || (display.is_empty() && line.utf16.start == display.start)
    });
    &lines[start..start + len]
}

#[derive(Clone, Debug)]
pub(super) struct ShapedBlockSpec {
    pub display: Range<usize>,
    pub role: proposal::TextRole,
    pub kind: RichBlockKind,
    pub gap_after: bool,
    pub extras: decorated::BlockExtras,
}

fn document_specs(document: &RichDocument, style: Option<MarkdownStyle>) -> Vec<ShapedBlockSpec> {
    document
        .blocks()
        .iter()
        .map(|block| ShapedBlockSpec {
            display: block.display.clone(),
            role: style.map_or(block.role, |style| match block.kind {
                RichBlockKind::Heading { level } => {
                    style.headings[usize::from(level.clamp(1, 4) - 1)]
                }
                RichBlockKind::Paragraph => style.body,
                RichBlockKind::Bullet => style.bullet,
                RichBlockKind::Code => style.code,
                RichBlockKind::Diff { .. } => block.role,
            }),
            kind: block.kind,
            gap_after: true,
            extras: decorated::BlockExtras {
                decoration: block.decoration.clone(),
                inline: block.inline_code.clone(),
                inline_styles: block.inline_styles.clone(),
                image: None,
            },
        })
        .collect()
}

fn shape_block_sequence(
    host: &mut dyn TextSurfaceHost,
    text: &str,
    specs: &[ShapedBlockSpec],
    width: Option<f32>,
    style: &ReaderPreferences,
) -> Paragraph {
    let units: Vec<_> = text.encode_utf16().collect();
    let mut result = Paragraph {
        lines: vec![],
        height: 0.,
        width: 0.,
        default_line_height: 0.,
        fonts: vec![],
        utf16_len: units.len(),
    };
    let has_gutter = specs
        .iter()
        .any(|block| matches!(block.kind, RichBlockKind::Code | RichBlockKind::Diff { .. }));
    let has_diff = specs
        .iter()
        .any(|block| matches!(block.kind, RichBlockKind::Diff { .. }));
    let profile = style.profile.as_deref().filter(|_| !has_diff);
    let decorations = style.decorations.as_deref();
    let scale = host.type_scale();
    // The detailed reader follows native Markdown's unnumbered code surface.
    let code_gutter = if has_gutter && profile.is_none() {
        let number_w = host
            .shape_surface(
                &line_number_sample_str(text),
                proposal::TextRole::UiCaption,
                None,
            )
            .width;
        let diff_signifier_w = if has_diff {
            host.shape_surface("−", proposal::TextRole::UiCaption, None)
                .width
                + f64::from(tekes_ui_tokens::Spacing::Tight.value() * host.type_scale())
        } else {
            0.0
        };
        number_w
            + diff_signifier_w
            + f64::from(
                proposal::metric("spacing", "space-relaxed").unwrap_or(12.) * host.type_scale(),
            )
    } else {
        0.
    };
    let mut byte_offset = 0;
    let mut y = 0.;
    let mut table_run: Option<(usize, Vec<f64>)> = None;
    for (index, block) in specs.iter().enumerate() {
        let end = specs
            .get(index + 1)
            .map_or(result.utf16_len, |next| next.display.start);
        let value = String::from_utf16(&units[block.display.start..end])
            .expect("validated block boundaries");
        let gutter = if matches!(block.kind, RichBlockKind::Code | RichBlockKind::Diff { .. }) {
            code_gutter
        } else {
            0.
        };
        let (mut inset, mut vertical) = match (profile, block.kind) {
            (Some(profile), RichBlockKind::Code) => (
                f64::from(profile.code_inset_horizontal * scale),
                f64::from(profile.code_inset_vertical * scale),
            ),
            _ => {
                let inset = f64::from(code_inset(block.kind, style.roles.code_inset));
                (inset, inset)
            }
        };
        let mut leading = 0.;
        let mut top_only_padding = 0.0_f64;
        if let Some(d) = decorations {
            match block.extras.decoration {
                Decoration::Quote => leading = d.quote_leading_indent * scale,
                Decoration::Header => {
                    leading = d.code_header_leading_inset * scale;
                    if specs
                        .get(index + 1)
                        .is_some_and(|next| next.kind == RichBlockKind::Code)
                    {
                        top_only_padding = f64::from(decorated::code_header_top_padding(scale));
                    }
                }
                Decoration::List { depth, .. } => {
                    leading = depth as f32 * d.list_indent_step * scale
                }
                Decoration::Table { .. } => {
                    inset = f64::from(d.table_cell_padding_horizontal * scale);
                    vertical = f64::from(d.table_cell_padding_vertical * scale);
                }
                Decoration::Image(_) => {
                    if let Some(size) = block.extras.image {
                        let size = d.image_size(size, width.unwrap_or(f32::INFINITY), scale);
                        y += f64::from(size.height);
                        result.width = result.width.max(f64::from(size.width));
                    }
                }
                _ => {}
            }
        }
        y += vertical + top_only_padding;
        let text_offset = gutter + inset + f64::from(leading);
        let available = width.map(|w| (w - text_offset as f32 - inset as f32).max(0.));
        if matches!(block.extras.decoration, Decoration::Table { .. }) {
            if table_run
                .as_ref()
                .is_none_or(|(end_idx, _)| index >= *end_idx)
                && let (Some(profile), Some(d)) = (profile, decorations)
            {
                table_run = Some(decorated::table_column_widths(
                    host, &units, specs, index, available, profile, d,
                ));
            }
        } else {
            table_run = None;
        }
        let table_columns = table_run.as_ref().map(|(_, cols)| cols.as_slice());
        let paragraph = if let Some(profile) = profile {
            decorated::shape(
                host,
                &value,
                block,
                available,
                profile,
                decorations,
                table_columns,
            )
        } else {
            host.shape_surface(&value, block.role, available)
        };
        result.default_line_height = result
            .default_line_height
            .max(paragraph.default_line_height);
        for font in &paragraph.fonts {
            if result.font(font.key).is_none() {
                result.fonts.push(font.clone());
            }
        }
        let mut pushed_for_block = 0usize;
        for line in &paragraph.lines {
            // A block-final hard break is already represented by the preceding
            // line. Its synthetic trailing empty line belongs to the next block.
            if index + 1 < specs.len()
                && line.utf16.is_empty()
                && line.utf16.start == end - block.display.start
            {
                continue;
            }
            let mut line = line.clone();
            line.index = result.lines.len();
            line.top += y;
            line.baseline_y += y;
            line.utf16.start += block.display.start;
            line.utf16.end += block.display.start;
            line.bytes.start += byte_offset;
            line.bytes.end += byte_offset;
            line.width += text_offset;
            line.width_trimmed += text_offset;
            for (caret, x) in &mut line.carets {
                *caret += block.display.start;
                *x += text_offset;
            }
            for grapheme in &mut line.graphemes {
                grapheme.start += block.display.start;
                grapheme.end += block.display.start;
                grapheme.x_start += text_offset;
                grapheme.x_end += text_offset;
            }
            for run in &mut line.runs {
                run.utf16.start += block.display.start;
                run.utf16.end += block.display.start;
                for glyph in &mut run.glyphs {
                    glyph.x += text_offset;
                    glyph.utf16_index += block.display.start;
                    glyph.cluster_utf16.start += block.display.start;
                    glyph.cluster_utf16.end += block.display.start;
                }
            }
            result.width = result.width.max(line.width + inset);
            result.lines.push(line);
            pushed_for_block += 1;
        }
        if block.display.is_empty() && pushed_for_block == 0 {
            let line_height = paragraph
                .lines
                .first()
                .map_or(paragraph.default_line_height, |l| l.height)
                .max(paragraph.default_line_height);
            let ascent = paragraph
                .lines
                .first()
                .map_or(line_height * 0.8, |l| l.ascent);
            let descent = paragraph
                .lines
                .first()
                .map_or(line_height - ascent, |l| l.descent);
            result.lines.push(tekes_ui_text::Line {
                index: result.lines.len(),
                utf16: block.display.start..block.display.start,
                bytes: byte_offset..byte_offset,
                ascent,
                descent,
                leading: (line_height - ascent - descent).max(0.),
                height: line_height,
                top: y,
                baseline_y: y + ascent,
                width: text_offset,
                width_trimmed: text_offset,
                runs: Vec::new(),
                carets: vec![(block.display.start, text_offset)],
                graphemes: Vec::new(),
                has_newline: false,
            });
            result.width = result.width.max(text_offset + inset);
        }
        y = result.lines.last().map_or(y, |line| line.top + line.height) + vertical;
        if index + 1 < specs.len() && block.gap_after {
            let is_diff_pair = matches!(block.kind, RichBlockKind::Diff { .. })
                && matches!(specs[index + 1].kind, RichBlockKind::Diff { .. });
            y += if let Some(profile) = profile {
                let next = specs[index + 1].kind;
                let gap = if block.kind == RichBlockKind::Bullet && next == RichBlockKind::Bullet {
                    profile.list_item_gap
                } else if let Some(d) = decorations {
                    d.gap(profile, block, &specs[index + 1])
                } else {
                    profile
                        .block(block.kind)
                        .below
                        .max(profile.block(next).above)
                };
                f64::from(gap * scale)
            } else if is_diff_pair {
                tekes_ui_tokens::Spacing::Micro.value() as f64 * f64::from(host.type_scale())
            } else {
                f64::from(style.roles.block_gap)
            };
        }
        byte_offset += value.len();
    }
    result.height = y.max(result.default_line_height);
    result
}

// Match the existing CodeBlockView surface inset; it is part of text geometry.
fn code_inset(kind: RichBlockKind, inset: impl Into<f32>) -> f32 {
    if kind == RichBlockKind::Code {
        inset.into()
    } else {
        0.
    }
}

// Actual host typography measures the decoration; it never enters copy/ranges.
fn line_number_sample_str(text: &str) -> String {
    "0".repeat(text.lines().count().max(1).to_string().len())
}

// A line-end and the next line's start can share a UTF16 index. The native
// firstRect start must use Paragraph::caret_rect's downstream-line affinity,
// while retaining both original coordinates for a preceding line's range end.
pub(super) fn order_document_carets(carets: &mut [(usize, Rect)]) {
    carets.sort_by(|(ai, a), (bi, b)| ai.cmp(bi).then_with(|| b.min_y().total_cmp(&a.min_y())));
}

pub(super) fn block_geometry_for_ranges(
    surface: &TextSurface,
    ranges: &[(Range<usize>, RichBlockKind)],
    inset: f32,
) -> Vec<RichBlockGeometry> {
    let Some(paragraph) = surface
        .paragraph
        .as_ref()
        .filter(|_| surface.shaped == surface.input.text)
    else {
        return Vec::new();
    };
    let origin = surface.origin();
    ranges
        .iter()
        .enumerate()
        .filter_map(|(index, (display, kind))| {
            let lines = block_lines(&paragraph.lines, display);
            let first = lines.first()?;
            let last = lines.last()?;
            let inset = code_inset(*kind, inset);
            let frame = Rect::new(
                origin.x,
                origin.y + first.top as f32 - inset,
                surface.inner.size.width,
                (last.top + last.height - first.top) as f32 + 2. * inset,
            );
            Some(RichBlockGeometry {
                index,
                display: display.clone(),
                frame,
                visible: surface
                    .visible_frame()
                    .and_then(|clip| clip.intersection(&frame)),
            })
        })
        .collect()
}

pub(super) fn surface_link_rects(surface: &TextSurface, display: &Range<usize>) -> Vec<Rect> {
    let Some(p) = surface
        .paragraph
        .as_ref()
        .filter(|_| surface.shaped == surface.input.text)
    else {
        return Vec::new();
    };
    let origin = surface.origin();
    p.selection_rects(
        display.clone(),
        Rect::new(0., 0., surface.inner.size.width, p.height as f32),
    )
    .into_iter()
    .filter_map(|r| {
        surface.visible_frame().and_then(|clip| {
            clip.intersection(&Rect::new(
                r.min_x() + origin.x,
                r.min_y() + origin.y,
                r.size.width,
                r.size.height,
            ))
        })
    })
    .collect()
}

pub(super) fn paint_code_surfaces(
    s: &mut Scene,
    t: &mut dyn ButtonTextRenderer,
    theme: ContentTheme,
    geometry: &[RichBlockGeometry],
    style: Option<(Rgba, f32)>,
    kind_at: impl Fn(usize) -> RichBlockKind,
) {
    for block in geometry {
        if kind_at(block.index) == RichBlockKind::Code
            && let Some(visible) = block.visible
        {
            s.push_clip(visible);
            if let Some((fill, radius)) = style {
                let scale = t.text_surface_host().map_or(1., |host| host.type_scale());
                s.push_quad(
                    tekes_ui_scene::Quad::new(block.frame, fill).with_corner_radius(radius * scale),
                );
            } else {
                crate::paint::surface_kind_at_scale(
                    s,
                    block.frame,
                    theme.palette,
                    crate::paint::SurfaceKind::Code,
                    t.backing_scale(),
                );
            }
            s.pop_clip();
        }
    }
}

pub(super) fn paint_code_line_numbers(
    s: &mut Scene,
    t: &mut dyn ButtonTextRenderer,
    surface: &TextSurface,
    clip: Rect,
    theme: ContentTheme,
    blocks: &[(Range<usize>, RichBlockKind)],
    inset: u8,
) {
    paint_code_line_numbers_with_reveal(s, t, surface, clip, theme, blocks, inset, None);
}

#[allow(clippy::too_many_arguments)]
fn paint_code_line_numbers_with_reveal(
    s: &mut Scene,
    t: &mut dyn ButtonTextRenderer,
    surface: &TextSurface,
    clip: Rect,
    theme: ContentTheme,
    blocks: &[(Range<usize>, RichBlockKind)],
    inset: u8,
    reveal: Option<&text_reveal::RevealFrame>,
) {
    if blocks.is_empty() {
        return;
    }
    let Some(content_clip) = surface
        .visible_frame()
        .and_then(|vf| vf.intersection(&clip))
    else {
        return;
    };
    let Some(paragraph) = surface.paragraph.as_ref() else {
        return;
    };
    let origin = surface.origin();
    let caption = proposal::TextRole::UiCaption;
    let sample = line_number_sample_str(&surface.input.text);
    let gutter = if let Some(host) = t.text_surface_host() {
        host.shape_surface(&sample, caption, None).width as f32
    } else {
        t.measure(&sample, caption, f32::MAX).width
    };
    let has_diff = blocks
        .iter()
        .any(|(_, kind)| matches!(kind, RichBlockKind::Diff { .. }));
    let (signifier_w, signifier_gap) = if has_diff {
        let type_scale = t
            .text_surface_host()
            .map_or(1.0, |host| host.type_scale())
            .max(0.0);
        let w = if let Some(host) = t.text_surface_host() {
            host.shape_surface("−", caption, None).width as f32
        } else {
            t.measure("−", caption, f32::MAX).width
        };
        (w, tekes_ui_tokens::Spacing::Tight.value() * type_scale)
    } else {
        (0.0, 0.0)
    };
    let gutter_ink = tekes_ui_tokens::surface_palette::resolve_surface(
        theme.palette,
        "code",
        "action-quiet",
        "disabled",
    )
    .expect("code gutter Surface ink")
    .text;
    let mut number = 1usize;
    for (display, kind) in blocks {
        if !matches!(kind, RichBlockKind::Code | RichBlockKind::Diff { .. }) {
            continue;
        }
        if *kind == RichBlockKind::Code {
            number = 1;
        }
        if display.is_empty() {
            continue;
        }
        let mut first = true;
        for line in block_lines(&paragraph.lines, display) {
            if first {
                let frame = Rect::new(
                    origin.x + code_inset(*kind, inset),
                    origin.y + line.top as f32,
                    gutter,
                    line.height as f32,
                );
                if let Some(visible) = frame.intersection(&content_clip) {
                    let line_alpha = reveal.map_or(1.0, |r| r.opacity_for_range(&line.utf16));
                    let faded_gutter_ink =
                        gutter_ink.with_alpha((gutter_ink.a * line_alpha).clamp(0.0, 1.0));
                    let label = number.to_string();
                    s.push_clip(visible);
                    if let Some(host) = t.text_surface_host() {
                        let num_para = host.shape_surface(&label, caption, None);
                        let num_origin = num_para.origin_in(frame, true);
                        host.push_visible(s, &num_para, num_origin, faded_gutter_ink, visible);
                    } else {
                        t.draw(
                            s,
                            &label,
                            caption,
                            frame,
                            ButtonTextAlign::Leading,
                            faded_gutter_ink,
                        );
                    }
                    s.pop_clip();
                }
                if let RichBlockKind::Diff { kind: diff_kind } = *kind
                    && let Some((prefix, ink_token)) = match diff_kind {
                        crate::extended::DiffKind::Added => Some(("+", "status-succeeded")),
                        crate::extended::DiffKind::Removed => Some(("−", "status-failed")),
                        crate::extended::DiffKind::Equal => None,
                    }
                {
                    let signifier_frame = Rect::new(
                        frame.max_x() + signifier_gap,
                        frame.min_y(),
                        signifier_w,
                        frame.size.height,
                    );
                    if let Some(visible) = signifier_frame.intersection(&content_clip)
                        && let Some(signifier_ink) = theme.palette.color(ink_token)
                    {
                        let line_alpha = reveal.map_or(1.0, |r| r.opacity_for_range(&line.utf16));
                        let signifier_ink = signifier_ink
                            .with_alpha((signifier_ink.a * line_alpha).clamp(0.0, 1.0));
                        s.push_clip(visible);
                        if let Some(host) = t.text_surface_host() {
                            let sig_para = host.shape_surface(prefix, caption, None);
                            let sig_origin = sig_para.origin_in(signifier_frame, true);
                            host.push_visible(s, &sig_para, sig_origin, signifier_ink, visible);
                        } else {
                            t.draw(
                                s,
                                prefix,
                                caption,
                                signifier_frame,
                                ButtonTextAlign::Leading,
                                signifier_ink,
                            );
                        }
                        s.pop_clip();
                    }
                }
                number += 1;
            }
            first = line.has_newline;
        }
    }
}

pub(super) fn paint_link_underlines<'a>(
    s: &mut Scene,
    surface: &TextSurface,
    clip: Rect,
    theme: ContentTheme,
    displays: impl IntoIterator<Item = &'a Range<usize>>,
) {
    paint_link_underlines_with_reveal(s, surface, clip, theme, displays, None);
}

fn paint_link_underlines_with_reveal<'a>(
    s: &mut Scene,
    surface: &TextSurface,
    clip: Rect,
    theme: ContentTheme,
    displays: impl IntoIterator<Item = &'a Range<usize>>,
    reveal: Option<&text_reveal::RevealFrame>,
) {
    let mut style: Option<(Rgba, f32)> = None;
    for display in displays {
        let alpha = reveal.map_or(1.0, |r| r.opacity_for_range(display));
        for rect in surface_link_rects(surface, display) {
            let (ink, rule) = *style.get_or_insert_with(|| {
                let ink = tekes_ui_tokens::surface_palette::resolve_surface(
                    theme.palette,
                    theme.surface(),
                    "link",
                    "rest",
                )
                .expect("validated inline Link Surface")
                .text;
                let rule =
                    proposal::metric("stroke", "stroke-rule").expect("Link underline stroke");
                (ink, rule)
            });
            let ink = ink.with_alpha((ink.a * alpha).clamp(0.0, 1.0));
            s.push_clip(clip);
            let thickness = rule.min(rect.size.height);
            s.push_quad(tekes_ui_scene::Quad::new(
                Rect::new(
                    rect.min_x(),
                    rect.max_y() - thickness,
                    rect.size.width,
                    thickness,
                ),
                ink,
            ));
            s.pop_clip();
        }
    }
}

fn paint_strikethrough_lines_with_reveal(
    s: &mut Scene,
    surface: &TextSurface,
    clip: Rect,
    theme: ContentTheme,
    blocks: &[RichBlock],
    reveal: Option<&text_reveal::RevealFrame>,
) {
    let mut style: Option<(Rgba, f32)> = None;
    for block in blocks {
        let mut ranges: Vec<Range<usize>> = block
            .inline_styles
            .iter()
            .filter(|span| span.style.strikethrough && !span.range.is_empty())
            .map(|span| {
                block.display.start + span.range.start..block.display.start + span.range.end
            })
            .collect();
        if ranges.is_empty() {
            continue;
        }
        ranges.sort_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
        for r in ranges {
            if let Some(last) = merged.last_mut()
                && r.start <= last.end
            {
                last.end = last.end.max(r.end);
            } else {
                merged.push(r);
            }
        }
        for display in merged {
            let alpha = reveal.map_or(1.0, |r| r.opacity_for_range(&display));
            for rect in surface_link_rects(surface, &display) {
                let (ink, rule) = *style.get_or_insert_with(|| {
                    let ink = tekes_ui_tokens::surface_palette::resolve_surface(
                        theme.palette,
                        theme.surface(),
                        "content",
                        "rest",
                    )
                    .expect("validated inline content Surface")
                    .text;
                    let rule =
                        proposal::metric("stroke", "stroke-rule").expect("Strikethrough stroke");
                    (ink, rule)
                });
                let ink = ink.with_alpha((ink.a * alpha).clamp(0.0, 1.0));
                s.push_clip(clip);
                let thickness = rule.min(rect.size.height);
                let y = rect.min_y() + (rect.size.height - thickness) * 0.52;
                s.push_quad(tekes_ui_scene::Quad::new(
                    Rect::new(rect.min_x(), y, rect.size.width, thickness),
                    ink,
                ));
                s.pop_clip();
            }
        }
    }
}

pub(super) fn link_semantic_parts(
    surface: &TextSurface,
    links: &[RichLink],
    base: usize,
) -> Vec<SemanticPart> {
    links
        .iter()
        .enumerate()
        .flat_map(|(index, link)| {
            let mut semantics = ContentSemantics::new(ContentRole::Link, &link.target);
            semantics.value = Some(link.target.clone());
            surface_link_rects(surface, &link.display)
                .into_iter()
                .reduce(|a, b| {
                    Rect::new(
                        a.min_x().min(b.min_x()),
                        a.min_y().min(b.min_y()),
                        a.max_x().max(b.max_x()) - a.min_x().min(b.min_x()),
                        a.max_y().max(b.max_y()) - a.min_y().min(b.min_y()),
                    )
                })
                .map(|frame| SemanticPart {
                    index: base + index,
                    frame,
                    focused: false,
                    semantics,
                })
                .into_iter()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tekes_ui_scene::FontKey;
    use tekes_ui_text::{FontInfo, Line, ShapedGlyph, ShapedRun};
    use tekes_ui_tokens::{Palette, Theme};

    struct RecordingTextHost {
        type_scale: f32,
        shaped_inputs: Vec<(String, proposal::TextRole)>,
        pushed: Vec<(Point, Rgba, Rect, usize)>,
        fallback_draws: Vec<(String, Rect)>,
    }

    impl RecordingTextHost {
        fn new(type_scale: f32) -> Self {
            Self {
                type_scale,
                shaped_inputs: Vec::new(),
                pushed: Vec::new(),
                fallback_draws: Vec::new(),
            }
        }
    }

    impl ButtonTextRenderer for RecordingTextHost {
        fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
            Some(self)
        }
        fn measure(&mut self, s: &str, r: proposal::TextRole, w: f32) -> Size {
            Size::new(
                (s.chars().count() as f32 * 8. * self.type_scale).min(w),
                r.style().line_height * self.type_scale,
            )
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            s: &str,
            _: proposal::TextRole,
            r: Rect,
            _: ButtonTextAlign,
            _: Rgba,
        ) {
            self.fallback_draws.push((s.to_owned(), r));
        }
    }

    impl TextSurfaceHost for RecordingTextHost {
        fn type_scale(&self) -> f32 {
            self.type_scale
        }
        fn shape_surface(
            &mut self,
            text: &str,
            role: proposal::TextRole,
            _width: Option<f32>,
        ) -> Rc<Paragraph> {
            self.shaped_inputs.push((text.to_owned(), role));
            let line_height = f64::from(role.style().line_height * self.type_scale);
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
                let len_utf16 = segment.encode_utf16().count();
                let end_utf16 = utf16 + len_utf16;
                let end_byte = byte + segment.len();
                let mut glyphs = Vec::new();
                let mut carets = Vec::new();
                let mut x = 0.0;
                let mut cur_u16 = utf16;
                for ch in segment.chars() {
                    carets.push((cur_u16, x));
                    if ch != '\n' {
                        glyphs.push(ShapedGlyph {
                            id: ch as u16,
                            x,
                            y: 0.0,
                            utf16_index: cur_u16,
                            cluster_utf16: cur_u16..cur_u16 + ch.len_utf16(),
                        });
                        x += 8.0 * f64::from(self.type_scale);
                    }
                    cur_u16 += ch.len_utf16();
                }
                carets.push((end_utf16, x));
                max_w = max_w.max(x);
                lines.push(Line {
                    index: lines.len(),
                    utf16: utf16..end_utf16,
                    bytes: byte..end_byte,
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
                            utf16: utf16..end_utf16,
                            glyphs,
                        }]
                    },
                    carets,
                    graphemes: Vec::new(),
                    has_newline: has_nl,
                });
                y += line_height;
                utf16 = end_utf16;
                byte = end_byte;
            }
            if text.ends_with('\n') {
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
                    post_script_name: "TestFont".into(),
                    size: f64::from(role.style().size * self.type_scale),
                    is_color: false,
                }],
                utf16_len: text.encode_utf16().count(),
            })
        }
    }

    impl TextSurfaceTextRenderer for RecordingTextHost {
        fn push_visible(
            &mut self,
            _: &mut Scene,
            paragraph: &Paragraph,
            origin: Point,
            color: Rgba,
            clip: Rect,
        ) {
            let glyphs = paragraph
                .lines
                .iter()
                .flat_map(|l| l.runs.iter())
                .map(|r| r.glyphs.len())
                .sum();
            self.pushed.push((origin, color, clip, glyphs));
        }
    }

    #[test]
    fn code_line_numbers_clip_to_visible_frame_and_follow_type_scale() {
        let code = (1..=12)
            .map(|i| format!("let v{i} = {i};"))
            .collect::<Vec<_>>()
            .join("\n");
        let doc = RichDocument::from_markdown(&format!("```rust\n{code}\n```"));
        let mut rich = RichContent::new("scrolled", 1, doc).unwrap();
        rich.field.viewport = TextViewport::Fixed(80.);
        rich.field
            .surface
            .scroll
            .set_scroll_policy(crate::ScrollPolicy::Disabled, crate::ScrollPolicy::Auto);
        let mut host = RecordingTextHost::new(2.0);
        let frame = Rect::new(10., 100., 280., 80.);
        // Ancestor clip is intentionally larger than frame to verify line
        // numbers clip against `visible_frame()` rather than `c` alone.
        let ancestor = Rect::new(0., 0., 400., 400.);
        rich.arrange(&mut host, frame, ancestor);
        assert_eq!(rich.field.surface.visible_frame(), Some(frame));
        // Line numbers are shaped via `shape_document` only once during shape,
        // and scrolled lines above `frame.min_y()` must be clipped to `frame`.
        let gutter_shapes = host
            .shaped_inputs
            .iter()
            .filter(|(s, r)| s == "00" && *r == proposal::TextRole::UiCaption)
            .count();
        assert_eq!(gutter_shapes, 1);

        rich.field.surface.scroll.scroll_by(0., 80.);
        host.pushed.clear();
        host.shaped_inputs.clear();
        let mut scene = Scene::new();
        rich.paint(
            &mut scene,
            &mut host,
            frame,
            ancestor,
            Palette::from(Theme::LIGHT).into(),
        );
        assert!(host.fallback_draws.is_empty());
        let caption_draws: Vec<_> = host
            .pushed
            .iter()
            .filter(|(_, _, clip, glyphs)| *glyphs > 0 && clip.size.width < 100.)
            .collect();
        assert!(!caption_draws.is_empty());
        let expected_gutter_ink = tekes_ui_tokens::surface_palette::resolve_surface(
            Palette::from(Theme::LIGHT),
            "code",
            "action-quiet",
            "disabled",
        )
        .unwrap()
        .text;
        for (_, color, clip, _) in caption_draws {
            assert_eq!(*color, expected_gutter_ink);
            assert!(
                clip.min_y() >= frame.min_y() && clip.max_y() <= frame.max_y(),
                "line number clip {clip:?} escaped RichContent frame {frame:?}"
            );
        }
    }

    #[test]
    fn empty_code_blocks_match_between_middle_and_end_and_paint_cache_reuses_batches() {
        let mut host = RecordingTextHost::new(1.0);
        let middle_doc = RichDocument::from_markdown("```rust\n```\n\nafter");
        let end_doc = RichDocument::from_markdown("before\n\n```rust\n```");
        let mut mid = RichContent::new("mid", 1, middle_doc).unwrap();
        let mut end = RichContent::new("end", 1, end_doc).unwrap();
        let frame = Rect::new(0., 0., 240., 200.);
        mid.arrange(&mut host, frame, frame);
        end.arrange(&mut host, frame, frame);
        let mid_geom = mid.block_geometry();
        let end_geom = end.block_geometry();
        assert_eq!(mid_geom.len(), 2);
        assert_eq!(end_geom.len(), 2);
        assert!(
            (mid_geom[0].frame.size.height - end_geom[1].frame.size.height).abs() < 0.01,
            "middle {:?} vs end {:?}",
            mid_geom[0].frame,
            end_geom[1].frame
        );
        host.shaped_inputs.clear();
        mid.paint(
            &mut Scene::new(),
            &mut host,
            frame,
            frame,
            Palette::from(Theme::LIGHT).into(),
        );
        end.paint(
            &mut Scene::new(),
            &mut host,
            frame,
            frame,
            Palette::from(Theme::LIGHT).into(),
        );
        assert!(
            !host.shaped_inputs.iter().any(|(s, _)| s == "1"),
            "empty code blocks must not paint fake line number 1"
        );

        let mixed =
            RichDocument::from_markdown("```rust\nlet x = \"hi\"; // note\nlet y = 1;\n```");
        let mut cached = RichContent::new("cached", 1, mixed).unwrap();
        cached.arrange(&mut host, frame, frame);
        cached.paint(
            &mut Scene::new(),
            &mut host,
            frame,
            frame,
            Palette::from(Theme::LIGHT).into(),
        );
        let first_cache_ptr = cached.paint_cache.as_ref().unwrap().batches.as_ptr();
        let first_batches = cached.paint_cache.as_ref().unwrap().batches.len();
        #[cfg(feature = "syntax-highlighting")]
        assert!(first_batches >= 5);
        #[cfg(not(feature = "syntax-highlighting"))]
        assert!(cached.paint_cache.as_ref().unwrap().plain && first_batches == 0);
        cached.paint(
            &mut Scene::new(),
            &mut host,
            frame,
            frame,
            Palette::from(Theme::DARK).into(),
        );
        assert_eq!(
            cached.paint_cache.as_ref().unwrap().batches.as_ptr(),
            first_cache_ptr
        );
    }

    #[test]
    fn opted_in_reader_reflows_existing_text_without_changing_plain_readers() {
        let doc = RichDocument::from_markdown("# Title\n\nBody\n\n```\ncode\n```");
        let mut plain = RichContent::new("plain", 1, doc.clone()).unwrap();
        let mut reader = RichContent::new("reader", 1, doc.clone())
            .unwrap()
            .with_markdown_preferences();
        let frame = Rect::new(0., 0., 320., 400.);
        let mut host = RecordingTextHost::new(1.);
        reader.arrange(&mut host, frame, frame);
        reader.field.set_selection(8, 2);
        let before = reader.block_geometry();
        let version = reader.version();
        host.shaped_inputs.clear();
        set_markdown_style(MarkdownStyle {
            headings: [proposal::TextRole::UiLabel; 4],
            block_gap: 4,
            code_inset: 2,
            ..MarkdownStyle::default()
        });
        reader.arrange(&mut host, frame, frame);
        let after = reader.block_geometry();
        assert!(
            host.shaped_inputs
                .iter()
                .any(|(s, r)| s.starts_with("Title") && *r == proposal::TextRole::UiLabel)
        );
        assert_eq!(after[1].frame.min_y() - after[0].frame.max_y(), 4.);
        assert_eq!(
            before[2].frame.size.height - after[2].frame.size.height,
            20.
        );
        assert_eq!(reader.document(), &doc);
        assert_eq!(reader.version(), version);
        let input = reader.field.surface.input();
        assert_eq!((input.anchor(), input.caret()), (8, 2));
        plain.arrange(&mut host, frame, frame);
        assert_eq!(plain.block_geometry(), before);
        set_markdown_style(MarkdownStyle::default());
        reader.arrange(&mut host, frame, frame);
        assert_eq!(reader.block_geometry(), before);
    }

    #[test]
    fn diff_blocks_use_micro_line_gap_and_code_blocks_use_relaxed_inset() {
        for scale in [1.0, 2.0] {
            let mut host = RecordingTextHost::new(scale);
            let diff = RichDocument::from_diff(&crate::extended::DiffView::between(
                "same\nold",
                "same\nnew",
            ));
            let mut rich = RichContent::new("diff", 1, diff).unwrap();
            let frame = Rect::new(0., 0., 320., 240.);
            rich.arrange(&mut host, frame, frame);
            let geom = rich.block_geometry();
            assert!(geom.len() >= 2);
            let gap = geom[1].frame.min_y() - geom[0].frame.max_y();
            assert!(
                (gap - 2.0 * scale).abs() < 0.01,
                "expected 2.0 * {scale} inter-diff gap, got {gap}"
            );
        }
        assert_eq!(
            code_inset(RichBlockKind::Code, MarkdownStyle::default().code_inset),
            12.0
        );
    }

    #[test]
    fn rich_content_emits_tight_text_and_link_cursor_regions_even_with_panel_content() {
        const ROOT: ComponentId = ComponentId(700);
        const RICH: ComponentId = ComponentId(701);
        const PANEL: ComponentId = ComponentId(702);
        let doc = RichDocument::from_styled_markdown("Visit jalan.net now");
        let panel = Content::new(
            PANEL,
            PanelContent::new(Content::new(ComponentId(703), TextContent::new("composer")))
                .unwrap(),
        );
        let rich = Content::new(RICH, RichContent::new("cursor-doc", 1, doc).unwrap());
        let mut host = ContentHost::new(Content::new(
            ROOT,
            StackContent::vertical(8.0, vec![rich, panel]),
        ))
        .unwrap();
        let mut text = RecordingTextHost::new(1.0);
        let bounds = Rect::new(0., 0., 400., 200.);
        host.render(
            &mut Scene::new(),
            &mut text,
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();

        let text_regions = host.text_cursor_regions();
        assert!(
            !text_regions.is_empty(),
            "IBeam regions must work even when PanelContent is in the same host"
        );
        assert!(
            text_regions.iter().all(|r| r.size.width < 380.0),
            "RichContent IBeam rects must tightly bound line text, got {text_regions:?}"
        );
        let hand_regions = host.pointer_hand_cursor_regions();
        assert!(
            !hand_regions.is_empty(),
            "autolinked domain must emit PointingHand cursor region"
        );

        // Plain non-drag click opens the link on pointer-up.
        let link_pt = hand_regions[0].center();
        let down = PointerEvent {
            phase: PointerPhase::Down,
            position: link_pt,
            button: Some(PointerButton::Primary),
            click_count: 1,
            modifiers: InputModifiers::default(),
        };
        let up = PointerEvent {
            phase: PointerPhase::Up,
            ..down
        };
        let _ = host.event(&ContentEvent::Pointer(down));
        let _ = host.event(&ContentEvent::Pointer(up));
        let actions = host
            .get_mut(RICH)
            .unwrap()
            .component_mut::<RichContent>()
            .unwrap()
            .drain_link_actions();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].target, "https://jalan.net");

        // Dragging past threshold cancels link click and selects text instead.
        let _ = host.event(&ContentEvent::Pointer(down));
        let drag = PointerEvent {
            phase: PointerPhase::Drag,
            position: Point::new(link_pt.x + 25.0, link_pt.y),
            ..down
        };
        let drag_up = PointerEvent {
            phase: PointerPhase::Up,
            position: drag.position,
            ..down
        };
        let _ = host.event(&ContentEvent::Pointer(drag));
        let _ = host.event(&ContentEvent::Pointer(drag_up));
        let drag_actions = host
            .get_mut(RICH)
            .unwrap()
            .component_mut::<RichContent>()
            .unwrap()
            .drain_link_actions();
        assert!(
            drag_actions.is_empty(),
            "dragging across a link must not trigger navigation"
        );
    }
}
