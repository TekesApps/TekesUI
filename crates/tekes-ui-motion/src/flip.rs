//! Deterministic FLIP (First, Last, Invert, Play) geometry transition over
//! four independent [`Animated<f64>`] channels (`x`, `y`, `width`, `height`).

use crate::{Animated, CancelBehavior, CancelReason, Motion, MotionError, MotionSpec};
use std::time::Duration;

/// Axis-aligned layout rectangle in logical coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlipRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl FlipRect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 0.0
            && self.height >= 0.0
    }
}

/// Inversion transform mapping a target (Last) rect back to the current
/// interpolated rect (`cur = tgt + translate`, scaled by `scale`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlipDelta {
    pub translate_x: f64,
    pub translate_y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
}

impl FlipDelta {
    pub const IDENTITY: Self = Self {
        translate_x: 0.0,
        translate_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
    };

    pub fn is_identity(self, eps: f64) -> bool {
        if !eps.is_finite() || eps < 0.0 {
            return false;
        }
        self.translate_x.is_finite()
            && self.translate_y.is_finite()
            && self.scale_x.is_finite()
            && self.scale_y.is_finite()
            && self.translate_x.abs() <= eps
            && self.translate_y.abs() <= eps
            && (self.scale_x - 1.0).abs() <= eps
            && (self.scale_y - 1.0).abs() <= eps
    }
}

/// Interruptible FLIP rectangle transition preserving per-axis spring velocity
/// across mid-flight layout retargets.
#[derive(Clone, Debug)]
pub struct FlipTransition {
    x: Animated<f64>,
    y: Animated<f64>,
    width: Animated<f64>,
    height: Animated<f64>,
    target: FlipRect,
}

impl FlipTransition {
    pub fn new(initial: FlipRect) -> Result<Self, MotionError> {
        if !initial.is_valid() {
            return Err(MotionError::NonFiniteValue);
        }
        Ok(Self {
            x: Animated::new(initial.x)?,
            y: Animated::new(initial.y)?,
            width: Animated::new(initial.width)?,
            height: Animated::new(initial.height)?,
            target: initial,
        })
    }

    pub fn retarget(
        &mut self,
        next: FlipRect,
        motion: Motion,
        now: Duration,
        reduced_motion: bool,
    ) -> Result<FlipRect, MotionError> {
        if !next.is_valid() {
            return Err(MotionError::NonFiniteValue);
        }
        let effective_motion = if reduced_motion {
            Motion {
                spec: MotionSpec::Instant,
                ..motion
            }
        } else {
            motion
        };
        let mut staged = self.clone();
        staged.x.animate_to(next.x, effective_motion, now)?;
        staged.y.animate_to(next.y, effective_motion, now)?;
        staged.width.animate_to(next.width, effective_motion, now)?;
        staged
            .height
            .animate_to(next.height, effective_motion, now)?;
        staged.target = next;
        *self = staged;
        Ok(self.current())
    }

    pub fn advance(&mut self, now: Duration) -> Result<FlipRect, MotionError> {
        let mut staged = self.clone();
        staged.x.advance(now)?;
        staged.y.advance(now)?;
        staged.width.advance(now)?;
        staged.height.advance(now)?;
        *self = staged;
        Ok(self.current())
    }

    pub fn cancel(
        &mut self,
        behavior: CancelBehavior,
        now: Duration,
    ) -> Result<FlipRect, MotionError> {
        let mut staged = self.clone();
        staged.x.cancel(now, CancelReason::Explicit, behavior)?;
        staged.y.cancel(now, CancelReason::Explicit, behavior)?;
        staged.width.cancel(now, CancelReason::Explicit, behavior)?;
        staged
            .height
            .cancel(now, CancelReason::Explicit, behavior)?;
        if behavior == CancelBehavior::Hold {
            staged.target = staged.current();
        }
        *self = staged;
        Ok(self.current())
    }

    pub fn current(&self) -> FlipRect {
        FlipRect {
            x: self.x.current().value,
            y: self.y.current().value,
            width: self.width.current().value.max(0.0),
            height: self.height.current().value.max(0.0),
        }
    }

    pub fn target(&self) -> FlipRect {
        self.target
    }

    pub fn needs_animation(&self) -> bool {
        self.x.is_active()
            || self.y.is_active()
            || self.width.is_active()
            || self.height.is_active()
    }

