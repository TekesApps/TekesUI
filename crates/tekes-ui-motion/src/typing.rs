//! Time-based text reveal without owning strings, layout, timers or frames.
//! Callers supply complete display units (graphemes or shaped clusters), never
//! raw UTF-8 bytes. A single append/advance can reveal any number of units.
use crate::MotionError;
use std::{ops::Range, time::Duration};

/// Maximum number of concurrent active arrival spans retained for a single text node.
/// Rapid bursts beyond this cap coalesce the closest neighboring spans without
/// resetting earlier start times or allocating per-character timers.
pub const MAX_ACTIVE_ARRIVAL_SPANS: usize = 64;

/// Centralized smoothstep curve shared by [`TypingEngine`] and arrival-based text reveal.
#[inline]
pub fn arrival_smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Centralized timing, stagger cap, and opacity floor for arrival-based text reveal.
///
/// Normal batches stay immediately laid out and visible at `initial_opacity` (`0.16`),
/// fading each grapheme cluster over `duration` (`230ms`) with an intra-batch head-to-tail
/// stagger capped at `stagger_cap` (`85ms`) so multi-character batches soften without backlog.
/// Reduced Motion stays brief and gentle (`80ms`, `0.60 -> 1.0`, zero sweeping stagger).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrivalRevealConfig {
    pub duration: Duration,
    pub initial_opacity: f32,
    pub stagger_per_unit: Duration,
    pub stagger_cap: Duration,
    pub reduced_duration: Duration,
    pub reduced_initial_opacity: f32,
    pub reduced_stagger_cap: Duration,
}

impl Default for ArrivalRevealConfig {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(230),
            initial_opacity: 0.16,
            stagger_per_unit: Duration::from_millis(10),
            stagger_cap: Duration::from_millis(85),
            reduced_duration: Duration::from_millis(80),
            reduced_initial_opacity: 0.60,
            reduced_stagger_cap: Duration::ZERO,
        }
    }
}

impl ArrivalRevealConfig {
    pub fn validate(self) -> Result<(), MotionError> {
        if !self.initial_opacity.is_finite()
            || !(0.0..=1.0).contains(&self.initial_opacity)
            || !self.reduced_initial_opacity.is_finite()
            || !(0.0..=1.0).contains(&self.reduced_initial_opacity)
            || self.duration > Duration::from_secs(5)
            || self.reduced_duration > Duration::from_secs(5)
            || self.stagger_per_unit > Duration::from_secs(1)
            || self.stagger_cap > Duration::from_secs(5)
            || self.reduced_stagger_cap > Duration::from_secs(5)
        {
            return Err(MotionError::InvalidOptions);
        }
        Ok(())
    }

    pub fn effective(self, reduced_motion: bool) -> (Duration, f32) {
        if reduced_motion {
            (self.reduced_duration, self.reduced_initial_opacity)
        } else {
            (self.duration, self.initial_opacity)
        }
    }

    pub fn effective_stagger_cap(self, reduced_motion: bool) -> Duration {
        if reduced_motion {
            self.reduced_stagger_cap
        } else {
            self.stagger_cap
        }
    }

    /// Total intra-batch head-to-tail stagger for `unit_count` arrived display units.
    pub fn stagger_for_units(self, unit_count: usize, reduced_motion: bool) -> Duration {
        let cap = self.effective_stagger_cap(reduced_motion);
        let gaps = unit_count.saturating_sub(1);
        if gaps == 0 || cap.is_zero() || self.stagger_per_unit.is_zero() {
            return Duration::ZERO;
        }
        let gaps_u32 = u32::try_from(gaps).unwrap_or(u32::MAX);
        self.stagger_per_unit.saturating_mul(gaps_u32).min(cap)
    }
}

/// One active arrival-reveal range addressed in caller-defined display units (UTF-16 offsets).
#[derive(Clone, Debug, PartialEq)]
pub struct ArrivalSpan {
    pub range: Range<usize>,
    pub started_at: Duration,
    pub duration: Duration,
    pub initial_opacity: f32,
    pub stagger: Duration,
}

impl ArrivalSpan {
    /// Head opacity of this span at `now` (fraction `0.0`).
    pub fn opacity_at(&self, now: Duration) -> f32 {
        self.opacity_at_fraction(0.0, now)
    }

