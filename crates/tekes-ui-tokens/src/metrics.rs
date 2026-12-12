//! Logical-point dimensions and motion generated from design/tokens.json.

pub use crate::generated::{ControlSize, CornerRadius, Motion, Spacing, Stroke};

/// Canonical container adaptation width breakpoints (logical pt) from `design/source/layout.json`.
pub mod container_breakpoints {
    /// Below this width, single-action row layout applies.
    pub const SINGLE_ACTION_ROW_BELOW: f32 = 320.0;
    /// Below this width, secondary actions collapse into overflow.
    pub const SECONDARY_ACTIONS_OVERFLOW_BELOW: f32 = 384.0;
    /// Below this width, labels switch to compact form.
    pub const LABELS_COMPACT_BELOW: f32 = 480.0;
    /// At or above this width, expanded container layout applies.
    pub const EXPANDED_MIN: f32 = 576.0;
}

impl CornerRadius {
    /// Child radius for concentric nested geometry, floored by `radius-square`.
    ///
    /// Negative outer radii and insets are treated as zero. Non-finite inputs
    /// return the safe square-radius floor. Non-concentric shapes must not use
    /// this helper.
    pub fn concentric(outer: f32, inset: f32) -> f32 {
        let token_floor = CornerRadius::Square.value();
        let floor = if token_floor.is_finite() {
            token_floor.max(0.0)
        } else {
            0.0
        };
        if !outer.is_finite() || !inset.is_finite() {
            return floor;
        }
        (outer.max(floor) - inset.max(0.0)).max(floor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_matches_brief() {
        let got = [
            Spacing::None,
            Spacing::Micro,
            Spacing::Tight,
            Spacing::Snug,
            Spacing::Regular,
            Spacing::Relaxed,
            Spacing::Loose,
            Spacing::Section,
        ]
        .map(Spacing::value);
        assert_eq!(got, [0.0, 2.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0]);
    }

    #[test]
    fn control_radius_uses_proposal_shape_not_old_pill_alias() {
        assert_eq!(
            CornerRadius::Control.value(),
            crate::proposal::metric("radius", "radius-control").unwrap()
        );
        assert_ne!(
            CornerRadius::Control.value(),
            ControlSize::PillHeight.value()
        );
    }

    #[test]
    fn concentric_uses_square_token_floor_and_clamps_insets() {
        assert_eq!(CornerRadius::concentric(12.0, 4.0), 8.0);
        assert_eq!(CornerRadius::concentric(6.0, 5.0), 1.0);
        assert_eq!(
            CornerRadius::concentric(6.0, 6.0),
            CornerRadius::Square.value()
        );
        assert_eq!(
            CornerRadius::concentric(6.0, 8.0),
            CornerRadius::Square.value()
        );
        assert_eq!(CornerRadius::concentric(6.0, -2.0), 6.0);
        assert_eq!(
            CornerRadius::concentric(-2.0, 0.0),
            CornerRadius::Square.value()
        );
    }

    #[test]
    fn concentric_non_finite_inputs_return_square_token_floor() {
        let floor = CornerRadius::Square.value();
        assert_eq!(CornerRadius::concentric(f32::NAN, 1.0), floor);
        assert_eq!(CornerRadius::concentric(1.0, f32::NAN), floor);
        assert_eq!(CornerRadius::concentric(f32::INFINITY, 0.0), floor);
        assert_eq!(CornerRadius::concentric(1.0, f32::NEG_INFINITY), floor);
    }

    #[test]
    fn reduce_motion_is_instant() {
        assert_eq!(Motion::Expansion.resolve(true), 0.0);
        assert_eq!(Motion::Expansion.resolve(false), 0.5);
    }

    #[test]
    fn equal_control_sizes_stay_distinct() {
        assert_eq!(
            ControlSize::InlineAction.value(),
            ControlSize::SelectorKnob.value()
        );
        assert_ne!(ControlSize::InlineAction, ControlSize::SelectorKnob);
    }

    #[test]
    fn container_breakpoints_match_canonical_layout_values() {
        assert_eq!(container_breakpoints::SINGLE_ACTION_ROW_BELOW, 320.0);
        assert_eq!(
            container_breakpoints::SECONDARY_ACTIONS_OVERFLOW_BELOW,
            384.0
        );
        assert_eq!(container_breakpoints::LABELS_COMPACT_BELOW, 480.0);
        assert_eq!(container_breakpoints::EXPANDED_MIN, 576.0);
    }
}