    pub fn invert_delta(&self) -> FlipDelta {
        let cur = self.current();
        let tgt = self.target;
        FlipDelta {
            translate_x: cur.x - tgt.x,
            translate_y: cur.y - tgt.y,
            scale_x: if tgt.width > 0.0 {
                cur.width / tgt.width
            } else {
                1.0
            },
            scale_y: if tgt.height > 0.0 {
                cur.height / tgt.height
            } else {
                1.0
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Spring, presets};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn flip_rect_and_delta_validation() {
        assert!(FlipRect::new(0.0, 0.0, 0.0, 0.0).is_valid());
        assert!(FlipRect::new(-10.0, 20.0, 100.0, 50.0).is_valid());
        assert!(!FlipRect::new(f64::NAN, 0.0, 10.0, 10.0).is_valid());
        assert!(!FlipRect::new(0.0, f64::INFINITY, 10.0, 10.0).is_valid());
        assert!(!FlipRect::new(0.0, 0.0, -1.0, 10.0).is_valid());
        assert!(!FlipRect::new(0.0, 0.0, 10.0, -0.1).is_valid());

        assert!(FlipDelta::IDENTITY.is_identity(0.0));
        assert!(FlipDelta::IDENTITY.is_identity(1e-6));
        assert!(!FlipDelta::IDENTITY.is_identity(-1e-6));
        assert!(!FlipDelta::IDENTITY.is_identity(f64::NAN));
        assert!(
            !FlipDelta {
                translate_x: 0.1,
                ..FlipDelta::IDENTITY
            }
            .is_identity(0.01)
        );
        assert!(
            FlipDelta {
                translate_x: 0.005,
                translate_y: -0.005,
                scale_x: 1.005,
                scale_y: 0.995,
            }
            .is_identity(0.01)
        );
    }

    #[test]
    fn smooth_spring_interpolation_and_invert_delta_convergence() {
        let first = FlipRect::new(10.0, 20.0, 100.0, 40.0);
        let last = FlipRect::new(110.0, 80.0, 200.0, 80.0);
        let mut flip = FlipTransition::new(first).unwrap();
        assert!(!flip.needs_animation());
        assert_eq!(flip.invert_delta(), FlipDelta::IDENTITY);

        let start = flip
            .retarget(last, presets::geometry(), ms(0), false)
            .unwrap();
        assert_eq!(start, first);
        assert_eq!(flip.target(), last);
        assert!(flip.needs_animation());

        let initial_delta = flip.invert_delta();
        assert!((initial_delta.translate_x - (-100.0)).abs() < 1e-9);
        assert!((initial_delta.translate_y - (-60.0)).abs() < 1e-9);
        assert!((initial_delta.scale_x - 0.5).abs() < 1e-9);
        assert!((initial_delta.scale_y - 0.5).abs() < 1e-9);

        let mid = flip.advance(ms(80)).unwrap();
        assert!(mid.x > first.x && mid.x < last.x);
        assert!(mid.y > first.y && mid.y < last.y);
        assert!(mid.width > first.width && mid.width < last.width);
        assert!(mid.height > first.height && mid.height < last.height);
        assert!(!flip.invert_delta().is_identity(1e-3));

        let settled = flip.advance(ms(5000)).unwrap();
        assert_eq!(settled, last);
        assert!(!flip.needs_animation());
        assert!(flip.invert_delta().is_identity(1e-9));
    }

    #[test]
    fn mid_flight_retarget_preserves_position_and_velocity_continuity() {
        let first = FlipRect::new(0.0, 0.0, 100.0, 50.0);
        let mid_target = FlipRect::new(200.0, 100.0, 300.0, 150.0);
        let next_target = FlipRect::new(50.0, 20.0, 150.0, 80.0);
        let mut flip = FlipTransition::new(first).unwrap();
        let spring = Motion::new(MotionSpec::Spring(Spring::new(4.0, 1.0).unwrap()));

        flip.retarget(mid_target, spring, ms(0), false).unwrap();
        let before_pos = flip.advance(ms(60)).unwrap();
        let before_vx = flip.x.current().velocity;
        let before_vy = flip.y.current().velocity;
        let before_vw = flip.width.current().velocity;
        let before_vh = flip.height.current().velocity;
        assert!(before_vx > 0.0 && before_vy > 0.0 && before_vw > 0.0 && before_vh > 0.0);

        let after_pos = flip.retarget(next_target, spring, ms(60), false).unwrap();
        assert_eq!(after_pos, before_pos);
        assert_eq!(flip.x.current().velocity, before_vx);
        assert_eq!(flip.y.current().velocity, before_vy);
        assert_eq!(flip.width.current().velocity, before_vw);
        assert_eq!(flip.height.current().velocity, before_vh);
        assert_eq!(flip.target(), next_target);

        let settled = flip.advance(ms(5000)).unwrap();
        assert_eq!(settled, next_target);
        assert!(flip.invert_delta().is_identity(1e-9));
    }

    #[test]
    fn reduced_motion_snaps_immediately_to_target() {
        let first = FlipRect::new(10.0, 10.0, 80.0, 30.0);
        let next = FlipRect::new(120.0, 90.0, 160.0, 60.0);
        let mut flip = FlipTransition::new(first).unwrap();

        let snapped = flip
            .retarget(next, presets::geometry(), ms(10), true)
            .unwrap();
        assert_eq!(snapped, next);
        assert_eq!(flip.current(), next);
        assert_eq!(flip.target(), next);
        assert!(!flip.needs_animation());
        assert!(flip.invert_delta().is_identity(1e-9));

        // Mid-flight reduced_motion retarget also snaps cleanly.
        flip.retarget(first, presets::geometry(), ms(20), false)
            .unwrap();
        flip.advance(ms(50)).unwrap();
        assert!(flip.needs_animation());
        let snapped2 = flip
            .retarget(next, presets::geometry(), ms(60), true)
            .unwrap();
        assert_eq!(snapped2, next);
        assert!(!flip.needs_animation());
        assert!(flip.invert_delta().is_identity(1e-9));
    }

    #[test]
    fn atomic_error_rejection_preserves_state() {
        assert_eq!(
            FlipTransition::new(FlipRect::new(0.0, 0.0, -5.0, 10.0)).unwrap_err(),
            MotionError::NonFiniteValue
        );
        let first = FlipRect::new(0.0, 0.0, 100.0, 40.0);
        let target = FlipRect::new(100.0, 50.0, 200.0, 80.0);
        let mut flip = FlipTransition::new(first).unwrap();
        flip.retarget(target, presets::geometry(), ms(100), false)
            .unwrap();
        let before = flip.advance(ms(150)).unwrap();
        let before_vx = flip.x.current().velocity;

        assert_eq!(
            flip.retarget(
                FlipRect::new(10.0, 20.0, 30.0, -1.0),
                presets::geometry(),
                ms(160),
                false,
            )
            .unwrap_err(),
            MotionError::NonFiniteValue
        );
        assert_eq!(flip.current(), before);
        assert_eq!(flip.target(), target);
        assert_eq!(flip.x.current().velocity, before_vx);

        assert_eq!(
            flip.retarget(first, presets::geometry(), ms(120), false)
                .unwrap_err(),
            MotionError::TimeWentBackwards
        );
        assert_eq!(flip.current(), before);
        assert_eq!(flip.target(), target);

        assert_eq!(
            flip.advance(ms(120)).unwrap_err(),
            MotionError::TimeWentBackwards
        );
        assert_eq!(flip.current(), before);
        assert_eq!(flip.target(), target);

        assert_eq!(
            flip.cancel(CancelBehavior::Hold, ms(120)).unwrap_err(),
            MotionError::TimeWentBackwards
        );
        assert!(flip.needs_animation());
    }

    #[test]
    fn cancel_hold_and_finish_and_zero_target_dimensions() {
        let mut flip = FlipTransition::new(FlipRect::new(0.0, 0.0, 100.0, 50.0)).unwrap();
        flip.retarget(
            FlipRect::new(100.0, 100.0, 200.0, 100.0),
            presets::geometry(),
            ms(0),
            false,
        )
        .unwrap();
        let mid = flip.advance(ms(50)).unwrap();
        let held = flip.cancel(CancelBehavior::Hold, ms(50)).unwrap();
        assert_eq!(held, mid);
        assert_eq!(flip.target(), held);
        assert!(!flip.needs_animation());
        assert!(flip.invert_delta().is_identity(1e-9));

        flip.retarget(
            FlipRect::new(10.0, 20.0, 0.0, 0.0),
            presets::geometry(),
            ms(60),
            false,
        )
        .unwrap();
        let delta = flip.invert_delta();
        assert_eq!(delta.scale_x, 1.0);
        assert_eq!(delta.scale_y, 1.0);
        let finished = flip.cancel(CancelBehavior::Finish, ms(70)).unwrap();
        assert_eq!(finished, FlipRect::new(10.0, 20.0, 0.0, 0.0));
        assert!(!flip.needs_animation());
    }
}