    /// Opacity at normalized intra-batch position `fraction` (`0.0` = head, `1.0` = tail).
    /// Even before a tail unit's stagger delay elapses, it renders immediately at `initial_opacity`.
    pub fn opacity_at_fraction(&self, fraction: f32, now: Duration) -> f32 {
        if self.duration.is_zero() || self.initial_opacity >= 1.0 {
            return 1.0;
        }
        let elapsed = now.saturating_sub(self.started_at);
        let delay = if self.stagger.is_zero() || !fraction.is_finite() {
            Duration::ZERO
        } else {
            self.stagger.mul_f64(f64::from(fraction.clamp(0.0, 1.0)))
        };
        if elapsed <= delay {
            return self.initial_opacity.clamp(0.0, 1.0);
        }
        let active = elapsed - delay;
        if active >= self.duration {
            return 1.0;
        }
        let progress =
            arrival_smoothstep(active.as_secs_f64() / self.duration.as_secs_f64()) as f32;
        let floor = self.initial_opacity.clamp(0.0, 1.0);
        (floor + (1.0 - floor) * progress).clamp(0.0, 1.0)
    }

    /// Opacity at display unit offset `index` inside `self.range`.
    pub fn opacity_at_index(&self, index: usize, now: Duration) -> f32 {
        let span = self.range.len().saturating_sub(1);
        let fraction = if span == 0 || index <= self.range.start {
            0.0
        } else if index >= self.range.end.saturating_sub(1) {
            1.0
        } else {
            (index - self.range.start) as f32 / span as f32
        };
        self.opacity_at_fraction(fraction, now)
    }

    pub fn is_complete(&self, now: Duration) -> bool {
        self.duration.is_zero()
            || self.initial_opacity >= 1.0
            || now.saturating_sub(self.started_at) >= self.duration.saturating_add(self.stagger)
    }
}

/// Bounded range-based timeline for [`TypingMode::Arrivals`] text reveal.
///
/// Retains only currently fading spans, never allocates per character, and
/// stops requesting frames once every active span completes.
#[derive(Clone, Debug)]
pub struct ArrivalTimeline {
    config: ArrivalRevealConfig,
    spans: Vec<ArrivalSpan>,
    last_now: Option<Duration>,
    reduced_motion: bool,
}

impl Default for ArrivalTimeline {
    fn default() -> Self {
        Self::new(ArrivalRevealConfig::default()).expect("valid default ArrivalRevealConfig")
    }
}

impl ArrivalTimeline {
    pub fn new(config: ArrivalRevealConfig) -> Result<Self, MotionError> {
        config.validate()?;
        Ok(Self {
            config,
            spans: Vec::new(),
            last_now: None,
            reduced_motion: false,
        })
    }

    pub fn config(&self) -> ArrivalRevealConfig {
        self.config
    }

    pub fn mode(&self) -> TypingMode {
        TypingMode::Arrivals
    }

    pub fn spans(&self) -> &[ArrivalSpan] {
        &self.spans
    }

    pub fn is_active(&self) -> bool {
        !self.spans.is_empty()
    }

    /// Clear all active spans and forget clock history (used when installing a baseline).
    pub fn clear(&mut self) {
        self.spans.clear();
        self.last_now = None;
    }

    /// Drop active spans while retaining clock monotonicity.
    pub fn settle(&mut self) {
        self.spans.clear();
    }

    /// Discard or clamp active spans beyond `max_end` after a non-append revision.
    /// Clamped spans scale their stagger proportionally so retained units never dim backward.
    pub fn truncate_to(&mut self, max_end: usize) {
        self.spans.retain_mut(|span| {
            if span.range.start >= max_end {
                return false;
            }
            if span.range.end > max_end {
                let old_span = span.range.len().saturating_sub(1);
                let new_span = max_end.saturating_sub(span.range.start).saturating_sub(1);
                span.stagger = if old_span == 0 || new_span == 0 {
                    Duration::ZERO
                } else {
                    span.stagger.mul_f64(new_span as f64 / old_span as f64)
                };
                span.range.end = max_end;
            }
            span.range.start < span.range.end
        });
    }

    /// Advance the timeline to `now`, pruning finished spans and adapting smoothly
    /// if Reduced Motion is enabled mid-flight.
    pub fn advance(&mut self, now: Duration, reduced_motion: bool) -> Result<bool, MotionError> {
        if self.last_now.is_some_and(|prev| now < prev) {
            return Err(MotionError::TimeWentBackwards);
        }
        if reduced_motion && !self.reduced_motion {
            for span in &mut self.spans {
                let elapsed = now.saturating_sub(span.started_at);
                let head_current = span.opacity_at_fraction(0.0, now);
                let remaining_total = self.config.reduced_duration.saturating_sub(elapsed);
                let new_stagger = span
                    .stagger
                    .min(self.config.reduced_stagger_cap)
                    .min(remaining_total);
                let new_duration = remaining_total.saturating_sub(new_stagger);
                span.started_at = now;
                span.stagger = new_stagger;
                span.duration = new_duration;
                span.initial_opacity = head_current.max(self.config.reduced_initial_opacity);
            }
        }
        self.reduced_motion = reduced_motion;
        self.last_now = Some(now);
        self.spans.retain(|span| !span.is_complete(now));
        Ok(!self.spans.is_empty())
    }

