//! Composite form field row: optional leading accessory (e.g. color swatch),
//! editable text field protecting a usable editable width, and wrapping actions.
use super::*;
use crate::ButtonTextRenderer;
use crate::layout::LayoutDirection;
use tekes_ui_scene::{Rect, Size};
use tekes_ui_tokens::{Spacing, proposal};

/// Three-tier responsive field + actions layout:
/// 1. Wide: `[leading] [field (flex)] [actions...]` on one line.
/// 2. Medium: `[leading] [field (full width)]` on line 1, `[actions...]` trailing below.
/// 3. Narrow: `[leading] [field (full width)]` on line 1, actions wrap across lines below.
#[derive(Debug)]
pub struct FieldActionRowContent {
    children: Vec<Content>,
    has_leading: bool,
    min_field_width: f32,
    gap_x: f32,
    gap_y: f32,
    layout_direction: Option<LayoutDirection>,
    first_line_center_y: Option<f32>,
    arranged_mounts: Option<Vec<(ComponentId, u64)>>,
}

impl FieldActionRowContent {
    pub const DEFAULT_MIN_FIELD_WIDTH: f32 = 180.0;

    pub fn new(mut field: Content, actions: Vec<Content>) -> Self {
        // Responsive field+action rows own the field's horizontal allocation
        // (inline remainder when wide, full row width when wrapped), so clear
        // any standalone em-width cap that would leave an empty trailing gap.
        if let Some(input) = field.component_mut::<TextFieldContent>() {
            input.set_inline_width_em(None);
        }
        let mut children = Vec::with_capacity(1 + actions.len());
        children.push(field);
        children.extend(actions);
        Self {
            children,
            has_leading: false,
            min_field_width: Self::DEFAULT_MIN_FIELD_WIDTH,
            gap_x: Spacing::Regular.value(),
            gap_y: Spacing::Regular.value(),
            layout_direction: None,
            first_line_center_y: None,
            arranged_mounts: None,
        }
    }

    pub fn with_leading(mut self, leading: Content) -> Self {
        if self.has_leading {
            self.children[0] = leading;
        } else {
            self.children.insert(0, leading);
            self.has_leading = true;
        }
        self
    }

    pub fn with_min_field_width(mut self, width: f32) -> Self {
        self.min_field_width = finite(width).max(0.0);
        self
    }

    pub fn with_gaps(mut self, gap_x: f32, gap_y: f32) -> Self {
        self.gap_x = finite(gap_x).max(0.0);
        self.gap_y = finite(gap_y).max(0.0);
        self
    }

    pub fn with_layout_direction(mut self, direction: Option<LayoutDirection>) -> Self {
        self.layout_direction = direction;
        self
    }

    pub fn has_leading(&self) -> bool {
        self.has_leading
    }

    pub fn field_index(&self) -> usize {
        usize::from(self.has_leading)
    }

    pub fn field(&self) -> &Content {
        &self.children[self.field_index()]
    }

    pub fn field_mut(&mut self) -> &mut Content {
        let idx = self.field_index();
        &mut self.children[idx]
    }

    pub fn actions(&self) -> &[Content] {
        &self.children[(self.field_index() + 1)..]
    }

    pub fn first_line_center_y(&self) -> Option<f32> {
        self.first_line_center_y
    }

    fn scaled_min_field(&self, text: &mut dyn ButtonTextRenderer) -> f32 {
        self.min_field_width * crate::button_typography_scale(text, proposal::TextRole::UiBody)
    }

    fn measure_leading_and_actions(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        max_height: f32,
    ) -> (Size, f32, f32) {
        let leading_size = if self.has_leading {
            let s = self.children[0]
                .measure_intrinsic(text, Size::new(1e6, max_height))
                .size;
            Size::new(finite(s.width).max(0.0), finite(s.height).max(0.0))
        } else {
            Size::default()
        };
        let leading_slot = if self.has_leading && leading_size.width > 0.0 {
            leading_size.width + self.gap_x
        } else {
            0.0
        };
        let actions_start = self.field_index() + 1;
        let mut actions_single_w = 0.0_f32;
        let mut action_count = 0usize;
        for action in &mut self.children[actions_start..] {
            let w = finite(
                action
                    .measure_intrinsic(text, Size::new(1e6, max_height))
                    .size
                    .width,
            )
            .max(0.0);
            if w > 0.0 {
                actions_single_w += w;
                action_count += 1;
            }
        }
        if action_count > 1 {
            actions_single_w += self.gap_x * (action_count - 1) as f32;
        }
        (leading_size, leading_slot, actions_single_w)
    }

