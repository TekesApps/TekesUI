//! Immutable, source-mapped projection for the bounded public rich-document models.
//!
//! The immutable source is retained exactly; display line endings follow TextInput
//! normalization (`CRLF` and lone `CR` become one `LF`). Markdown syntax that is
//! not rendered (heading/fence delimiters and link targets) is omitted from `text()`. Bullets gain a display `• ` prefix. Blocks are joined
//! with a display LF; that synthetic separator maps to the preceding block's source
//! end. Paragraph source line breaks collapsed to spaces and code line breaks
//! normalized to LF map to their original source interval. Inline links support
//! only simple `[label](target)` forms; nested, escaped, inline-code, malformed, or
//! whitespace-target forms remain literal. Targets are reported as data only.
//!
//! Range APIs use UTF-16 offsets. Endpoints must be Unicode grapheme boundaries.
//! For a non-empty range, starts map toward visible text on the right and ends
//! toward visible text on the left. Thus a selection spanning omitted syntax maps
//! to the displayed content around it. A zero-length caret uses the right-side
//! policy. If omitted syntax would reverse a source range's mapped endpoints, the
//! result collapses at the right-side start. A display caret at document end maps
//! to the last visible source end (before trailing omitted syntax); a source caret
//! at source end maps to display end.
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;
mod styled;
pub(super) use styled::Decoration;

