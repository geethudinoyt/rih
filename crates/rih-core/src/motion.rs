//! Time-based motion primitives: easing curves and a damped spring.
//!
//! These are pure functions of their inputs - no clock, no allocation - so a
//! widget owns its animation state and simply steps it whenever the platform
//! delivers a frame tick.

/// Interpolation curve for a transition that runs from `0` to `1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Easing {
    Linear,
    /// Decelerating cubic curve; the default for UI transitions.
    #[default]
    EaseOutCubic,
    EaseInOutCubic,
}

impl Easing {
    /// Maps normalized time `t` to progress, clamping `t` to `[0, 1]`.
    /// Non-finite input maps to `0`.
    pub fn apply(self, t: f32) -> f32 {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            Self::Linear => t,
            Self::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Self::EaseInOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
                }
            }
        }
    }
}

/// Damped harmonic oscillator used to animate a value toward a target.
///
/// The spring is advanced in explicit substeps so a long frame gap cannot make
/// it unstable. [`step`](Self::step) returns `false` once the value has settled
/// at its target, which lets a frame loop stop asking for ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub stiffness: f32,
    pub damping: f32,
    pub value: f32,
    pub velocity: f32,
}

/// Longest single integration substep, in seconds.
const MAX_SUBSTEP: f32 = 1.0 / 240.0;
/// Distance below which a spring is considered settled.
const SETTLE_DISTANCE: f32 = 1.0e-3;
/// Speed below which a spring is considered settled.
const SETTLE_VELOCITY: f32 = 1.0e-2;

impl Spring {
    /// Stiffness and damping for a critically damped ~200 ms UI transition.
    pub const SNAPPY: (f32, f32) = (170.0, 26.0);

    /// Creates a spring at rest at `value`.
    pub fn new(value: f32) -> Self {
        Self {
            stiffness: Self::SNAPPY.0,
            damping: Self::SNAPPY.1,
            value,
            velocity: 0.0,
        }
    }

    /// Advances toward `target` by `delta_secs`, returning `true` while it still needs time.
    ///
    /// Non-finite targets return `false` (nothing to animate toward). A non-positive or
    /// non-finite delta advances nothing but still reports whether the spring is away from
    /// its target, so a loop must guard its own delta. When the spring settles it snaps
    /// exactly onto the target, so callers can compare with `==`.
    pub fn step(&mut self, target: f32, delta_secs: f32) -> bool {
        if !target.is_finite() {
            return false;
        }
        if !delta_secs.is_finite() || delta_secs <= 0.0 {
            return !self.is_settled(target);
        }
        let mut remaining = delta_secs.min(0.25);
        while remaining > 0.0 {
            let dt = remaining.min(MAX_SUBSTEP);
            let accel = self.stiffness * (target - self.value) - self.damping * self.velocity;
            self.velocity += accel * dt;
            self.value += self.velocity * dt;
            remaining -= dt;
        }
        if !self.value.is_finite() || !self.velocity.is_finite() {
            self.value = target;
            self.velocity = 0.0;
            return false;
        }
        if (target - self.value).abs() < SETTLE_DISTANCE && self.velocity.abs() < SETTLE_VELOCITY {
            self.value = target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    /// Whether the spring is at rest at `target`.
    pub fn is_settled(&self, target: f32) -> bool {
        (target - self.value).abs() < SETTLE_DISTANCE && self.velocity.abs() < SETTLE_VELOCITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_hits_its_endpoints_and_clamps_outside_input() {
        for easing in [Easing::Linear, Easing::EaseOutCubic, Easing::EaseInOutCubic] {
            assert_eq!(easing.apply(0.0), 0.0);
            assert_eq!(easing.apply(1.0), 1.0);
            assert_eq!(easing.apply(-3.0), 0.0);
            assert_eq!(easing.apply(4.0), 1.0);
            assert_eq!(easing.apply(f32::NAN), 0.0);
        }
    }

    #[test]
    fn easing_curves_are_monotonic_and_decelerate_toward_the_end() {
        for easing in [Easing::Linear, Easing::EaseOutCubic, Easing::EaseInOutCubic] {
            let samples: Vec<f32> = (0..=20).map(|i| easing.apply(i as f32 / 20.0)).collect();
            assert!(samples.windows(2).all(|pair| pair[0] <= pair[1]));
        }
        // Ease-out covers more than half the distance in the first quarter of the time.
        assert!(Easing::EaseOutCubic.apply(0.25) > 0.5);
        assert!(Easing::EaseInOutCubic.apply(0.25) < 0.25);
    }

    #[test]
    fn spring_converges_onto_its_target_and_reports_settled() {
        let mut spring = Spring::new(0.0);
        let mut steps = 0;
        while spring.step(1.0, 1.0 / 60.0) {
            steps += 1;
            assert!(steps < 600, "spring did not settle");
        }
        assert_eq!(spring.value, 1.0);
        assert_eq!(spring.velocity, 0.0);
        // A ~200 ms transition settles within a few hundred ms.
        assert!(steps < 60, "settled after {steps} frames");
        assert!(!spring.step(1.0, 1.0 / 60.0));
    }

    #[test]
    fn spring_is_stable_under_long_frame_gaps_and_bad_input() {
        let mut spring = Spring::new(0.0);
        // A zero or NaN delta cannot advance the spring, but it is still away from its target.
        assert!(spring.step(1.0, 0.0));
        assert!(spring.step(1.0, f32::NAN));
        // A non-finite target never animates.
        assert!(!spring.step(f32::NAN, 0.1));
        let _ = spring.step(1.0, 10.0);
        assert!(spring.value.is_finite() && spring.velocity.is_finite());
        assert!((spring.value - 1.0).abs() < 0.5, "{}", spring.value);
    }

    #[test]
    fn spring_keeps_moving_after_a_retarget() {
        let mut spring = Spring::new(0.0);
        for _ in 0..4 {
            spring.step(1.0, 1.0 / 60.0);
        }
        let midway = spring.value;
        assert!(midway > 0.0 && midway < 1.0);
        assert!(spring.step(0.0, 1.0 / 60.0));
    }
}