    fn compute_layout(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> (bool, Size, f32, Size, Size) {
        let width = finite(available.width).max(0.0);
        let height = finite(available.height).max(0.0);
        let min_field = self.scaled_min_field(text);
        let (leading_size, leading_slot, actions_single_w) =
            self.measure_leading_and_actions(text, height);
        let actions_start = self.field_index() + 1;
        let has_actions = actions_single_w > 0.0 && actions_start < self.children.len();
        let inline =
            !has_actions || width >= leading_slot + min_field + self.gap_x + actions_single_w;
        if inline {
            let actions_slot = if has_actions {
                self.gap_x + actions_single_w
            } else {
                0.0
            };
            let field_w = (width - leading_slot - actions_slot).max(0.0);
            let field_idx = self.field_index();
            let field_size = self.children[field_idx]
                .measure(text, Size::new(field_w, height))
                .size;
            let (_, actions_size) = if has_actions {
                FlowRowContent::pack(
                    &mut self.children[actions_start..],
                    text,
                    actions_single_w,
                    height,
                    self.gap_x,
                    self.gap_y,
                )
            } else {
                (Vec::new(), Size::default())
            };
            let line_h = leading_size
                .height
                .max(field_size.height)
                .max(actions_size.height);
            (
                true,
                leading_size,
                leading_slot,
                Size::new(field_w, field_size.height),
                Size::new(width, line_h),
            )
        } else {
            let field_w = (width - leading_slot).max(0.0);
            let field_idx = self.field_index();
            let field_size = self.children[field_idx]
                .measure(text, Size::new(field_w, height))
                .size;
            let line1_h = leading_size.height.max(field_size.height);
            let (_, actions_size) = FlowRowContent::pack(
                &mut self.children[actions_start..],
                text,
                width,
                height,
                self.gap_x,
                self.gap_y,
            );
            let total_h = if actions_size.height > 0.0 {
                line1_h + self.gap_y + actions_size.height
            } else {
                line1_h
            };
            (
                false,
                leading_size,
                leading_slot,
                Size::new(field_w, field_size.height),
                Size::new(width, total_h),
            )
        }
    }
}

impl Component for FieldActionRowContent {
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
        self.first_line_center_y = None;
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
        let min_field = self.scaled_min_field(text);
        let (_, leading_slot, actions_single_w) = self.measure_leading_and_actions(text, 1e6);
        let actions_slot = if actions_single_w > 0.0 {
            self.gap_x + actions_single_w
        } else {
            0.0
        };
        leading_slot + min_field + actions_slot
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.arranged_mounts = None;
        let (_, _, _, _, total) = self.compute_layout(text, available);
        MeasuredChild::new(total)
    }