use crate::extended::{CodeBlock, DiffKind, DiffView, MarkdownBlock};
use tekes_ui_tokens::proposal::TextRole;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RichBlockKind {
    Heading { level: u8 },
    Paragraph,
    Bullet,
    Code,
    Diff { kind: DiffKind },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct InlineStyleFlags {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
}

impl InlineStyleFlags {
    fn is_empty(self) -> bool {
        !self.bold && !self.italic && !self.strikethrough
    }

    fn merged(self, other: Self) -> Self {
        Self {
            bold: self.bold || other.bold,
            italic: self.italic || other.italic,
            strikethrough: self.strikethrough || other.strikethrough,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RichInlineSpan {
    pub range: Range<usize>,
    pub style: InlineStyleFlags,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RichBlock {
    pub(super) decoration: Decoration,
    /// Local display UTF-16 ranges, with delimiters removed.
    pub(super) inline_code: Vec<Range<usize>>,
    /// Local display UTF-16 ranges for inline bold, italic, and strikethrough.
    pub(super) inline_styles: Vec<RichInlineSpan>,
    pub(super) display: Range<usize>,
    pub(super) source: Range<usize>,
    pub(super) role: TextRole,
    pub(super) kind: RichBlockKind,
    pub(super) language: Option<String>,
}
impl RichBlock {
    pub fn display(&self) -> Range<usize> {
        self.display.clone()
    }
    pub fn source(&self) -> Range<usize> {
        self.source.clone()
    }
    pub fn role(&self) -> TextRole {
        self.role
    }
    pub fn kind(&self) -> RichBlockKind {
        self.kind
    }
    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichLink {
    pub(super) display: Range<usize>,
    pub(super) source: Range<usize>,
    pub(super) target: String,
}
impl RichLink {
    pub fn display(&self) -> Range<usize> {
        self.display.clone()
    }
    pub fn source(&self) -> Range<usize> {
        self.source.clone()
    }
    pub fn target(&self) -> &str {
        &self.target
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MapSpan {
    source: Range<usize>,
    display: Range<usize>,
}

/// Complete original source and one flattened, selectable display projection.
/// Construction is bounded to existing Markdown/CodeBlock/DiffView models.
#[derive(Clone, Debug, PartialEq)]
pub struct RichDocument {
    pub(super) source: String,
    pub(super) text: String,
    pub(super) blocks: Vec<RichBlock>,
    pub(super) links: Vec<RichLink>,
    map: Vec<MapSpan>,
}

#[derive(Clone, Debug)]
struct Fragment {
    text: String,
    source_bytes: Range<usize>,
}
#[derive(Clone, Debug)]
struct PendingBlock {
    decoration: Decoration,
    fragments: Vec<Fragment>,
    source_bytes: Range<usize>,
    role: TextRole,
    kind: RichBlockKind,
    language: Option<String>,
    legacy: Option<MarkdownBlock>,
}
#[derive(Clone, Debug)]
struct PendingLink {
    display_bytes: Range<usize>,
    source_bytes: Range<usize>,
    target: String,
}

#[derive(Clone, Debug)]
struct PendingInlineSpan {
    display_bytes: Range<usize>,
    style: InlineStyleFlags,
}

impl RichDocument {
    pub fn from_markdown(source: &str) -> Self {
        let pending = parse_markdown(source, false);
        Self::build(source, pending, false)
    }

    /// Project additional reading elements while preserving the original source.
    /// Pair with RichContent::with_markdown_preferences and a decorated profile.
    pub fn from_styled_markdown(source: &str) -> Self {
        Self::build(source, parse_markdown(source, true), true)
    }

    pub(crate) fn markdown_blocks(source: &str) -> Vec<MarkdownBlock> {
        parse_markdown(source, false)
            .into_iter()
            .filter_map(|block| block.legacy)
            .collect()
    }

    pub fn from_code(code: &CodeBlock) -> Self {
        let source = code.source.clone();
        let fragments = normalized_fragments(&source, 0);
        let pending = vec![PendingBlock {
            decoration: Decoration::Plain,
            fragments,
            source_bytes: 0..source.len(),
            role: TextRole::Code,
            kind: RichBlockKind::Code,
            language: Some(code.language.clone()),
            legacy: None,
        }];
        Self::build(&source, pending, false)
    }

    pub fn from_diff(diff: &DiffView) -> Self {
        let mut source = String::new();
        let mut pending = Vec::with_capacity(diff.lines.len());
        for (index, line) in diff.lines.iter().enumerate() {
            if index > 0 {
                source.push('\n');
            }
            let start = source.len();
            source.push_str(&line.text);
            let end = source.len();
            pending.push(PendingBlock {
                decoration: Decoration::Plain,
                fragments: normalized_fragments(&line.text, start),
                source_bytes: start..end,
                role: TextRole::Code,
                kind: RichBlockKind::Diff { kind: line.kind },
                language: None,
                legacy: None,
            });
        }
        Self::build(&source, pending, false)
    }

    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn blocks(&self) -> &[RichBlock] {
        &self.blocks
    }
    pub fn links(&self) -> &[RichLink] {
        &self.links
    }

    pub fn display_to_source(&self, range: Range<usize>) -> Option<Range<usize>> {
        if range.start > range.end
            || !grapheme_boundary(&self.text, range.start)
            || !grapheme_boundary(&self.text, range.end)
        {
            return None;
        }
        if range.is_empty() {
            let at = self.display_start_to_source(range.start)?;
            return Some(at..at);
        }
        let start = self.display_start_to_source(range.start)?;
        let end = self.display_end_to_source(range.end)?;
        if start <= end {
            Some(start..end)
        } else {
            Some(start..start)
        }
    }

    pub fn source_to_display(&self, range: Range<usize>) -> Option<Range<usize>> {
        if range.start > range.end
            || !grapheme_boundary(&self.source, range.start)
            || !grapheme_boundary(&self.source, range.end)
        {
            return None;
        }
        if range.is_empty() {
            let at = self.source_start_to_display(range.start)?;
            return Some(at..at);
        }
        let start = self.source_start_to_display(range.start)?;
        let end = self.source_end_to_display(range.end)?;
        if start <= end {
            Some(start..end)
        } else {
            Some(start..start)
        }
    }

    /// For a pure source append (`self.source` starts with `prev_source`), return
    /// the newly introduced visible display UTF-16 range, omitting syntax tokens
    /// such as closing Markdown delimiters that produce no visible glyphs.
    pub(super) fn appended_display_range(&self, prev_source: &str) -> Option<Range<usize>> {
        if !self.source.starts_with(prev_source) || prev_source.len() == self.source.len() {
            return None;
        }
        let offset = prev_source.encode_utf16().count();
        let total_display = self.text.encode_utf16().count();
        let start = self.map.iter().find_map(|span| {
            if span.source.is_empty() {
                return None;
            }
            if span.source.start >= offset {
                Some(span.display.start)
            } else if span.source.start < offset && offset < span.source.end {
                let src_len = span.source.end - span.source.start;
                let dsp_len = span.display.end - span.display.start;
                if src_len == dsp_len && grapheme_boundary(&self.source, offset) {
                    Some(span.display.start + (offset - span.source.start))
                } else if grapheme_boundary(&self.source, offset) {
                    Some(span.display.start)
                } else {
                    None
                }
            } else {
                None
            }
        })?;
        (start < total_display).then_some(start..total_display)
    }

    fn display_start_to_source(&self, offset: usize) -> Option<usize> {
        if offset == self.text.encode_utf16().count() {
            return self.blocks.last().map(|b| b.source.end).or(Some(0));
        }
        self.map
            .iter()
            .find(|s| s.display.start == offset)
            .map(|s| s.source.start)
    }
    fn display_end_to_source(&self, offset: usize) -> Option<usize> {
        if offset == 0 {
            return self.map.first().map(|s| s.source.start).or(Some(0));
        }
        self.map
            .iter()
            .find(|s| s.display.end == offset)
            .map(|s| s.source.end)
    }
    fn source_start_to_display(&self, offset: usize) -> Option<usize> {
        let total = self.source.encode_utf16().count();
        if offset == total {
            return Some(self.text.encode_utf16().count());
        }
        self.map
            .iter()
            .find(|s| !s.source.is_empty() && s.source.start >= offset)
            .map(|s| s.display.start)
            .or_else(|| {
                self.map
                    .iter()
                    .find(|s| s.source.start <= offset && offset < s.source.end)
                    .map(|s| s.display.start)
            })
    }
    fn source_end_to_display(&self, offset: usize) -> Option<usize> {
        if offset == 0 {
            return Some(0);
        }
        self.map
            .iter()
            .rev()
            .find(|s| s.source.end <= offset && !s.source.is_empty())
            .map(|s| s.display.end)
            .or_else(|| {
                self.map
                    .iter()
                    .find(|s| s.source.start >= offset)
                    .map(|s| s.display.start)
            })
            .or_else(|| {
                self.map
                    .iter()
                    .find(|s| s.source.start < offset && offset <= s.source.end)
                    .map(|s| s.display.end)
            })
    }

    fn build(source: &str, pending: Vec<PendingBlock>, styled: bool) -> Self {
        let mut text = String::new();
        let mut blocks = Vec::with_capacity(pending.len());
        let mut links = Vec::new();
        let mut map = Vec::new();
        for block in pending {
            if !blocks.is_empty() {
                let previous = blocks.last().map_or(0, |b: &RichBlock| b.source.end);
                let next = byte_to_utf16(source, block.source_bytes.start);
                let gap = utf16_to_byte(source, previous)..block.source_bytes.start;
                let source_range = if source.get(gap.clone()) == Some("\n") {
                    previous..next
                } else {
                    previous..previous
                };
                let display_start = text.encode_utf16().count();
                text.push('\n');
                map.push(MapSpan {
                    source: source_range,
                    display: display_start..display_start + 1,
                });
            }
            let display_start = text.encode_utf16().count();
            let display_block_byte_start = text.len();
            let fragments = normalize_fragment_line_endings(source, block.fragments);
            let mut inline_code = Vec::new();
            let mut inline_styles = Vec::new();
            let (fragments, mut block_links) =
                if matches!(block.kind, RichBlockKind::Code | RichBlockKind::Diff { .. })
                    || matches!(block.decoration, Decoration::Image(_) | Decoration::Header)
                {
                    (fragments, Vec::new())
                } else {
                    linkify(fragments, styled, &mut inline_code, &mut inline_styles)
                };
            for fragment in fragments {
                append_fragment(source, &mut text, fragment, &mut map);
            }
            let display_end = text.encode_utf16().count();
            for link in block_links.drain(..) {
                let display = display_block_byte_start + link.display_bytes.start
                    ..display_block_byte_start + link.display_bytes.end;
                let source_range = byte_to_utf16(source, link.source_bytes.start)
                    ..byte_to_utf16(source, link.source_bytes.end);
                links.push(RichLink {
                    display: byte_to_utf16(&text, display.start)..byte_to_utf16(&text, display.end),
                    source: source_range,
                    target: link.target,
                });
            }
            let display_text = &text[display_block_byte_start..];
            blocks.push(RichBlock {
                decoration: block.decoration,
                inline_code: inline_code
                    .into_iter()
                    .map(|r| {
                        byte_to_utf16(display_text, r.start)..byte_to_utf16(display_text, r.end)
                    })
                    .collect(),
                inline_styles: inline_styles
                    .into_iter()
                    .map(|span| RichInlineSpan {
                        range: byte_to_utf16(display_text, span.display_bytes.start)
                            ..byte_to_utf16(display_text, span.display_bytes.end),
                        style: span.style,
                    })
                    .collect(),
                display: display_start..display_end,
                source: byte_to_utf16(source, block.source_bytes.start)
                    ..byte_to_utf16(source, block.source_bytes.end),
                role: block.role,
                kind: block.kind,
                language: block.language,
            });
        }
        Self {
            source: source.to_owned(),
            text,
            blocks,
            links,
            map,
        }
    }
}

fn normalize_fragment_line_endings(source: &str, fragments: Vec<Fragment>) -> Vec<Fragment> {
    fragments
        .into_iter()
        .flat_map(|fragment| {
            if source.get(fragment.source_bytes.clone()) == Some(fragment.text.as_str()) {
                normalized_fragments(&fragment.text, fragment.source_bytes.start)
            } else {
                vec![fragment]
            }
        })
        .collect()
}

fn append_fragment(source: &str, text: &mut String, fragment: Fragment, map: &mut Vec<MapSpan>) {
    if fragment.text.is_empty() {
        return;
    }
    let display_utf16_start = text.encode_utf16().count();
    text.push_str(&fragment.text);
    if source.get(fragment.source_bytes.clone()) == Some(fragment.text.as_str()) {
        let mut source_utf16 = byte_to_utf16(source, fragment.source_bytes.start);
        let mut display_utf16 = display_utf16_start;
        for (_, grapheme) in fragment.text.grapheme_indices(true) {
            let length = grapheme.encode_utf16().count();
            map.push(MapSpan {
                source: source_utf16..source_utf16 + length,
                display: display_utf16..display_utf16 + length,
            });
            source_utf16 += length;
            display_utf16 += length;
        }
    } else {
        let source_start = fragment.source_bytes.start;
        let source_end = fragment.source_bytes.end;
        let source_range = byte_to_utf16(source, source_start)..byte_to_utf16(source, source_end);
        let mut display_offset = display_utf16_start;
        for (index, grapheme) in fragment.text.graphemes(true).enumerate() {
            let length = grapheme.encode_utf16().count();
            let mapped_source = if index == 0 {
                source_range.clone()
            } else {
                source_range.end..source_range.end
            };
            map.push(MapSpan {
                source: mapped_source,
                display: display_offset..display_offset + length,
            });
            display_offset += length;
        }
    }
}

pub(super) fn utf16_to_byte(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        if units == offset {
            return byte;
        }
        units += ch.len_utf16();
    }
    assert_eq!(
        units, offset,
        "internal UTF-16 offset must be a scalar boundary"
    );
    text.len()
}
pub(super) fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text.get(..byte)
        .expect("internal source/display map uses a UTF-8 boundary")
        .encode_utf16()
        .count()
}
pub(super) fn grapheme_boundary(text: &str, offset: usize) -> bool {
    let mut units = 0;
    for grapheme in text.graphemes(true) {
        if units == offset {
            return true;
        }
        units += grapheme.encode_utf16().count();
    }
    units == offset
}
fn normalized_fragments(source: &str, base: usize) -> Vec<Fragment> {
    let mut fragments = Vec::new();
    let mut chunk_start = 0;
    let bytes = source.as_bytes();
    let mut cursor = 0;
    while cursor < bytes.len() {
        if bytes[cursor] != b'\r' && bytes[cursor] != b'\n' {
            cursor += source[cursor..]
                .chars()
                .next()
                .expect("valid source UTF-8")
                .len_utf8();
            continue;
        }
        if chunk_start < cursor {
            fragments.push(Fragment {
                text: source[chunk_start..cursor].to_owned(),
                source_bytes: base + chunk_start..base + cursor,
            });
        }
        let newline_start = cursor;
        cursor += 1;
        if bytes[newline_start] == b'\r' && cursor < bytes.len() && bytes[cursor] == b'\n' {
            cursor += 1;
        }
        fragments.push(Fragment {
            text: "\n".into(),
            source_bytes: base + newline_start..base + cursor,
        });
        chunk_start = cursor;
    }
    if chunk_start < source.len() {
        fragments.push(Fragment {
            text: source[chunk_start..].to_owned(),
            source_bytes: base + chunk_start..base + source.len(),
        });
    }
    fragments
}

#[derive(Clone, Debug)]
struct SourceLine {
    content: Range<usize>,
}
fn source_lines(source: &str) -> Vec<SourceLine> {
    if source.is_empty() {
        return Vec::new();
    }
    let mut result = Vec::new();
    let bytes = source.as_bytes();
    let mut start = 0;
    let mut cursor = 0;
    while cursor < bytes.len() {
        if bytes[cursor] == b'\r' {
            result.push(SourceLine {
                content: start..cursor,
            });
            cursor += 1;
            if cursor < bytes.len() && bytes[cursor] == b'\n' {
                cursor += 1;
            }
            start = cursor;
            if start == bytes.len() {
                return result;
            }
        } else if bytes[cursor] == b'\n' {
            result.push(SourceLine {
                content: start..cursor,
            });
            cursor += 1;
            start = cursor;
            if start == bytes.len() {
                return result;
            }
        } else {
            cursor += source[cursor..]
                .chars()
                .next()
                .expect("valid source UTF-8")
                .len_utf8();
        }
    }
    if start < bytes.len() {
        result.push(SourceLine {
            content: start..bytes.len(),
        });
    }
    result
}
pub(super) fn parse_fence_open(raw: &str) -> Option<(usize, &str)> {
    let indent = raw.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return None;
    }
    let after = &raw[indent..];
    let ticks = after.bytes().take_while(|&b| b == b'`').count();
    if ticks < 3 {
        return None;
    }
    let info = after[ticks..].trim();
    if info.contains('`') {
        return None;
    }
    let lang = info
        .split(|c: char| c.is_whitespace() || c == ',')
        .next()
        .unwrap_or("");
    Some((ticks, lang))
}
pub(super) fn is_fence_close(raw: &str, open_ticks: usize) -> bool {
    let indent = raw.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return false;
    }
    let after = &raw[indent..];
    let ticks = after.bytes().take_while(|&b| b == b'`').count();
    ticks >= open_ticks && after[ticks..].trim().is_empty()
}
type SourceLines = Vec<(String, Range<usize>)>;
fn parse_markdown(source: &str, styled: bool) -> Vec<PendingBlock> {
    let mut lines = source_lines(source).into_iter().peekable();
    let mut out = Vec::new();
    let mut paragraph: SourceLines = Vec::new();
    let mut code: Option<(usize, String, SourceLines)> = None;
    while let Some(line) = lines.next() {
        let raw = &source[line.content.clone()];
        let trimmed = raw.trim();
        let leading = raw.len() - raw.trim_start().len();
        if let Some((open_ticks, language, contents)) = &mut code {
            if is_fence_close(raw, *open_ticks) {
                let mut block =
                    make_lines_block(source, contents, TextRole::Code, RichBlockKind::Code, true)
                        .unwrap_or_else(|| empty_code_block(language.clone(), line.content.start));
                block.language = Some(language.clone());
                if let Some(MarkdownBlock::Code { language: old, .. }) = &mut block.legacy {
                    *old = language.clone();
                }
                out.push(block);
                code = None;
            } else {
                contents.push((raw.to_owned(), line.content));
            }
            continue;
        }
        if let Some((ticks, lang)) = parse_fence_open(raw) {
            flush_paragraph(source, &mut out, &mut paragraph);
            if styled && !lang.is_empty() {
                out.push(styled::header(raw, line.content.start, lang));
            }
            code = Some((ticks, lang.to_owned(), Vec::new()));
            continue;
        }
        if trimmed.is_empty() {
            flush_paragraph(source, &mut out, &mut paragraph);
            continue;
        }
        if styled && styled::parse_special(source, &line, &mut lines, &mut out, &mut paragraph) {
            continue;
        }
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
            flush_paragraph(source, &mut out, &mut paragraph);
            let line_start = line.content.start + leading;
            let after = &trimmed[hashes..];
            let body = after.trim();
            let body_lead = after.len() - after.trim_start().len();
            let body_start = line_start + hashes + body_lead;
            let mut fragments = vec![Fragment {
                text: body.to_owned(),
                source_bytes: body_start..body_start + body.len(),
            }];
            out.push(PendingBlock {
                decoration: Decoration::Plain,
                fragments: std::mem::take(&mut fragments),
                source_bytes: line_start..body_start + body.len(),
                role: TextRole::UiHeading,
                kind: RichBlockKind::Heading {
                    level: hashes as u8,
                },
                language: None,
                legacy: Some(MarkdownBlock::Heading {
                    level: hashes as u8,
                    text: body.to_owned(),
                }),
            });
        } else if let Some(text) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            flush_paragraph(source, &mut out, &mut paragraph);
            let line_start = line.content.start + leading;
            let body_start = line_start + 2;
            let source_range = body_start..body_start + text.len();
            let fragments = vec![
                Fragment {
                    text: "• ".into(),
                    source_bytes: line_start..body_start,
                },
                Fragment {
                    text: text.to_owned(),
                    source_bytes: source_range.clone(),
                },
            ];
            out.push(PendingBlock {
                decoration: Decoration::Plain,
                fragments,
                source_bytes: line_start..source_range.end,
                role: TextRole::UiBody,
                kind: RichBlockKind::Bullet,
                language: None,
                legacy: Some(MarkdownBlock::Bullet(text.to_owned())),
            });
        } else {
            let start = line.content.start + leading;
            paragraph.push((trimmed.to_owned(), start..start + trimmed.len()));
        }
    }
    if let Some((_, language, contents)) = code {
        let mut block =
            make_lines_block(source, &contents, TextRole::Code, RichBlockKind::Code, true)
                .unwrap_or_else(|| empty_code_block(language.clone(), source.len()));
        block.language = Some(language.clone());
        if let Some(MarkdownBlock::Code { language: old, .. }) = &mut block.legacy {
            *old = language;
        }
        out.push(block);
    }
    flush_paragraph(source, &mut out, &mut paragraph);
    out
}
fn empty_code_block(language: String, at: usize) -> PendingBlock {
    PendingBlock {
        decoration: Decoration::Plain,
        fragments: Vec::new(),
        source_bytes: at..at,
        role: TextRole::Code,
        kind: RichBlockKind::Code,
        language: Some(language.clone()),
        legacy: Some(MarkdownBlock::Code {
            language,
            source: String::new(),
        }),
    }
}
fn flush_paragraph(
    source: &str,
    out: &mut Vec<PendingBlock>,
    lines: &mut Vec<(String, Range<usize>)>,
) {
    if let Some(block) = make_lines_block(
        source,
        lines,
        TextRole::UiBody,
        RichBlockKind::Paragraph,
        false,
    ) {
        out.push(block);
    }
    lines.clear();
}
fn make_lines_block(
    _source: &str,
    lines: &[(String, Range<usize>)],
    role: TextRole,
    kind: RichBlockKind,
    preserve_newlines: bool,
) -> Option<PendingBlock> {
    if lines.is_empty() {
        return None;
    }
    let mut fragments = Vec::new();
    for (i, (text, range)) in lines.iter().enumerate() {
        if i > 0 {
            let previous = &lines[i - 1].1;
            fragments.push(Fragment {
                text: if preserve_newlines { "\n" } else { " " }.into(),
                source_bytes: previous.end..range.start,
            });
        }
        fragments.push(Fragment {
            text: text.clone(),
            source_bytes: range.clone(),
        });
    }
    Some(PendingBlock {
        decoration: Decoration::Plain,
        fragments,
        source_bytes: lines.first().unwrap().1.start..lines.last().unwrap().1.end,
        role,
        kind,
        language: None,
        legacy: Some(match kind {
            RichBlockKind::Code => MarkdownBlock::Code {
                language: String::new(),
                source: lines
                    .iter()
                    .map(|x| x.0.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            },
            RichBlockKind::Paragraph => MarkdownBlock::Paragraph(
                lines
                    .iter()
                    .map(|x| x.0.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ => unreachable!(),
        }),
    })
}

fn find_matching_bracket_close(value: &str, open: usize) -> Option<(usize, bool)> {
    let bytes = value.as_bytes();
    let mut i = open + 1;
    let mut depth = 1usize;
    let mut nested = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            if i < bytes.len() {
                i += value[i..].chars().next().expect("valid UTF-8").len_utf8();
            }
            continue;
        }
        if b == b'`' {
            let ticks = bytes[i..].iter().take_while(|&&ch| ch == b'`').count();
            let mut search = i + ticks;
            let mut closed = None;
            while let Some(rel) = value[search..].find('`') {
                let pos = search + rel;
                let run = bytes[pos..].iter().take_while(|&&ch| ch == b'`').count();
                if run == ticks {
                    closed = Some(pos + run);
                    break;
                }
                search = pos + run;
            }
            i = closed.unwrap_or(i + ticks);
            continue;
        }
        if b == b'[' {
            depth += 1;
            nested = true;
            i += 1;
            continue;
        }
        if b == b']' {
            depth -= 1;
            if depth == 0 {
                return Some((i, nested));
            }
            i += 1;
            continue;
        }
        i += value[i..].chars().next().expect("valid UTF-8").len_utf8();
    }
    None
}

pub(super) fn find_backtick_span(value: &str, open: usize) -> Result<(usize, usize, usize), usize> {
    let bytes = value.as_bytes();
    let ticks = bytes[open..].iter().take_while(|&&ch| ch == b'`').count();
    let mut search = open + ticks;
    while let Some(rel) = value[search..].find('`') {
        let pos = search + rel;
        let run = bytes[pos..].iter().take_while(|&&ch| ch == b'`').count();
        if run == ticks {
            return Ok((ticks, pos, pos + run));
        }
        search = pos + run;
    }
    Err(open + ticks)
}

pub(super) fn try_parse_simple_link<'a>(
    value: &'a str,
    open: usize,
    prev_display: &str,
) -> Result<(usize, &'a str, &'a str, usize), usize> {
    let bytes = value.as_bytes();
    let Some((close, has_nested)) = find_matching_bracket_close(value, open) else {
        return Err(open + 1);
    };
    if !value[close + 1..].starts_with('(') {
        return Err(close + 1);
    }
    let target_start = close + 2;
    let Some(end_rel) = value[target_start..].find(')') else {
        return Err(close + 1);
    };
    let end = target_start + end_rel;
    let label = &value[open + 1..close];
    let target = &value[target_start..end];
    let mut slashes = 0;
    let mut before = open;
    while before > 0 && bytes[before - 1] == b'\\' {
        slashes += 1;
        before -= 1;
    }
    let next_display = &value[end + 1..];
    let clean_display_boundaries = (prev_display.is_empty() || {
        let combined = format!("{prev_display}{label}");
        grapheme_boundary(&combined, byte_to_utf16(prev_display, prev_display.len()))
    }) && (next_display.is_empty() || {
        let combined = format!("{label}{next_display}");
        grapheme_boundary(&combined, byte_to_utf16(label, label.len()))
    });
    let clean_source_boundaries = grapheme_boundary(value, byte_to_utf16(value, open))
        && grapheme_boundary(value, byte_to_utf16(value, open + 1))
        && grapheme_boundary(value, byte_to_utf16(value, close))
        && grapheme_boundary(value, byte_to_utf16(value, end + 1));
    let supported = slashes % 2 == 0
        && !has_nested
        && !label.is_empty()
        && !target.is_empty()
        && !label.chars().any(|c| matches!(c, '[' | ']' | '\\'))
        && !target
            .chars()
            .any(|c| matches!(c, '(' | ')' | '[' | ']' | '\\'))
        && !label.contains('`')
        && !target.chars().any(char::is_whitespace)
        && clean_display_boundaries
        && clean_source_boundaries;
    if supported {
        Ok((close, label, target, end))
    } else {
        Err(end + 1)
    }
}

fn linkify(
    fragments: Vec<Fragment>,
    styled: bool,
    inline_code: &mut Vec<Range<usize>>,
    inline_styles: &mut Vec<PendingInlineSpan>,
) -> (Vec<Fragment>, Vec<PendingLink>) {
    let mut output: Vec<Fragment> = Vec::new();
    let mut links = Vec::new();
    let mut display_byte = 0;
    for fragment in fragments {
        let direct = fragment
            .source_bytes
            .end
            .saturating_sub(fragment.source_bytes.start)
            == fragment.text.len();
        if !direct {
            display_byte += fragment.text.len();
            output.push(fragment);
            continue;
        }
        let value = fragment.text.as_str();
        if !styled {
            let bytes = value.as_bytes();
            let mut scan = 0;
            let mut plain_start = 0;
            while scan < bytes.len() {
                if bytes[scan] == b'`' {
                    scan = match find_backtick_span(value, scan) {
                        Ok((_, _, end)) => end,
                        Err(next) => next,
                    };
                    continue;
                }
                if bytes[scan] != b'[' {
                    scan += value[scan..]
                        .chars()
                        .next()
                        .expect("valid UTF-8")
                        .len_utf8();
                    continue;
                }
                let open = scan;
                let prev_display = if plain_start < open {
                    &value[plain_start..open]
                } else {
                    output.last().map_or("", |last| last.text.as_str())
                };
                let (close, label, target, end) =
                    match try_parse_simple_link(value, open, prev_display) {
                        Ok(parsed) => parsed,
                        Err(next) => {
                            scan = next;
                            continue;
                        }
                    };
                if plain_start < open {
                    output.push(Fragment {
                        text: value[plain_start..open].to_owned(),
                        source_bytes: fragment.source_bytes.start + plain_start
                            ..fragment.source_bytes.start + open,
                    });
                    display_byte += open - plain_start;
                }
                let shown_start = display_byte;
                output.push(Fragment {
                    text: label.to_owned(),
                    source_bytes: fragment.source_bytes.start + open + 1
                        ..fragment.source_bytes.start + close,
                });
                display_byte += label.len();
                links.push(PendingLink {
                    display_bytes: shown_start..display_byte,
                    source_bytes: fragment.source_bytes.start + open
                        ..fragment.source_bytes.start + end + 1,
                    target: target.to_owned(),
                });
                plain_start = end + 1;
                scan = plain_start;
            }
            if plain_start < value.len() {
                output.push(Fragment {
                    text: value[plain_start..].to_owned(),
                    source_bytes: fragment.source_bytes.start + plain_start
                        ..fragment.source_bytes.end,
                });
                display_byte += value.len() - plain_start;
            }
            continue;
        }
        let mut ctx = StyledInlineContext {
            source_base: fragment.source_bytes.start,
            output: &mut output,
            links: &mut links,
            inline_code,
            inline_styles,
            display_byte: &mut display_byte,
        };
        parse_styled_slice(
            value,
            0,
            value.len(),
            InlineStyleFlags::default(),
            true,
            &mut ctx,
        );
    }
    (output, links)
}

struct StyledInlineContext<'a> {
    source_base: usize,
    output: &'a mut Vec<Fragment>,
    links: &'a mut Vec<PendingLink>,
    inline_code: &'a mut Vec<Range<usize>>,
    inline_styles: &'a mut Vec<PendingInlineSpan>,
    display_byte: &'a mut usize,
}

fn push_raw_plain_segment(
    text: &str,
    source_bytes: Range<usize>,
    style: InlineStyleFlags,
    ctx: &mut StyledInlineContext<'_>,
) {
    if text.is_empty() {
        return;
    }
    let start = *ctx.display_byte;
    ctx.output.push(Fragment {
        text: text.to_owned(),
        source_bytes,
    });
    *ctx.display_byte += text.len();
    if !style.is_empty() {
        ctx.inline_styles.push(PendingInlineSpan {
            display_bytes: start..*ctx.display_byte,
            style,
        });
    }
}

fn push_plain_segment(
    text: &str,
    source_bytes: Range<usize>,
    style: InlineStyleFlags,
    allow_autolinks: bool,
    ctx: &mut StyledInlineContext<'_>,
) {
    if text.is_empty() {
        return;
    }
    if !allow_autolinks {
        push_raw_plain_segment(text, source_bytes, style, ctx);
        return;
    }
    let mut cursor = 0;
    while cursor < text.len() {
        let Some(hit) = find_next_autolink(text, cursor) else {
            break;
        };
        if cursor < hit.source_range.start {
            push_raw_plain_segment(
                &text[cursor..hit.source_range.start],
                source_bytes.start + cursor..source_bytes.start + hit.source_range.start,
                style,
                ctx,
            );
        }
        let shown_start = *ctx.display_byte;
        push_raw_plain_segment(
            &text[hit.display_range.clone()],
            source_bytes.start + hit.display_range.start
                ..source_bytes.start + hit.display_range.end,
            style,
            ctx,
        );
        ctx.links.push(PendingLink {
            display_bytes: shown_start..*ctx.display_byte,
            source_bytes: source_bytes.start + hit.source_range.start
                ..source_bytes.start + hit.source_range.end,
            target: hit.target,
        });
        cursor = hit.source_range.end;
    }
    if cursor < text.len() {
        push_raw_plain_segment(
            &text[cursor..],
            source_bytes.start + cursor..source_bytes.end,
            style,
            ctx,
        );
    }
}

struct AutolinkMatch {
    source_range: Range<usize>,
    display_range: Range<usize>,
    target: String,
}

const WEB_TWO_PART_TLDS: &[&str] = &[
    "co.jp", "ne.jp", "or.jp", "go.jp", "ac.jp", "com.cn", "net.cn", "org.cn", "co.uk", "org.uk",
    "com.au", "com.hk", "com.tw", "com.sg", "co.kr",
];

const WEB_TLDS: &[&str] = &[
    "com", "net", "org", "io", "dev", "ai", "app", "co", "jp", "cn", "uk", "edu", "gov", "me",
    "tv", "gg", "de", "fr", "kr", "hk", "tw", "sg", "au", "ca", "eu", "xyz", "info", "site",
    "travel", "hotel", "hotels", "flights", "booking", "news", "cloud", "tech", "store", "shop",
    "online", "page", "link", "wiki", "so", "fm", "ly", "to", "im",
];

fn is_url_stop_char(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '<' | '>'
                | '"'
                | '\''
                | '`'
                | '。'
                | '，'
                | '、'
                | '；'
                | '：'
                | '！'
                | '？'
                | '（'
                | '）'
                | '【'
                | '】'
                | '《'
                | '》'
                | '「'
                | '」'
                | '『'
                | '』'
                | '“'
                | '”'
                | '‘'
                | '’'
        )
}