    /// Record a newly arrived display range without affecting already-timed prefixes.
    /// Uses `range.len()` as the unit estimate; prefer [`Self::record_arrival_units`]
    /// when the caller knows the exact grapheme cluster count.
    pub fn record_arrival(
        &mut self,
        range: Range<usize>,
        now: Duration,
        reduced_motion: bool,
    ) -> Result<bool, MotionError> {
        let units = range.len();
        self.record_arrival_units(range, units, now, reduced_motion)
    }

    /// Record a newly arrived display range containing `unit_count` grapheme clusters,
    /// applying a bounded head-to-tail intra-batch stagger without delaying layout.
    pub fn record_arrival_units(
        &mut self,
        range: Range<usize>,
        unit_count: usize,
        now: Duration,
        reduced_motion: bool,
    ) -> Result<bool, MotionError> {
        self.advance(now, reduced_motion)?;
        if range.is_empty() {
            return Ok(!self.spans.is_empty());
        }
        let (duration, initial_opacity) = self.config.effective(reduced_motion);
        if duration.is_zero() || initial_opacity >= 1.0 {
            return Ok(!self.spans.is_empty());
        }
        let units = unit_count.max(1);
        let stagger = self.config.stagger_for_units(units, reduced_motion);
        let stagger_cap = self.config.effective_stagger_cap(reduced_motion);
        self.truncate_to(range.start);
        if let Some(last) = self.spans.last_mut()
            && last.range.end == range.start
            && last.started_at == now
            && last.duration == duration
            && (last.initial_opacity - initial_opacity).abs() < f32::EPSILON
        {
            let added = u32::try_from(units).unwrap_or(u32::MAX);
            last.range.end = range.end;
            last.stagger = last
                .stagger
                .saturating_add(self.config.stagger_per_unit.saturating_mul(added))
                .min(stagger_cap);
        } else {
            self.spans.push(ArrivalSpan {
                range,
                started_at: now,
                duration,
                initial_opacity,
                stagger,
            });
        }
        while self.spans.len() > MAX_ACTIVE_ARRIVAL_SPANS {
            let mut best = 0usize;
            let mut best_key = (true, Duration::MAX);
            for i in 0..self.spans.len() - 1 {
                let not_contiguous = self.spans[i].range.end != self.spans[i + 1].range.start;
                let dt = self.spans[i + 1]
                    .started_at
                    .saturating_sub(self.spans[i].started_at);
                let key = (not_contiguous, dt);
                if key < best_key {
                    best_key = key;
                    best = i;
                }
            }
            let next = self.spans.remove(best + 1);
            // Keep the earlier start time, higher starting opacity, shortest remaining
            // duration, and non-increasing stagger so merging never dims backward.
            let prev = &mut self.spans[best];
            prev.range.end = prev.range.end.max(next.range.end);
            prev.initial_opacity = prev.initial_opacity.max(next.initial_opacity);
            prev.duration = prev.duration.min(next.duration);
            prev.stagger = prev.stagger.min(next.stagger);
        }
        Ok(!self.spans.is_empty())
    }