    fn measure_intrinsic(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        let min_inline = self.min_inline_width(text);
        let (_, leading_size, _, field_size, total) = self.compute_layout(text, available);
        let width = min_inline.min(finite(available.width).max(0.0));
        let height = total.height.max(leading_size.height).max(field_size.height);
        MeasuredChild::new(Size::new(width, height))
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.arranged_mounts = None;
        self.first_line_center_y = None;
        let direction = self
            .layout_direction
            .unwrap_or_else(|| text.layout_direction());
        let (inline, leading_size, leading_slot, field_size, _) =
            self.compute_layout(text, frame.size);
        let field_idx = self.field_index();
        let actions_start = field_idx + 1;
        let height = frame.size.height;

        if inline {
            let (lines, actions_size) = FlowRowContent::pack(
                &mut self.children[actions_start..],
                text,
                frame.size.width,
                height,
                self.gap_x,
                self.gap_y,
            );
            let line_h = leading_size
                .height
                .max(field_size.height)
                .max(actions_size.height);
            let field_w = field_size.width;
            let field_y = frame.min_y() + (line_h - field_size.height) * 0.5;
            let leading_y = frame.min_y() + (line_h - leading_size.height) * 0.5;
            let actions_slot = if actions_size.width > 0.0 {
                self.gap_x + actions_size.width
            } else {
                0.0
            };
            if direction.is_rtl() {
                if actions_size.width > 0.0 {
                    let act_y = frame.min_y() + (line_h - actions_size.height) * 0.5;
                    FlowRowContent::arrange_lines(
                        &mut self.children[actions_start..],
                        &lines,
                        text,
                        Rect::new(
                            frame.min_x(),
                            act_y,
                            actions_size.width,
                            actions_size.height,
                        ),
                        clip,
                        self.gap_x,
                        self.gap_y,
                        FlowRowAlignment::Leading,
                        direction,
                    );
                }
                let field_x = frame.min_x() + actions_slot;
                self.children[field_idx].arrange(
                    text,
                    Rect::new(field_x, field_y, field_w, field_size.height),
                    clip,
                );
                if self.has_leading {
                    let lead_x = field_x + field_w + self.gap_x;
                    self.children[0].arrange(
                        text,
                        Rect::new(lead_x, leading_y, leading_size.width, leading_size.height),
                        clip,
                    );
                }
            } else {
                if self.has_leading {
                    self.children[0].arrange(
                        text,
                        Rect::new(
                            frame.min_x(),
                            leading_y,
                            leading_size.width,
                            leading_size.height,
                        ),
                        clip,
                    );
                }
                let field_x = frame.min_x() + leading_slot;
                self.children[field_idx].arrange(
                    text,
                    Rect::new(field_x, field_y, field_w, field_size.height),
                    clip,
                );
                if actions_size.width > 0.0 {
                    let act_x = (frame.max_x() - actions_size.width).max(field_x + field_w);
                    let act_y = frame.min_y() + (line_h - actions_size.height) * 0.5;
                    FlowRowContent::arrange_lines(
                        &mut self.children[actions_start..],
                        &lines,
                        text,
                        Rect::new(act_x, act_y, actions_size.width, actions_size.height),
                        clip,
                        self.gap_x,
                        self.gap_y,
                        FlowRowAlignment::Trailing,
                        direction,
                    );
                }
            }
            self.first_line_center_y = Some(field_y + field_size.height * 0.5);
        } else {
            let line1_h = leading_size.height.max(field_size.height);
            let field_w = field_size.width;
            let field_y = frame.min_y() + (line1_h - field_size.height) * 0.5;
            let leading_y = frame.min_y() + (line1_h - leading_size.height) * 0.5;
            if direction.is_rtl() {
                self.children[field_idx].arrange(
                    text,
                    Rect::new(frame.min_x(), field_y, field_w, field_size.height),
                    clip,
                );
                if self.has_leading {
                    let lead_x = frame.min_x() + field_w + self.gap_x;
                    self.children[0].arrange(
                        text,
                        Rect::new(lead_x, leading_y, leading_size.width, leading_size.height),
                        clip,
                    );
                }
            } else {
                if self.has_leading {
                    self.children[0].arrange(
                        text,
                        Rect::new(
                            frame.min_x(),
                            leading_y,
                            leading_size.width,
                            leading_size.height,
                        ),
                        clip,
                    );
                }
                self.children[field_idx].arrange(
                    text,
                    Rect::new(
                        frame.min_x() + leading_slot,
                        field_y,
                        field_w,
                        field_size.height,
                    ),
                    clip,
                );
            }
            let (lines, actions_size) = FlowRowContent::pack(
                &mut self.children[actions_start..],
                text,
                frame.size.width,
                (height - line1_h - self.gap_y).max(0.0),
                self.gap_x,
                self.gap_y,
            );
            if actions_size.height > 0.0 {
                FlowRowContent::arrange_lines(
                    &mut self.children[actions_start..],
                    &lines,
                    text,
                    Rect::new(
                        frame.min_x(),
                        frame.min_y() + line1_h + self.gap_y,
                        frame.size.width,
                        actions_size.height,
                    ),
                    clip,
                    self.gap_x,
                    self.gap_y,
                    FlowRowAlignment::Trailing,
                    direction,
                );
            }
            self.first_line_center_y = Some(field_y + field_size.height * 0.5);
        }
        self.arranged_mounts = Some(
            self.children
                .iter()
                .map(|c| (c.id(), c.mount_identity()))
                .collect(),
        );
    }
}