fn trim_trailing_url_punctuation(slice: &str) -> usize {
    let mut end = slice.len();
    while end > 0 {
        let ch = slice[..end].chars().next_back().expect("valid UTF-8");
        if matches!(ch, '.' | ',' | ';' | ':' | '!' | '?') {
            end -= ch.len_utf8();
            continue;
        }
        if matches!(ch, ')' | ']' | '}') {
            let open = match ch {
                ')' => '(',
                ']' => '[',
                _ => '{',
            };
            let prefix = &slice[..end];
            let opens = prefix.chars().filter(|&c| c == open).count();
            let closes = prefix.chars().filter(|&c| c == ch).count();
            if closes > opens {
                end -= ch.len_utf8();
                continue;
            }
        }
        break;
    }
    end
}

fn scan_url_end(text: &str, start: usize) -> usize {
    let mut end = start;
    for ch in text[start..].chars() {
        if is_url_stop_char(ch) {
            break;
        }
        end += ch.len_utf8();
    }
    start + trim_trailing_url_punctuation(&text[start..end])
}

fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len()
        && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn is_valid_host_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn is_allowed_web_tld(labels: &[&str]) -> bool {
    if labels.len() < 2 {
        return false;
    }
    if labels.len() >= 3 {
        let two = format!(
            "{}.{}",
            labels[labels.len() - 2].to_ascii_lowercase(),
            labels[labels.len() - 1].to_ascii_lowercase()
        );
        if WEB_TWO_PART_TLDS.contains(&two.as_str()) {
            return true;
        }
    }
    let last = labels[labels.len() - 1].to_ascii_lowercase();
    WEB_TLDS.contains(&last.as_str())
}