    /// Sample opacity for a single display unit index at `now`.
    pub fn opacity_at(&self, index: usize, now: Duration) -> f32 {
        let idx = self.spans.partition_point(|span| span.range.end <= index);
        self.spans
            .get(idx)
            .filter(|span| span.range.contains(&index))
            .map_or(1.0, |span| span.opacity_at_index(index, now))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TypingMode {
    Arrivals,
    Paced,
}
#[derive(Clone, Copy, Debug)]
pub struct TypingConfig {
    pub mode: TypingMode,
    pub units_per_second: f64,
    pub fade_duration: Duration,
    /// Optional backlog ceiling; None preserves a fully paced scripted reveal.
    pub max_latency: Option<Duration>,
}
impl Default for TypingConfig {
    fn default() -> Self {
        Self {
            mode: TypingMode::Paced,
            units_per_second: 28.0,
            fade_duration: Duration::from_millis(180),
            max_latency: None,
        }
    }
}
impl TypingConfig {
    fn validate(self) -> Result<(), MotionError> {
        if !self.units_per_second.is_finite()
            || !(1.0..=10000.0).contains(&self.units_per_second)
            || self.fade_duration > Duration::from_secs(5)
        {
            return Err(MotionError::InvalidOptions);
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct TypingEngine {
    config: TypingConfig,
    due: Vec<Duration>,
    visible: usize,
    settled_prefix: usize,
    clock: Duration,
    last_host: Duration,
    paused: bool,
    reduced: bool,
}
impl TypingEngine {
    pub fn new(config: TypingConfig) -> Result<Self, MotionError> {
        config.validate()?;
        Ok(Self {
            config,
            due: Vec::new(),
            visible: 0,
            settled_prefix: 0,
            clock: Duration::ZERO,
            last_host: Duration::ZERO,
            paused: false,
            reduced: false,
        })
    }
    pub fn available(&self) -> usize {
        self.due.len()
    }
    pub fn visible(&self) -> usize {
        self.visible
    }
    pub fn logical_time(&self) -> Duration {
        self.clock
    }
    pub fn is_paused(&self) -> bool {
        self.paused
    }
    pub fn append(&mut self, units: usize, now: Duration) -> Result<usize, MotionError> {
        if self.due.len().checked_add(units).is_none_or(|n| n > 65536) {
            return Err(MotionError::InvalidOptions);
        }
        self.advance(now)?;
        let interval = Duration::from_secs_f64(1.0 / self.config.units_per_second);
        let mut next = self
            .due
            .last()
            .map(|at| at.saturating_add(interval))
            .unwrap_or(self.clock);
        for _ in 0..units {
            let at =
                if self.reduced || self.config.mode == TypingMode::Arrivals || next <= self.clock {
                    self.clock
                } else {
                    next
                };
            let at = if let Some(limit) = self.config.max_latency {
                at.min(self.clock.saturating_add(limit))
            } else {
                at
            };
            self.due.push(at);
            next = at.saturating_add(interval);
        }
        self.advance(now)
    }
    pub fn advance(&mut self, now: Duration) -> Result<usize, MotionError> {
        if now < self.last_host {
            return Err(MotionError::TimeWentBackwards);
        }
        if !self.paused {
            self.clock = self
                .clock
                .checked_add(now - self.last_host)
                .ok_or(MotionError::InvalidOptions)?;
        }
        self.last_host = now;
        if !self.paused {
            self.visible = self.due.partition_point(|at| *at <= self.clock);
            if self.reduced {
                self.settled_prefix = self.visible;
            }
        }
        Ok(self.visible)
    }
    pub fn opacity(&self, index: usize) -> f64 {
        if index >= self.visible {
            return 0.0;
        }
        if index < self.settled_prefix || self.reduced || self.config.fade_duration.is_zero() {
            return 1.0;
        }
        let t = (self.clock.saturating_sub(self.due[index]).as_secs_f64()
            / self.config.fade_duration.as_secs_f64())
        .clamp(0.0, 1.0);
        // Smoothstep, opacity only: stable text baselines and no layout drift.
        arrival_smoothstep(t)
    }
    pub fn needs_frame(&self) -> bool {
        !self.paused
            && (self.visible < self.due.len()
                || (self.visible > 0 && self.opacity(self.visible - 1) < 1.0))
    }
    pub fn pause(&mut self, now: Duration) -> Result<(), MotionError> {
        self.advance(now)?;
        self.paused = true;
        Ok(())
    }
    pub fn resume(&mut self, now: Duration) -> Result<(), MotionError> {
        self.advance(now)?;
        self.paused = false;
        self.advance(now)?;
        Ok(())
    }
    pub fn set_config(&mut self, config: TypingConfig) -> Result<(), MotionError> {
        config.validate()?;
        self.config = config;
        let interval = Duration::from_secs_f64(1.0 / config.units_per_second);
        for index in self.visible..self.due.len() {
            let offset = if config.mode == TypingMode::Arrivals {
                Duration::ZERO
            } else {
                interval.mul_f64((index - self.visible) as f64)
            };
            let offset = config.max_latency.map_or(offset, |limit| offset.min(limit));
            self.due[index] = self.clock.saturating_add(offset);
        }
        Ok(())
    }
    pub fn set_reduced_motion(&mut self, reduced: bool) -> Result<(), MotionError> {
        self.reduced = reduced;
        if reduced {
            for at in &mut self.due[self.visible..] {
                *at = self.clock;
            }
            self.visible = self.due.len();
            self.settled_prefix = self.visible;
        }
        Ok(())
    }
    pub fn flush(&mut self, now: Duration) -> Result<(), MotionError> {
        self.advance(now)?;
        for at in &mut self.due[self.visible..] {
            *at = self.clock;
        }
        self.visible = self.due.len();
        Ok(())
    }
}
