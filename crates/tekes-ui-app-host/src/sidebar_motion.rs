//! Host layout presentation. Semantics remain in Host; DS owns the motion recipe.
use std::time::Duration;
use tekes_ui_motion::{
    Motion, MotionError, MotionOptions, MotionSpec, Spring, state_transition::StateTransition,
};
use tekes_ui_tokens::proposal;

pub(crate) struct SidebarMotion {
    sides: [StateTransition<f64>; 2],
}
impl SidebarMotion {
    pub fn new(leading: bool, trailing: bool) -> Self {
        Self {
            sides: [leading, trailing].map(|on| {
                StateTransition::new(if on { 1. } else { 0. }, Duration::ZERO, false).unwrap()
            }),
        }
    }
    pub fn retarget(&mut self, side: usize, on: bool, now: Duration) -> Result<(), MotionError> {
        let velocity = self.sides[side].advance(now)?.sample.velocity;
        let seconds = proposal::control_duration("disclosure_reveal").expect("DS reveal duration");
        // Critically damped spring paired with the DS disclosure reveal logical
        // duration so mid-flight retargets preserve velocity without overshooting.
        let motion =
            Motion::new(MotionSpec::Spring(Spring::new(3.5, 1.0)?)).with_options(MotionOptions {
                logical_duration: Some(Duration::from_secs_f64(f64::from(seconds))),
                ..MotionOptions::default()
            });
        self.sides[side].animate_to_with_velocity(
            if on { 1. } else { 0. },
            velocity,
            motion,
            now,
        )?;
        Ok(())
    }
    pub fn sample(
        &mut self,
        now: Duration,
        reduced: bool,
        active: bool,
    ) -> Result<[f32; 2], MotionError> {
        for side in &mut self.sides {
            side.set_reduced_motion(reduced, now)?;
            side.set_paused(!active, now)?;
            side.advance(now)?;
        }
        Ok(self
            .sides
            .each_ref()
            .map(|s| s.current().value.clamp(0., 1.) as f32))
    }
    pub fn needs_frame(&self) -> bool {
        self.sides.iter().any(StateTransition::needs_frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverses_from_current_geometry_without_moving_other_side() {
        let mut s = SidebarMotion::new(false, true);
        s.retarget(0, true, Duration::ZERO).unwrap();
        let midway = s.sample(Duration::from_millis(60), false, true).unwrap();
        assert!(midway[0] > 0. && midway[0] < 1.);
        assert_eq!(midway[1], 1.);
        s.retarget(0, false, Duration::from_millis(60)).unwrap();
        assert_eq!(
            s.sample(Duration::from_millis(60), false, true).unwrap(),
            midway
        );
        assert_eq!(
            s.sample(Duration::from_secs(1), false, true).unwrap(),
            [0., 1.]
        );
        assert!(!s.needs_frame());
    }
    #[test]
    fn reduced_motion_finishes_and_inactive_time_does_not_advance() {
        let mut s = SidebarMotion::new(false, true);
        s.retarget(0, true, Duration::ZERO).unwrap();
        let before = s.sample(Duration::from_millis(40), false, false).unwrap();
        assert!(!s.needs_frame());
        assert_eq!(
            s.sample(Duration::from_secs(3), false, false).unwrap(),
            before
        );
        assert_eq!(
            s.sample(Duration::from_secs(3), false, true).unwrap(),
            before
        );
        assert_eq!(
            s.sample(Duration::from_secs(3), true, true).unwrap(),
            [1., 1.]
        );
        s.retarget(1, false, Duration::from_secs(3)).unwrap();
        assert_eq!(
            s.sample(Duration::from_secs(3), true, true).unwrap(),
            [1., 0.]
        );
        assert!(!s.needs_frame());
    }
    #[test]
    fn mid_flight_retarget_preserves_velocity_continuously() {
        let mut s = SidebarMotion::new(false, true);
        s.retarget(0, true, Duration::ZERO).unwrap();
        let midway = s.sample(Duration::from_millis(60), false, true).unwrap();
        let velocity_before = s.sides[0].current().velocity;
        assert!(velocity_before > 0.5);

        s.retarget(0, false, Duration::from_millis(60)).unwrap();
        assert!((s.sides[0].current().value - f64::from(midway[0])).abs() < 1e-6);
        assert!((s.sides[0].current().velocity - velocity_before).abs() < 1e-6);

        // Positive inherited velocity carries forward briefly before reversing.
        let shortly_after = s.sample(Duration::from_millis(65), false, true).unwrap();
        assert!(shortly_after[0] > midway[0]);

        assert_eq!(
            s.sample(Duration::from_secs(1), false, true).unwrap(),
            [0., 1.]
        );
        assert!(!s.needs_frame());
    }
}