fn is_valid_domain_start_boundary(text: &str, start: usize) -> bool {
    let Some(prev) = text[..start].chars().next_back() else {
        return true;
    };
    if prev.is_ascii_alphanumeric() || matches!(prev, '_' | '.' | '/' | '@') {
        return false;
    }
    if !prev.is_ascii() && prev.is_alphanumeric() {
        return false;
    }
    true
}

fn try_match_angle_autolink(text: &str, start: usize) -> Option<AutolinkMatch> {
    if !text[start..].starts_with('<') {
        return None;
    }
    let inner_start = start + 1;
    let rest = &text[inner_start..];
    let scheme_len = if starts_with_ignore_ascii_case(rest, "https://") {
        8
    } else if starts_with_ignore_ascii_case(rest, "http://") {
        7
    } else {
        return None;
    };
    let close_rel = rest.find('>')?;
    let inner = &rest[..close_rel];
    let inner_end = inner_start + close_rel;
    let end = inner_end + 1;
    if inner.len() <= scheme_len || inner.chars().any(|c| c.is_whitespace() || c == '<') {
        return None;
    }
    let before = &text[..start];
    let after = &text[end..];
    let joined = format!("{before}{inner}{after}");
    if ![start, inner_start, inner_end, end]
        .iter()
        .all(|&i| grapheme_boundary(text, byte_to_utf16(text, i)))
        || ![before.len(), before.len() + inner.len()]
            .iter()
            .all(|&i| grapheme_boundary(&joined, byte_to_utf16(&joined, i)))
    {
        return None;
    }
    Some(AutolinkMatch {
        source_range: start..end,
        display_range: inner_start..inner_end,
        target: inner.to_owned(),
    })
}

