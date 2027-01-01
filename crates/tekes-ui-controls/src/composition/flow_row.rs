//! Wrapping inline flow row for action groups, inline switch+action bars, and compact pills.
use super::*;
use crate::ButtonTextRenderer;
use crate::layout::LayoutDirection;
use tekes_ui_scene::{Rect, Size};
use tekes_ui_tokens::Spacing;

/// Horizontal alignment of packed lines inside a [`FlowRowContent`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowRowAlignment {
    Leading,
    #[default]
    Trailing,
}

#[derive(Clone, Copy, Debug)]
struct PackedItem {
    index: usize,
    size: Size,
}

#[derive(Debug)]
pub(crate) struct PackedLine {
    items: Vec<PackedItem>,
    width: f32,
    height: f32,
}

/// Multi-line wrapping container that keeps inline children at their intrinsic
/// sizes, packs them left-to-right (or mirrored in RTL), wraps onto new lines
/// when width runs out, and never allows incompressible children to escape bounds.
#[derive(Debug)]
pub struct FlowRowContent {
    children: Vec<Content>,
    gap_x: f32,
    gap_y: f32,
    alignment: FlowRowAlignment,
    fill_width: bool,
    layout_direction: Option<LayoutDirection>,
    first_line_height: f32,
    arranged_mounts: Option<Vec<(ComponentId, u64)>>,
}

impl FlowRowContent {
    pub fn new(children: Vec<Content>) -> Self {
        Self {
            children,
            gap_x: Spacing::Regular.value(),
            gap_y: Spacing::Regular.value(),
            alignment: FlowRowAlignment::Trailing,
            fill_width: true,
            layout_direction: None,
            first_line_height: 0.0,
            arranged_mounts: None,
        }
    }

    pub fn with_alignment(mut self, alignment: FlowRowAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    pub fn set_alignment(&mut self, alignment: FlowRowAlignment) {
        self.alignment = alignment;
        self.arranged_mounts = None;
    }

    pub fn alignment(&self) -> FlowRowAlignment {
        self.alignment
    }

    /// Control whether `measure` expands to the parent's finite available width
    /// (true by default so trailing alignment works inside vertical `StackContent`s).
    /// Set `false` inside horizontal stacks beside a flexible sibling.
    pub fn with_fill_width(mut self, fill_width: bool) -> Self {
        self.fill_width = fill_width;
        self
    }

    pub fn set_fill_width(&mut self, fill_width: bool) {
        self.fill_width = fill_width;
        self.arranged_mounts = None;
    }

    pub fn fills_width(&self) -> bool {
        self.fill_width
    }

    pub fn with_gaps(mut self, gap_x: f32, gap_y: f32) -> Self {
        self.gap_x = finite(gap_x).max(0.0);
        self.gap_y = finite(gap_y).max(0.0);
        self
    }

    pub fn set_gaps(&mut self, gap_x: f32, gap_y: f32) {
        self.gap_x = finite(gap_x).max(0.0);
        self.gap_y = finite(gap_y).max(0.0);
        self.arranged_mounts = None;
    }

    pub fn with_layout_direction(mut self, direction: Option<LayoutDirection>) -> Self {
        self.layout_direction = direction;
        self
    }

    pub fn first_line_height(&self) -> f32 {
        self.first_line_height
    }

    pub fn children(&self) -> &[Content] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut Vec<Content> {
        &mut self.children
    }

    pub(crate) fn pack(
        children: &mut [Content],
        text: &mut dyn ButtonTextRenderer,
        max_width: f32,
        max_height: f32,
        gap_x: f32,
        gap_y: f32,
    ) -> (Vec<PackedLine>, Size) {
        let max_width = if max_width.is_finite() {
            max_width.max(0.0)
        } else {
            f32::MAX
        };
        let mut lines: Vec<PackedLine> = Vec::new();
        let mut current = PackedLine {
            items: Vec::new(),
            width: 0.0,
            height: 0.0,
        };
        let probe_w = if max_width >= 1e5 { 1e6 } else { max_width };
        for (index, child) in children.iter_mut().enumerate() {
            let mut size = child
                .measure_intrinsic(text, Size::new(probe_w, max_height))
                .size;
            if size.width > max_width && max_width > 0.0 {
                size = child.measure(text, Size::new(max_width, max_height)).size;
                size.width = size.width.min(max_width);
            }
            size.width = finite(size.width).max(0.0);
            size.height = finite(size.height).max(0.0);
            if size.width == 0.0 && size.height == 0.0 {
                continue;
            }
            let added = if current.items.is_empty() {
                size.width
            } else {
                gap_x + size.width
            };
            if !current.items.is_empty() && current.width + added > max_width + 0.01 {
                lines.push(current);
                current = PackedLine {
                    items: Vec::new(),
                    width: 0.0,
                    height: 0.0,
                };
            }
            let step = if current.items.is_empty() {
                size.width
            } else {
                gap_x + size.width
            };
            current.width += step;
            current.height = current.height.max(size.height);
            current.items.push(PackedItem { index, size });
        }
        if !current.items.is_empty() {
            lines.push(current);
        }
        let max_line_w = lines
            .iter()
            .map(|l| l.width)
            .fold(0.0_f32, f32::max)
            .min(max_width);
        let total_h = lines.iter().map(|l| l.height).sum::<f32>()
            + gap_y * lines.len().saturating_sub(1) as f32;
        (lines, Size::new(max_line_w, total_h))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn arrange_lines(
        children: &mut [Content],
        lines: &[PackedLine],
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        gap_x: f32,
        gap_y: f32,
        alignment: FlowRowAlignment,
        direction: LayoutDirection,
    ) -> f32 {
        let trailing = match alignment {
            FlowRowAlignment::Leading => false,
            FlowRowAlignment::Trailing => true,
        };
        let mut y = frame.min_y();
        for line in lines {
            let slack = (frame.size.width - line.width).max(0.0);
            let mut x = if direction.is_rtl() {
                if trailing {
                    frame.min_x()
                } else {
                    frame.min_x() + slack
                }
            } else if trailing {
                frame.min_x() + slack
            } else {
                frame.min_x()
            };
            if direction.is_rtl() {
                for item in line.items.iter().rev() {
                    let w = item.size.width.min(frame.size.width.max(0.0));
                    let h = item.size.height;
                    let item_y = y + (line.height - h) * 0.5;
                    children[item.index].arrange(text, Rect::new(x, item_y, w, h), clip);
                    x += w + gap_x;
                }
            } else {
                for item in &line.items {
                    let w = item.size.width.min(frame.size.width.max(0.0));
                    let h = item.size.height;
                    let item_y = y + (line.height - h) * 0.5;
                    children[item.index].arrange(text, Rect::new(x, item_y, w, h), clip);
                    x += w + gap_x;
                }
            }
            y += line.height + gap_y;
        }
        lines.first().map_or(0.0, |line| line.height)
    }
}

impl Component for FlowRowContent {
    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }

    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }

