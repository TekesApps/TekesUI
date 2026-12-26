//! Explicit navigation shares the original viewport, input ownership and motion.
use super::*;
use crate::{Insets, control_motion::ProgressTransition};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tekes_ui_motion::{Motion, MotionOptions, MotionSpec, Spring};
static NEXT_REVEAL: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollRevealPlacement {
    #[default]
    Nearest,
    Centered,
    /// Align only the selected axis to the comfort-zone start, even when
    /// already visible. The other document offset is retained.
    Start(crate::extended::Axis),
}
/// Document-local target placement. Margins define the viewport's comfort zone;
/// they never change content layout or the legacy focus-ring reveal contract.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollRevealOptions {
    pub placement: ScrollRevealPlacement,
    pub margins: Insets,
    /// Uses the existing JSON geometry duration and standard reveal easing.
    /// Reduced Motion always completes immediately. The host supplies tick().
    pub animated: bool,
}
impl Default for ScrollRevealOptions {
    fn default() -> Self {
        Self {
            placement: ScrollRevealPlacement::Nearest,
            margins: Insets::ZERO,
            animated: true,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollRevealError {
    InvalidRect,
    InvalidMargins,
    UnlaidOut,
    IdentityExhausted,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollRevealResult {
    pub changed: bool,
    pub clamped: bool,
    pub animated: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadingPageMotion {
    /// Respects system Reduce Motion by settling immediately when enabled.
    #[default]
    Standard,
    /// Uses a shorter (~180ms), zero-overshoot ease-out transition even when
    /// system Reduce Motion is enabled, for opt-in reading page transitions.
    SimplifiedWhenReduced,
}

#[derive(Clone, Debug)]
pub(super) struct RevealTransition {
    to: Point,
    elapsed: Duration,
    primed: bool,
    allow_when_reduced: bool,
    x: ProgressTransition,
    y: ProgressTransition,
}
impl RevealTransition {
    pub(super) fn new(from: Point, to: Point, velocity: Point) -> Self {
        let duration = Duration::from_secs_f64(f64::from(
            proposal::duration("geometry")
                .expect("existing geometry duration")
                .max(0.001),
        ));
        let motion = Motion::new(MotionSpec::Spring(
            Spring::new(11.5, 1.0).expect("validated scroll reveal spring"),
        ))
        .with_options(MotionOptions {
            logical_duration: Some(duration),
            max_duration: duration,
            ..MotionOptions::default()
        });
        let start_axis = |start: f32, target: f32, vel: f32| {
            let mut axis = ProgressTransition::new(f64::from(start));
            if start != target || vel != 0.0 {
                axis.retarget_with_velocity(
                    f64::from(target),
                    f64::from(vel),
                    motion,
                    Duration::ZERO,
                    false,
                )
                .expect("new monotonic transition");
            }
            axis
        };
        Self {
            to,
            elapsed: Duration::ZERO,
            primed: true,
            allow_when_reduced: false,
            x: start_axis(from.x, to.x, velocity.x),
            y: start_axis(from.y, to.y, velocity.y),
        }
    }
    /// Short, monotonic, zero-overshoot ease-out transition using the existing
    /// Design System curve (`disclosure_reveal` / `standard`) and duration token
    /// (`listExpansion` = 0.3s, or simplified ~0.18s when reduced). Caps the
    /// very first tick so a long idle gap before starting never snaps straight
    /// to the endpoint.
    pub(super) fn new_ease_out(
        from: Point,
        to: Point,
        duration: Duration,
        curve: [f32; 4],
        allow_when_reduced: bool,
    ) -> Self {
        let motion = Motion::new(MotionSpec::Tween {
            duration,
            curve: tekes_ui_motion::TimingCurve::cubic_bezier(
                f64::from(curve[0]),
                f64::from(curve[1]),
                f64::from(curve[2]),
                f64::from(curve[3]),
            )
            .expect("validated Design System ease-out curve"),
        });
        let start_axis = |start: f32, target: f32| {
            let mut axis = ProgressTransition::new(f64::from(start));
            if start != target {
                axis.retarget(f64::from(target), motion, Duration::ZERO, false)
                    .expect("new monotonic ease-out transition");
            }
            axis
        };
        Self {
            to,
            elapsed: Duration::ZERO,
            primed: false,
            allow_when_reduced,
            x: start_axis(from.x, to.x),
            y: start_axis(from.y, to.y),
        }
    }
    pub(super) fn allow_when_reduced(&self) -> bool {
        self.allow_when_reduced
    }
    pub(super) fn target(&self) -> Point {
        self.to
    }
    pub(super) fn velocity(&self) -> Point {
        Point::new(self.x.velocity() as f32, self.y.velocity() as f32)
    }
    pub(super) fn sample(&mut self, dt: f32) -> (Point, bool) {
        let step = if !self.primed {
            self.primed = true;
            dt.min(1.0 / 60.0)
        } else {
            dt
        };
        let elapsed = Duration::try_from_secs_f64(f64::from(step))
            .ok()
            .and_then(|delta| self.elapsed.checked_add(delta));
        let Some(elapsed) = elapsed else {
            return (self.to, true);
        };
        self.elapsed = elapsed;
        let x = self
            .x
            .advance(elapsed)
            .expect("monotonic host elapsed time") as f32;
        let y = self
            .y
            .advance(elapsed)
            .expect("monotonic host elapsed time") as f32;
        (
            Point::new(x, y),
            !self.x.needs_animation() && !self.y.needs_animation(),
        )
    }
}
impl ScrollView {
    /// Explicit navigation, without focusing or editing any content. Old
    /// momentum is fenced until a fresh non-momentum gesture. Fresh wheel input
    /// wins over animation; another reveal retargets from the current position.
    /// Invalid requests have no side effects. Layout changes and cancel stop it.
    pub fn reveal_with(
        &mut self,
        rect: Rect,
        options: ScrollRevealOptions,
    ) -> Result<ScrollRevealResult, ScrollRevealError> {
        let (target, clamped) = self.reveal_target(rect, options)?;
        let generation = reserve_reveal_identities(1)?;
        let prepared = self.prepare_reveal_commit(target, clamped, options, generation);
        Ok(self.commit_reveal(prepared))
    }
    pub(crate) fn prepare_reveal_commit(
        &self,
        target: Point,
        clamped: bool,
        options: ScrollRevealOptions,
        generation: u64,
    ) -> PreparedReveal {
        let changed = target != self.offset || self.overscroll != Point::default();
        let animated = options.animated && !self.reduced_motion && target != self.offset;
        let velocity = self
            .reveal_animation
            .as_ref()
            .map_or(Point::default(), RevealTransition::velocity);
        PreparedReveal {
            generation,
            target,
            animation: animated.then(|| RevealTransition::new(self.offset, target, velocity)),
            result: ScrollRevealResult {
                changed,
                clamped,
                animated,
            },
        }
    }
    pub(crate) fn commit_reveal(&mut self, prepared: PreparedReveal) -> ScrollRevealResult {
        self.cancel();
        self.reveal_generation = prepared.generation;
        self.ignore_momentum = true;
        self.reveal_animation = prepared.animation;
        if !prepared.result.animated {
            // Validated against the same limits before commit. Assignment avoids
            // cancellation from subtract/add rounding at large finite offsets.
            self.offset = prepared.target;
        }
        prepared.result
    }
    /// Smoothly animate vertical scroll offset for opt-in paged reading using
    /// the existing Design System ease-out curve and duration token. Returns
    /// `true` only when a new in-flight animation was started (same-target calls
    /// never restart; sub-0.5pt deltas settle immediately). Under
    /// `ReadingPageMotion::Standard`, reduced motion settles immediately; under
    /// `ReadingPageMotion::SimplifiedWhenReduced`, reduced motion uses a
    /// shorter (~180ms) zero-overshoot ease-out transition.
    pub(crate) fn animate_page_y(&mut self, target_y: f32, policy: ReadingPageMotion) -> bool {
        if !target_y.is_finite() {
            return false;
        }
        let clamped = target_y.clamp(0.0, self.limit().y);
        if self.reduced_motion && policy == ReadingPageMotion::Standard {
            self.page_animation = None;
            let _ = self.scroll_by(0.0, clamped - self.offset.y);
            return false;
        }
        if (clamped - self.offset.y).abs() <= 0.5 {
            self.page_animation = None;
            let _ = self.scroll_by(0.0, clamped - self.offset.y);
            return false;
        }
        if let Some(anim) = &self.page_animation
            && (anim.target().y - clamped).abs() <= 0.5
        {
            return false;
        }
        let base_secs = proposal::duration("listExpansion")
            .unwrap_or(0.3)
            .max(0.001);
        let reduced_secs = (base_secs * 0.6).max(proposal::duration("stateChange").unwrap_or(0.15));
        let secs = if self.reduced_motion {
            reduced_secs
        } else {
            base_secs
        };
        let curve = proposal::control_easing("disclosure_reveal").unwrap_or([0.16, 1.0, 0.3, 1.0]);
        self.page_animation = Some(RevealTransition::new_ease_out(
            self.offset,
            Point::new(self.offset.x, clamped),
            Duration::from_secs_f64(f64::from(secs)),
            curve,
            policy == ReadingPageMotion::SimplifiedWhenReduced,
        ));
        true
    }
    pub(crate) fn is_page_animating(&self) -> bool {
        self.page_animation.is_some()
    }
    pub(crate) fn is_page_animating_to_y(&self, target_y: f32) -> bool {
        self.page_animation
            .as_ref()
            .is_some_and(|anim| (anim.target().y - target_y).abs() <= 0.5)
    }
    pub(crate) fn cancel_page_animation(&mut self) {
        self.page_animation = None;
    }
    pub(crate) fn reveal_target(
        &self,
        rect: Rect,
        options: ScrollRevealOptions,
    ) -> Result<(Point, bool), ScrollRevealError> {
        let valid = [
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        ]
        .into_iter()
        .all(f32::is_finite);
        if !valid || rect.size.width < 0. || rect.size.height < 0. {
            return Err(ScrollRevealError::InvalidRect);
        }
        if self.viewport.width <= 0. || self.viewport.height <= 0. {
            return Err(ScrollRevealError::UnlaidOut);
        }
        let m = options.margins;
        if [m.top, m.right, m.bottom, m.left]
            .into_iter()
            .any(|v| !v.is_finite() || v < 0.)
            || f64::from(m.left) + f64::from(m.right) >= f64::from(self.viewport.width)
            || f64::from(m.top) + f64::from(m.bottom) >= f64::from(self.viewport.height)
        {
            return Err(ScrollRevealError::InvalidMargins);
        }
        let axis = |start: f32,
                    length: f32,
                    offset: f32,
                    view: f32,
                    before: f32,
                    after: f32,
                    limit: f32| {
            let (start, end, offset, view, before, after, limit) = (
                f64::from(start),
                f64::from(start) + f64::from(length),
                f64::from(offset),
                f64::from(view),
                f64::from(before),
                f64::from(after),
                f64::from(limit),
            );
            let near = offset + before;
            let far = offset + view - after;
            let wanted = match options.placement {
                ScrollRevealPlacement::Start(_) => start - before,
                ScrollRevealPlacement::Centered => (start + end - view - before + after) * 0.5,
                ScrollRevealPlacement::Nearest
                    if (start >= near && end <= far) || (start <= near && end >= far) =>
                {
                    offset
                }
                ScrollRevealPlacement::Nearest => {
                    let leading = start - before;
                    let trailing = end - view + after;
                    if (leading - offset).abs() < (trailing - offset).abs() {
                        leading
                    } else {
                        trailing
                    }
                }
            };
            let applied = wanted.clamp(0., limit);
            (applied as f32, (wanted - applied).abs() > 0.001)
        };
        let limit = self.limit();
        let (mut x, mut cx) = axis(
            rect.origin.x,
            rect.size.width,
            self.offset.x,
            self.viewport.width,
            m.left,
            m.right,
            limit.x,
        );
        let (mut y, mut cy) = axis(
            rect.origin.y,
            rect.size.height,
            self.offset.y,
            self.viewport.height,
            m.top,
            m.bottom,
            limit.y,
        );
        match options.placement {
            ScrollRevealPlacement::Start(crate::extended::Axis::Vertical) => {
                x = self.offset.x;
                cx = false;
            }
            ScrollRevealPlacement::Start(crate::extended::Axis::Horizontal) => {
                y = self.offset.y;
                cy = false;
            }
            _ => {}
        }
        Ok((Point::new(x, y), cx || cy))
    }
    pub(crate) fn reveal_identity(&self) -> u64 {
        self.reveal_generation
    }
    pub(crate) fn reveal_in_flight(&self) -> bool {
        self.reveal_animation.is_some()
    }
    pub(crate) fn cancel_reveal(&mut self, generation: u64) {
        if self.reveal_generation == generation {
            self.reveal_animation = None;
        }
    }
    pub(super) fn finish_reveal(&mut self) -> bool {
        let Some(animation) = self.reveal_animation.take() else {
            return false;
        };
        self.scroll_by(
            animation.to.x - self.offset.x,
            animation.to.y - self.offset.y,
        )
    }
}

#[derive(Debug)]
pub(crate) struct PreparedReveal {
    generation: u64,
    target: Point,
    animation: Option<RevealTransition>,
    result: ScrollRevealResult,
}
pub(crate) fn reserve_reveal_identities(count: usize) -> Result<u64, ScrollRevealError> {
    let count = u64::try_from(count).map_err(|_| ScrollRevealError::IdentityExhausted)?;
    NEXT_REVEAL
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| {
            id.checked_add(count)
        })
        .map_err(|_| ScrollRevealError::IdentityExhausted)
}