fn rejected_angle_autolink_end(text: &str, start: usize) -> Option<usize> {
    if !text[start..].starts_with('<') {
        return None;
    }
    let rest = &text[start + 1..];
    if !starts_with_ignore_ascii_case(rest, "https://")
        && !starts_with_ignore_ascii_case(rest, "http://")
    {
        return None;
    }
    let close_rel = rest.find('>')?;
    let inner = &rest[..close_rel];
    if inner.chars().any(|c| c.is_whitespace() || c == '<') {
        return None;
    }
    Some(start + 1 + close_rel + 1)
}

fn try_match_scheme_autolink(text: &str, start: usize) -> Option<AutolinkMatch> {
    let rest = &text[start..];
    let scheme_len = if starts_with_ignore_ascii_case(rest, "https://") {
        8
    } else if starts_with_ignore_ascii_case(rest, "http://") {
        7
    } else {
        return None;
    };
    if let Some(prev) = text[..start].chars().next_back()
        && (prev.is_ascii_alphanumeric() || prev == '_')
    {
        return None;
    }
    let end = scan_url_end(text, start);
    if end <= start + scheme_len {
        return None;
    }
    let matched = &text[start..end];
    Some(AutolinkMatch {
        source_range: start..end,
        display_range: start..end,
        target: matched.to_owned(),
    })
}

fn try_match_domain_autolink(text: &str, start: usize) -> Option<AutolinkMatch> {
    if !is_valid_domain_start_boundary(text, start) {
        return None;
    }
    let first = text.as_bytes()[start];
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    let is_www = starts_with_ignore_ascii_case(&text[start..], "www.");
    // Scan ASCII host portion.
    let mut host_end = start;
    while host_end < text.len() {
        let b = text.as_bytes()[host_end];
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'.' {
            host_end += 1;
        } else {
            break;
        }
    }
    // Trim trailing dot(s) from the host (e.g., sentence-ending period `jalan.net.`).
    while host_end > start && text.as_bytes()[host_end - 1] == b'.' {
        host_end -= 1;
    }
    if host_end == start {
        return None;
    }
    let host = &text[start..host_end];
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || !labels.iter().all(|l| is_valid_host_label(l)) {
        return None;
    }
    if is_www {
        let last = labels[labels.len() - 1];
        if last.len() < 2 || !last.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
    } else if !is_allowed_web_tld(&labels) {
        return None;
    }
    // Reject `foo.com_bar` or `foo.com@bar` style continuations.
    if let Some(next) = text[host_end..].chars().next()
        && (next.is_ascii_alphanumeric() || next == '_' || next == '@')
    {
        return None;
    }
    let end = if text[host_end..]
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '/' | ':' | '?' | '#'))
    {
        scan_url_end(text, start)
    } else {
        host_end
    };
    let matched = &text[start..end];
    Some(AutolinkMatch {
        source_range: start..end,
        display_range: start..end,
        target: format!("https://{matched}"),
    })
}

fn find_next_autolink(text: &str, from: usize) -> Option<AutolinkMatch> {
    let mut scan = from;
    while scan < text.len() {
        let b = text.as_bytes()[scan];
        if b == b'<' {
            if let Some(hit) = try_match_angle_autolink(text, scan) {
                return Some(hit);
            }
            if let Some(skip_end) = rejected_angle_autolink_end(text, scan) {
                scan = skip_end;
                continue;
            }
        }
        if (b == b'h' || b == b'H')
            && let Some(hit) = try_match_scheme_autolink(text, scan)
        {
            return Some(hit);
        }
        if b.is_ascii_alphanumeric()
            && let Some(hit) = try_match_domain_autolink(text, scan)
        {
            return Some(hit);
        }
        scan += text[scan..].chars().next().expect("valid UTF-8").len_utf8();
    }
    None
}

fn preceding_backslashes(value: &str, index: usize) -> usize {
    let bytes = value.as_bytes();
    let mut count = 0;
    let mut i = index;
    while i > 0 && bytes[i - 1] == b'\\' {
        count += 1;
        i -= 1;
    }
    count
}

fn clean_removed_pair(
    value: &str,
    keep_before: usize,
    inner_start: usize,
    inner_end: usize,
    resume: usize,
) -> bool {
    let inner = &value[inner_start..inner_end];
    if ![keep_before, inner_start, inner_end, resume]
        .iter()
        .all(|&i| grapheme_boundary(value, byte_to_utf16(value, i)))
    {
        return false;
    }
    let before = &value[..keep_before];
    let after = &value[resume..];
    let joined_left = if before.is_empty() {
        true
    } else {
        let combined = format!("{before}{inner}");
        grapheme_boundary(&combined, byte_to_utf16(before, before.len()))
    };
    let joined_right = if after.is_empty() {
        true
    } else {
        let combined = format!("{inner}{after}");
        grapheme_boundary(&combined, byte_to_utf16(inner, inner.len()))
    };
    joined_left && joined_right
}

fn style_for_marker(marker: u8, len: usize) -> Option<InlineStyleFlags> {
    match (marker, len) {
        (b'*' | b'_', 1) => Some(InlineStyleFlags {
            bold: false,
            italic: true,
            strikethrough: false,
        }),
        (b'*' | b'_', 2) => Some(InlineStyleFlags {
            bold: true,
            italic: false,
            strikethrough: false,
        }),
        (b'*' | b'_', 3) => Some(InlineStyleFlags {
            bold: true,
            italic: true,
            strikethrough: false,
        }),
        (b'~', 2) => Some(InlineStyleFlags {
            bold: false,
            italic: false,
            strikethrough: true,
        }),
        _ => None,
    }
}