    fn ignores_pointer_actions(&self) -> bool {
        true
    }

    fn lifecycle(&mut self, _: Lifecycle) {
        self.arranged_mounts = None;
    }

    fn host_reveal_passthrough(&self) -> bool {
        self.arranged_mounts.as_ref().is_some_and(|mounts| {
            mounts.len() == self.children.len()
                && self
                    .children
                    .iter()
                    .zip(mounts)
                    .all(|(child, &(id, mount))| {
                        child.id() == id && child.mount_identity() == mount
                    })
        })
    }

    fn children(&self) -> &[Content] {
        &self.children
    }

    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }

    fn min_inline_width(&mut self, text: &mut dyn ButtonTextRenderer) -> f32 {
        let mut total = 0.0_f32;
        let mut count = 0usize;
        for child in &mut self.children {
            let w = child.min_inline_width(text).max(
                child
                    .measure_intrinsic(text, Size::new(1e6, 1e6))
                    .size
                    .width,
            );
            let w = finite(w).max(0.0);
            if w > 0.0 {
                total += w;
                count += 1;
            }
        }
        total + self.gap_x * count.saturating_sub(1) as f32
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.arranged_mounts = None;
        let (_, size) = Self::pack(
            &mut self.children,
            text,
            available.width,
            available.height,
            self.gap_x,
            self.gap_y,
        );
        let width = if self.fill_width && available.width.is_finite() && available.width < 1e5 {
            available.width.max(size.width)
        } else {
            size.width
        };
        MeasuredChild::new(Size::new(width, size.height))
    }

    fn measure_intrinsic(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        let (_, size) = Self::pack(
            &mut self.children,
            text,
            available.width,
            available.height,
            self.gap_x,
            self.gap_y,
        );
        MeasuredChild::new(size)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.arranged_mounts = None;
        let (lines, _) = Self::pack(
            &mut self.children,
            text,
            frame.size.width,
            frame.size.height,
            self.gap_x,
            self.gap_y,
        );
        let direction = self
            .layout_direction
            .unwrap_or_else(|| text.layout_direction());
        self.first_line_height = Self::arrange_lines(
            &mut self.children,
            &lines,
            text,
            frame,
            clip,
            self.gap_x,
            self.gap_y,
            self.alignment,
            direction,
        );
        // Zero out only children skipped by `pack` so visible children retain
        // layout, hover, press, focus, and pointer capture across redraw frames.
        let mut next = 0usize;
        for line in &lines {
            for item in &line.items {
                while next < item.index {
                    self.children[next].arrange(text, Rect::default(), Rect::default());
                    next += 1;
                }
                next = item.index + 1;
            }
        }
        while next < self.children.len() {
            self.children[next].arrange(text, Rect::default(), Rect::default());
            next += 1;
        }
        self.arranged_mounts = Some(
            self.children
                .iter()
                .map(|c| (c.id(), c.mount_identity()))
                .collect(),
        );
    }
}