fn find_delim_close(
    value: &str,
    slice_end: usize,
    open: usize,
    marker: u8,
    len: usize,
) -> Option<usize> {
    let slice = &value[..slice_end];
    let bytes = slice.as_bytes();
    let content_start = open + len;
    if content_start >= slice_end {
        return None;
    }
    if !preceding_backslashes(slice, open).is_multiple_of(2) {
        return None;
    }
    if slice[content_start..]
        .chars()
        .next()
        .is_none_or(char::is_whitespace)
    {
        return None;
    }
    let mut pos = content_start;
    let mut seen_runs: [bool; 4] = [false; 4];
    while pos < slice_end {
        let b = bytes[pos];
        if b == b'\\' {
            pos += 1;
            if pos < slice_end {
                pos += slice[pos..].chars().next().expect("valid UTF-8").len_utf8();
            }
            continue;
        }
        if b == b'`' {
            pos = match find_backtick_span(slice, pos) {
                Ok((_, _, end)) => end,
                Err(next) => next,
            };
            continue;
        }
        if b == b'['
            && let Ok((_, _, _, end)) = try_parse_simple_link(slice, pos, "")
        {
            pos = end + 1;
            continue;
        }
        if b == marker {
            let run = bytes[pos..slice_end]
                .iter()
                .take_while(|&&c| c == marker)
                .count();
            let before_is_space = slice[..pos]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace);
            let after_alnum = marker == b'_'
                && slice[pos + run..slice_end]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric());
            if !before_is_space && !after_alnum && pos > content_start {
                if run == len {
                    if clean_removed_pair(slice, open, content_start, pos, pos + len) {
                        return Some(pos);
                    }
                } else if marker != b'~' && run > len && run <= 3 {
                    let remainder = run - len;
                    let close_pos = pos + remainder;
                    if seen_runs[remainder]
                        && clean_removed_pair(
                            slice,
                            open,
                            content_start,
                            close_pos,
                            close_pos + len,
                        )
                    {
                        return Some(close_pos);
                    }
                }
            }
            if run <= 3 {
                let can_open = slice[pos + run..slice_end]
                    .chars()
                    .next()
                    .is_some_and(|c| !c.is_whitespace());
                if can_open {
                    seen_runs[run] = true;
                }
            }
            pos += run;
            continue;
        }
        pos += slice[pos..].chars().next().expect("valid UTF-8").len_utf8();
    }
    None
}

fn try_parse_delimited_span(
    value: &str,
    slice_end: usize,
    open: usize,
) -> Result<(usize, usize, InlineStyleFlags), usize> {
    let bytes = value.as_bytes();
    let marker = bytes[open];
    let run = bytes[open..slice_end]
        .iter()
        .take_while(|&&c| c == marker)
        .count();
    if marker == b'~' {
        if run == 2
            && let Some(style) = style_for_marker(marker, 2)
            && let Some(close) = find_delim_close(value, slice_end, open, marker, 2)
        {
            return Ok((2, close, style));
        }
        return Err(open + run);
    }
    if run > 3 {
        return Err(open + run);
    }
    if marker == b'_'
        && value[..open]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        return Err(open + run);
    }
    for len in (1..=run).rev() {
        if let Some(style) = style_for_marker(marker, len)
            && let Some(close) = find_delim_close(value, slice_end, open, marker, len)
        {
            return Ok((len, close, style));
        }
    }
    Err(open + run)
}

fn parse_styled_slice(
    value: &str,
    slice_start: usize,
    slice_end: usize,
    outer_style: InlineStyleFlags,
    allow_autolinks: bool,
    ctx: &mut StyledInlineContext<'_>,
) {
    let bytes = value.as_bytes();
    let mut scan = slice_start;
    let mut plain_start = slice_start;
    while scan < slice_end {
        let b = bytes[scan];
        if b == b'`' {
            let (ticks, close, end) = match find_backtick_span(&value[..slice_end], scan) {
                Ok(span) => span,
                Err(next) => {
                    scan = next;
                    continue;
                }
            };
            let body = &value[scan + ticks..close];
            let before = &value[plain_start..scan];
            let joined = format!("{before}{body}{}", &value[end..slice_end]);
            if preceding_backslashes(value, scan).is_multiple_of(2)
                && [scan, scan + ticks, close, end]
                    .iter()
                    .all(|&i| grapheme_boundary(value, byte_to_utf16(value, i)))
                && [before.len(), before.len() + body.len()]
                    .iter()
                    .all(|&i| grapheme_boundary(&joined, byte_to_utf16(&joined, i)))
            {
                push_plain_segment(
                    before,
                    ctx.source_base + plain_start..ctx.source_base + scan,
                    outer_style,
                    allow_autolinks,
                    ctx,
                );
                let code_start = *ctx.display_byte;
                push_raw_plain_segment(
                    body,
                    ctx.source_base + scan + ticks..ctx.source_base + close,
                    outer_style,
                    ctx,
                );
                ctx.inline_code.push(code_start..*ctx.display_byte);
                plain_start = end;
            }
            scan = end;
            continue;
        }
        if b == b'[' {
            let open = scan;
            let prev_display = if plain_start < open {
                &value[plain_start..open]
            } else {
                ctx.output.last().map_or("", |last| last.text.as_str())
            };
            match try_parse_simple_link(&value[..slice_end], open, prev_display) {
                Ok((close, _label, target, end)) => {
                    push_plain_segment(
                        &value[plain_start..open],
                        ctx.source_base + plain_start..ctx.source_base + open,
                        outer_style,
                        allow_autolinks,
                        ctx,
                    );
                    let shown_start = *ctx.display_byte;
                    parse_styled_slice(value, open + 1, close, outer_style, false, ctx);
                    ctx.links.push(PendingLink {
                        display_bytes: shown_start..*ctx.display_byte,
                        source_bytes: ctx.source_base + open..ctx.source_base + end + 1,
                        target: target.to_owned(),
                    });
                    plain_start = end + 1;
                    scan = plain_start;
                }
                Err(next) => {
                    scan = next;
                }
            }
            continue;
        }
        if matches!(b, b'*' | b'_' | b'~') {
            match try_parse_delimited_span(value, slice_end, scan) {
                Ok((len, close, inner_style)) => {
                    push_plain_segment(
                        &value[plain_start..scan],
                        ctx.source_base + plain_start..ctx.source_base + scan,
                        outer_style,
                        allow_autolinks,
                        ctx,
                    );
                    parse_styled_slice(
                        value,
                        scan + len,
                        close,
                        outer_style.merged(inner_style),
                        allow_autolinks,
                        ctx,
                    );
                    plain_start = close + len;
                    scan = plain_start;
                }
                Err(next) => {
                    scan = next;
                }
            }
            continue;
        }
        scan += value[scan..slice_end]
            .chars()
            .next()
            .expect("valid UTF-8")
            .len_utf8();
    }
    push_plain_segment(
        &value[plain_start..slice_end],
        ctx.source_base + plain_start..ctx.source_base + slice_end,
        outer_style,
        allow_autolinks,
        ctx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extended::{DiffKind, DiffLine, Markdown};

    #[test]
    fn markdown_preserves_the_public_parser_projection_and_maps_unicode() {
        let source =
            "# 标题👋\n\n中文 e\u{301} text\nnext\n\n- item\n\n```rust\nlet x = \"🦀\";\n```";
        let old = Markdown::parse(source);
        let rich = RichDocument::from_markdown(source);
        assert_eq!(
            rich.text(),
            "标题👋\n中文 e\u{301} text next\n• item\nlet x = \"🦀\";"
        );
        assert_eq!(old.blocks.len(), rich.blocks().len());
        assert_eq!(
            old.blocks[0],
            MarkdownBlock::Heading {
                level: 1,
                text: "标题👋".into()
            }
        );
        assert_eq!(
            old.blocks[1],
            MarkdownBlock::Paragraph("中文 e\u{301} text next".into())
        );
        assert_eq!(old.blocks[2], MarkdownBlock::Bullet("item".into()));
        assert_eq!(
            old.blocks[3],
            MarkdownBlock::Code {
                language: "rust".into(),
                source: "let x = \"🦀\";".into()
            }
        );
        for (old, new) in old.blocks.iter().zip(rich.blocks()) {
            assert_eq!(
                new.kind(),
                match old {
                    MarkdownBlock::Heading { level, .. } =>
                        RichBlockKind::Heading { level: *level },
                    MarkdownBlock::Paragraph(_) => RichBlockKind::Paragraph,
                    MarkdownBlock::Bullet(_) => RichBlockKind::Bullet,
                    MarkdownBlock::Code { .. } => RichBlockKind::Code,
                }
            );
        }
        let end = rich.text().encode_utf16().count();
        let final_visible_source_end = rich.blocks().last().unwrap().source().end;
        assert_eq!(
            rich.display_to_source(end..end),
            Some(final_visible_source_end..final_visible_source_end)
        );
        assert!(final_visible_source_end < rich.source().encode_utf16().count());
        assert_eq!(
            rich.source_to_display(
                rich.source().encode_utf16().count()..rich.source().encode_utf16().count()
            ),
            Some(end..end)
        );
        let display_emoji = rich.text().find('👋').unwrap();
        let d = byte_to_utf16(rich.text(), display_emoji);
        assert_eq!(
            rich.display_to_source(d..d + 2),
            Some("# 标题👋".encode_utf16().count() - 2.."# 标题👋".encode_utf16().count())
        );
        assert_eq!(rich.display_to_source(d + 1..d + 2), None);
        let source_emoji = source.find('👋').unwrap();
        let s = byte_to_utf16(source, source_emoji);
        assert!(rich.source_to_display(s..s + 2).is_some());
        assert_eq!(rich.source_to_display(s + 1..s + 2), None);
    }

    #[test]
    fn interleaved_markdown_blocks_flush_once_and_match_the_legacy_projection() {
        let source = "first\n\n# Head\n\nsecond\nthird\n\n- item\n\n```txt\ncode\n```\n\nlast";
        let parsed = Markdown::parse(source);
        assert_eq!(
            parsed.blocks,
            vec![
                MarkdownBlock::Paragraph("first".into()),
                MarkdownBlock::Heading {
                    level: 1,
                    text: "Head".into()
                },
                MarkdownBlock::Paragraph("second third".into()),
                MarkdownBlock::Bullet("item".into()),
                MarkdownBlock::Code {
                    language: "txt".into(),
                    source: "code".into()
                },
                MarkdownBlock::Paragraph("last".into()),
            ]
        );
        let rich = RichDocument::from_markdown(source);
        assert_eq!(rich.blocks().len(), parsed.blocks.len());
        assert_eq!(rich.text(), "first\nHead\nsecond third\n• item\ncode\nlast");
    }

    #[test]
    fn missing_fence_is_retained_as_code_and_link_targets_are_host_data() {
        let source = "[中文👩🏽‍💻](https://example.invalid)\n\n```rs\nhello";
        let rich = RichDocument::from_markdown(source);
        assert_eq!(
            Markdown::parse(source).blocks.last(),
            Some(&MarkdownBlock::Code {
                language: "rs".into(),
                source: "hello".into()
            })
        );
        assert!(rich.text().starts_with("中文👩🏽‍💻"));
        assert_eq!(rich.links().len(), 1);
        assert_eq!(rich.links()[0].target(), "https://example.invalid");
        assert_eq!(
            rich.links()[0].display(),
            0.."中文👩🏽‍💻".encode_utf16().count()
        );
        assert_eq!(
            rich.links()[0].source(),
            0.."[中文👩🏽‍💻](https://example.invalid)".encode_utf16().count()
        );
        let label_end = "[中文👩🏽‍💻".encode_utf16().count();
        let link_end = "[中文👩🏽‍💻](https://example.invalid)".encode_utf16().count();
        let collapsed = rich.source_to_display(label_end..link_end).unwrap();
        assert_eq!(
            collapsed,
            rich.blocks().last().unwrap().display().start
                ..rich.blocks().last().unwrap().display().start
        );
        assert_eq!(rich.source_to_display(0..1), Some(0..0));
        let code = rich.blocks().last().unwrap();
        assert_eq!(code.kind(), RichBlockKind::Code);
        let start = utf16_to_byte(rich.text(), code.display().start);
        let end = utf16_to_byte(rich.text(), code.display().end);
        assert!(rich.text()[start..end].contains("hello"));
        let display_end = rich.text().encode_utf16().count();
        let final_visible_end = rich.blocks().last().unwrap().source().end;
        assert_eq!(
            rich.display_to_source(display_end..display_end),
            Some(final_visible_end..final_visible_end)
        );
        assert_eq!(
            rich.source_to_display(
                rich.source().encode_utf16().count()..rich.source().encode_utf16().count()
            ),
            Some(display_end..display_end)
        );
        let emoji = source.find('👩').unwrap();
        let emoji_offset = byte_to_utf16(source, emoji);
        assert_eq!(
            rich.source_to_display(emoji_offset + 1..emoji_offset + 2),
            None
        );
    }

    #[test]
    fn unsupported_nested_escaped_and_inline_code_links_remain_literal() {
        let source = r"[nested [label](inner)](outer) \[escaped](target) `[code](target)`";
        let rich = RichDocument::from_markdown(source);
        assert!(rich.links().is_empty());
        assert!(rich.text().contains("[nested [label](inner)](outer)"));
        assert!(rich.text().contains(r"\[escaped](target)"));
        assert!(rich.text().contains("`[code](target)`"));
    }

    #[test]
    fn code_normalizes_line_endings_and_maps_to_exact_original_source() {
        let code = RichDocument::from_code(&CodeBlock {
            language: "txt".into(),
            source: "a\r\nb\rc".into(),
        });
        assert_eq!(code.source(), "a\r\nb\rc");
        assert_eq!(code.text(), "a\nb\nc");
        assert_eq!(code.source_to_display(1..3), Some(1..2));
        assert_eq!(code.display_to_source(1..2), Some(1..3));
    }

    #[test]
    fn markdown_normalizes_lone_cr_inside_paragraph_and_code_fragments_with_unicode_maps() {
        let source = "左😀\r右\n\n```txt\n碼😀\r尾\n```";
        let legacy = Markdown::parse(source);
        assert_eq!(
            legacy.blocks,
            vec![
                MarkdownBlock::Paragraph("左😀 右".into()),
                MarkdownBlock::Code {
                    language: "txt".into(),
                    source: "碼😀\n尾".into(),
                },
            ]
        );

        let rich = RichDocument::from_markdown(source);
        assert_eq!(rich.text(), "左😀 右\n碼😀\n尾");
        let paragraph_cr = "左😀".encode_utf16().count();
        let code_source_start = byte_to_utf16(source, source.find("碼").unwrap());
        let code_display_start = byte_to_utf16(rich.text(), rich.text().find("碼").unwrap());
        let code_cr = code_display_start + "碼😀".encode_utf16().count();
        assert_eq!(
            rich.display_to_source(paragraph_cr..paragraph_cr + 1),
            Some(paragraph_cr..paragraph_cr + 1)
        );
        assert_eq!(
            rich.source_to_display(paragraph_cr..paragraph_cr + 1),
            Some(paragraph_cr..paragraph_cr + 1)
        );
        assert_eq!(
            rich.display_to_source(code_cr..code_cr + 1),
            Some(
                code_source_start + "碼😀".encode_utf16().count()
                    ..code_source_start + "碼😀".encode_utf16().count() + 1
            )
        );
        assert_eq!(
            rich.source_to_display(
                code_source_start + "碼😀".encode_utf16().count()
                    ..code_source_start + "碼😀".encode_utf16().count() + 1
            ),
            Some(code_cr..code_cr + 1)
        );
    }

    #[test]
    fn diff_and_markdown_edge_cases_cover_all_seven_audit_fixes() {
        // 1. Diff lines ending in '\r' must not panic, and keep 1 block per DiffLine.
        let diff = DiffView {
            lines: vec![
                DiffLine {
                    kind: DiffKind::Added,
                    text: "a\r".into(),
                },
                DiffLine {
                    kind: DiffKind::Added,
                    text: "b\r".into(),
                },
                DiffLine {
                    kind: DiffKind::Removed,
                    text: "c".into(),
                },
            ],
        };
        let doc = RichDocument::from_diff(&diff);
        assert_eq!(doc.blocks().len(), 3);
        assert_eq!(doc.text(), "a\n\nb\n\nc");
        assert_eq!(
            doc.display_to_source(0..doc.text().encode_utf16().count()),
            Some(0..doc.source().encode_utf16().count())
        );

        // 2 & 3. 4+ backtick fences, info string first token, indented/suffixed non-closers.
        let md = "````markdown\ninner\n```\nstill inside\n````\n\n```rust,no_run\nlet x = 1;\n    ```\n```notclose\n```";
        let fenced = RichDocument::from_markdown(md);
        assert_eq!(fenced.blocks().len(), 2);
        assert_eq!(fenced.blocks()[0].language(), Some("markdown"));
        assert!(fenced.text().contains("inner\n```\nstill inside"));
        assert_eq!(fenced.blocks()[1].language(), Some("rust"));
        assert!(fenced.text().contains("let x = 1;\n    ```\n```notclose"));

        // 4. Lone CR paragraph breaks.
        let cr_doc = RichDocument::from_markdown("# H1\r\r- b1\r\r```rs\ra\r```");
        assert_eq!(cr_doc.blocks().len(), 3);
        assert_eq!(cr_doc.text(), "H1\n• b1\na");

        // 5. Heading body offset when body starts with '#'.
        let hash_heading = RichDocument::from_markdown("## #");
        assert_eq!(hash_heading.text(), "#");
        assert_eq!(hash_heading.display_to_source(0..1), Some(3..4));

        // 6. Linkify with inline backticks and preceding non-link brackets.
        let mixed = RichDocument::from_markdown(
            "Use `fn()` and Item [0] see [docs](https://example.com) and `[lit](u)`",
        );
        assert_eq!(mixed.links().len(), 1);
        assert_eq!(mixed.links()[0].target(), "https://example.com");
        assert_eq!(
            mixed.text(),
            "Use `fn()` and Item [0] see docs and `[lit](u)`"
        );
        assert!(
            mixed
                .display_to_source(mixed.links()[0].display())
                .is_some()
        );

        // 7. Combining mark across link boundary stays literal so display_to_source stays sound.
        let combining = RichDocument::from_markdown("e[x](https://example.com)\u{0301}");
        assert!(combining.links().is_empty());
        assert_eq!(combining.text(), "e[x](https://example.com)\u{0301}");
    }

    #[test]
    fn code_and_diff_copies_exclude_diff_decorations_and_keep_kinds() {
        let code = RichDocument::from_code(&CodeBlock {
            language: "rs".into(),
            source: "a🦀\nb".into(),
        });
        assert_eq!(code.text(), "a🦀\nb");
        assert_eq!(code.source_to_display(1..3), Some(1..3));
        let diff = DiffView {
            lines: vec![
                DiffLine {
                    kind: DiffKind::Removed,
                    text: "old🦀".into(),
                },
                DiffLine {
                    kind: DiffKind::Added,
                    text: "new".into(),
                },
            ],
        };
        let rich = RichDocument::from_diff(&diff);
        assert_eq!(rich.text(), "old🦀\nnew");
        assert_eq!(
            rich.blocks()[0].kind(),
            RichBlockKind::Diff {
                kind: DiffKind::Removed
            }
        );
        assert_eq!(
            rich.blocks()[1].kind(),
            RichBlockKind::Diff {
                kind: DiffKind::Added
            }
        );
    }

    #[test]
    fn range_endpoints_reject_invalid_order_and_map_carets_rightward() {
        let rich = RichDocument::from_markdown("- a\n- b");
        let bullet_source = "- a".encode_utf16().count();
        assert_eq!(rich.source_to_display(2..2), Some(2..2));
        assert_eq!(rich.display_to_source(1..1), Some(2..2));
        assert_eq!(rich.source_to_display(Range { start: 3, end: 1 }), None);
        assert_eq!(rich.display_to_source(0..2), Some(0..2));
        assert!(bullet_source > 0);
    }

    #[test]
    fn styled_inline_markdown_parses_cjk_bold_italic_strikethrough_nesting_and_guards() {
        let source = "日本的首都是**东京**。\n\n美国首都是**华盛顿哥伦比亚特区**(Washington, D.C.)。\n\n- 常被混淆为首都的**纽约**是美国最大城市\n\n*斜体* _下划线_ ***粗斜体*** ~~删除~~ `**raw**` **bold *nested* `code` [link](https://tekes.ai)** foo_bar_baz 2 * 3 * 4 **unclosed";
        let doc = RichDocument::from_styled_markdown(source);
        assert_eq!(
            doc.text(),
            "日本的首都是东京。\n美国首都是华盛顿哥伦比亚特区(Washington, D.C.)。\n• 常被混淆为首都的纽约是美国最大城市\n斜体 下划线 粗斜体 删除 **raw** bold nested code link foo_bar_baz 2 * 3 * 4 **unclosed"
        );
        assert!(doc.text().contains("**raw**"));
        assert!(doc.text().contains("foo_bar_baz"));
        assert!(doc.text().contains("2 * 3 * 4"));
        assert!(doc.text().contains("**unclosed"));
        assert_eq!(doc.links().len(), 1);
        assert_eq!(doc.links()[0].target(), "https://tekes.ai");

        let block0 = &doc.blocks()[0];
        let tokyo_start = doc.text()[..doc.text().find("东京").unwrap()]
            .encode_utf16()
            .count();
        let tokyo_len = "东京".encode_utf16().count();
        assert_eq!(
            block0.inline_styles,
            vec![RichInlineSpan {
                range: tokyo_start..tokyo_start + tokyo_len,
                style: InlineStyleFlags {
                    bold: true,
                    italic: false,
                    strikethrough: false,
                }
            }]
        );
        assert_eq!(
            doc.display_to_source(tokyo_start..tokyo_start + tokyo_len),
            Some(
                source[..source.find("东京").unwrap()]
                    .encode_utf16()
                    .count()
                    ..source[..source.find("东京").unwrap()]
                        .encode_utf16()
                        .count()
                        + tokyo_len
            )
        );

        let bullet = &doc.blocks()[2];
        let ny_offset = "常被混淆为首都的".encode_utf16().count() + 2; // "• " prefix
        assert!(bullet.inline_styles.iter().any(|s| {
            s.style.bold && s.range == (ny_offset..ny_offset + "纽约".encode_utf16().count())
        }));

        let mixed = &doc.blocks()[3];
        let mixed_text = &doc.text()[utf16_to_byte(doc.text(), mixed.display.start)
            ..utf16_to_byte(doc.text(), mixed.display.end)];
        let span_text = |r: &Range<usize>| {
            let s = utf16_to_byte(mixed_text, r.start);
            let e = utf16_to_byte(mixed_text, r.end);
            &mixed_text[s..e]
        };
        assert!(
            mixed
                .inline_styles
                .iter()
                .any(|s| s.style.italic && !s.style.bold && span_text(&s.range) == "斜体")
        );
        assert!(
            mixed
                .inline_styles
                .iter()
                .any(|s| s.style.italic && !s.style.bold && span_text(&s.range) == "下划线")
        );
        assert!(
            mixed
                .inline_styles
                .iter()
                .any(|s| s.style.bold && s.style.italic && span_text(&s.range) == "粗斜体")
        );
        assert!(
            mixed
                .inline_styles
                .iter()
                .any(|s| s.style.strikethrough && span_text(&s.range) == "删除")
        );
        assert!(
            mixed
                .inline_styles
                .iter()
                .any(|s| s.style.bold && s.style.italic && span_text(&s.range) == "nested")
        );
        assert!(
            mixed
                .inline_styles
                .iter()
                .any(|s| s.style.bold && !s.style.italic && span_text(&s.range) == "link")
        );
        assert!(mixed.inline_code.iter().any(|r| span_text(r) == "**raw**"));
    }

    #[test]
    fn autolinks_detect_urls_www_and_web_domains_with_guards() {
        let screenshot = "日本国内：じゃらん (jalan.net)、楽天トラベル (travel.rakuten.co.jp)、一休.com、Yahoo!トラベル\n国际：Booking.com、Agoda、Trip.com、Hotels.com";
        let doc = RichDocument::from_styled_markdown(screenshot);
        let found: Vec<(&str, &str)> = doc
            .links()
            .iter()
            .map(|l| {
                let s = utf16_to_byte(doc.text(), l.display().start);
                let e = utf16_to_byte(doc.text(), l.display().end);
                (&doc.text()[s..e], l.target())
            })
            .collect();
        assert_eq!(
            found,
            vec![
                ("jalan.net", "https://jalan.net"),
                ("travel.rakuten.co.jp", "https://travel.rakuten.co.jp"),
                ("Booking.com", "https://Booking.com"),
                ("Trip.com", "https://Trip.com"),
                ("Hotels.com", "https://Hotels.com"),
            ],
            "unexpected autolinks: {found:?}"
        );

        let combining = RichDocument::from_styled_markdown("e<https://example.com>\u{0301}");
        assert!(combining.links().is_empty());
        assert_eq!(combining.text(), "e<https://example.com>\u{0301}");

        let cases = "Visit <https://example.com/a> and https://example.com/wiki/Foo_(bar). Also www.example.org/docs and **Booking.com**.\nSkip `https://code.example.com`, `jalan.net`, [Booking](https://booking.com), main.rs, Cargo.toml, foo.ts, user@example.com, script.sh, file.cc.\n\n```rust\nlet u = \"https://in-code-block.example.com\";\n```";
        let doc = RichDocument::from_styled_markdown(cases);
        let found: Vec<(&str, &str)> = doc
            .links()
            .iter()
            .map(|l| {
                let s = utf16_to_byte(doc.text(), l.display().start);
                let e = utf16_to_byte(doc.text(), l.display().end);
                (&doc.text()[s..e], l.target())
            })
            .collect();
        assert_eq!(
            found,
            vec![
                ("https://example.com/a", "https://example.com/a"),
                (
                    "https://example.com/wiki/Foo_(bar)",
                    "https://example.com/wiki/Foo_(bar)"
                ),
                ("www.example.org/docs", "https://www.example.org/docs"),
                ("Booking.com", "https://Booking.com"),
                ("Booking", "https://booking.com"),
            ]
        );
        // Verify source <-> display mapping around angle-bracket autolink + UTF-8.
        let angle = &doc.links()[0];
        let src_start = utf16_to_byte(cases, angle.source().start);
        let src_end = utf16_to_byte(cases, angle.source().end);
        assert_eq!(&cases[src_start..src_end], "<https://example.com/a>");
        assert_eq!(
            doc.display_to_source(angle.display()),
            Some(
                cases[..cases.find("https://example.com/a").unwrap()]
                    .encode_utf16()
                    .count()
                    ..cases[..cases.find("https://example.com/a").unwrap()]
                        .encode_utf16()
                        .count()
                        + "https://example.com/a".encode_utf16().count()
            )
        );
        // Verify `Booking.com` retains bold styling inside `**Booking.com**`.
        let bold_link = &doc.links()[3];
        assert!(
            doc.blocks()[0]
                .inline_styles
                .iter()
                .any(|s| { s.style.bold && s.range == bold_link.display() })
        );
    }
}
