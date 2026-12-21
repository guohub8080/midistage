use crate::model::{TempoCurveKind, TempoPoint};

const DEFAULT_BPM: f64 = 120.0;
const MIN_BPM: f64 = 1.0;
const MAX_BPM: f64 = 999.0;
const BPM_EPSILON: f64 = 1e-9;

#[derive(Debug, Clone, PartialEq)]
struct TempoSegment {
    start_tick: u64,
    end_tick: Option<u64>,
    start_sec: f64,
    end_sec: Option<f64>,
    start_bpm: f64,
    end_bpm: f64,
    is_ramp: bool,
}

#[derive(Debug, Clone)]
pub struct TempoMap {
    ppqn: f64,
    segments: Vec<TempoSegment>,
}

fn sanitize_bpm(bpm: f64) -> f64 {
    if !bpm.is_finite() || bpm <= 0.0 {
        return DEFAULT_BPM;
    }
    bpm.clamp(MIN_BPM, MAX_BPM)
}

impl TempoMap {
    pub fn from_points(ppqn: u32, points: &[TempoPoint]) -> Self {
        let safe_ppqn = ppqn.max(1) as f64;
        let mut sorted: Vec<TempoPoint> = points
            .iter()
            .map(|point| TempoPoint {
                tick: point.tick,
                bpm: sanitize_bpm(point.bpm),
                curve: point.curve,
            })
            .collect();

        sorted.sort_by_key(|point| point.tick);

        // Deduplicate points at the same tick, keeping the latest event.
        let mut deduped: Vec<TempoPoint> = Vec::with_capacity(sorted.len() + 1);
        for point in sorted {
            if let Some(last) = deduped.last_mut() {
                if last.tick == point.tick {
                    *last = point;
                    continue;
                }
            }
            deduped.push(point);
        }

        if deduped.first().map(|p| p.tick) != Some(0) {
            deduped.insert(
                0,
                TempoPoint {
                    tick: 0,
                    bpm: DEFAULT_BPM,
                    curve: TempoCurveKind::Step,
                },
            );
        }

        let mut segments = Vec::with_capacity(deduped.len());
        let mut acc_sec = 0.0_f64;

        for idx in 0..deduped.len() {
            let current = &deduped[idx];
            let next = deduped.get(idx + 1);
            let start_bpm = current.bpm;

            match next {
                Some(next_point) => {
                    let span_ticks = next_point.tick.saturating_sub(current.tick);
                    let use_ramp = current.curve == TempoCurveKind::LinearBpm
                        && span_ticks > 0
                        && (next_point.bpm - start_bpm).abs() > BPM_EPSILON;
                    let end_bpm = if use_ramp { next_point.bpm } else { start_bpm };
                    let delta_sec =
                        segment_duration_seconds(safe_ppqn, span_ticks as f64, start_bpm, end_bpm, use_ramp);
                    let end_sec = acc_sec + delta_sec;

                    segments.push(TempoSegment {
                        start_tick: current.tick,
                        end_tick: Some(next_point.tick),
                        start_sec: acc_sec,
                        end_sec: Some(end_sec),
                        start_bpm,
                        end_bpm,
                        is_ramp: use_ramp,
                    });
                    acc_sec = end_sec;
                }
                None => {
                    segments.push(TempoSegment {
                        start_tick: current.tick,
                        end_tick: None,
                        start_sec: acc_sec,
                        end_sec: None,
                        start_bpm,
                        end_bpm: start_bpm,
                        is_ramp: false,
                    });
                }
            }
        }

        Self {
            ppqn: safe_ppqn,
            segments,
        }
    }

    pub fn constant(ppqn: u32, bpm: f64) -> Self {
        Self::from_points(
            ppqn,
            &[TempoPoint {
                tick: 0,
                bpm,
                curve: TempoCurveKind::Step,
            }],
        )
    }

    pub fn tick_to_seconds(&self, tick: f64) -> f64 {
        if !tick.is_finite() || tick <= 0.0 {
            return 0.0;
        }
        let seg_idx = self.segment_index_for_tick(tick);
        let seg = &self.segments[seg_idx];
        let rel_ticks = (tick - seg.start_tick as f64).max(0.0);

        if !seg.is_ramp {
            let sec_per_tick = 60.0 / (seg.start_bpm * self.ppqn);
            return seg.start_sec + rel_ticks * sec_per_tick;
        }

        let Some(end_tick) = seg.end_tick else {
            let sec_per_tick = 60.0 / (seg.start_bpm * self.ppqn);
            return seg.start_sec + rel_ticks * sec_per_tick;
        };

        let span_ticks = (end_tick - seg.start_tick) as f64;
        if span_ticks <= 0.0 || (seg.end_bpm - seg.start_bpm).abs() <= BPM_EPSILON {
            let sec_per_tick = 60.0 / (seg.start_bpm * self.ppqn);
            return seg.start_sec + rel_ticks * sec_per_tick;
        }

        let frac = (rel_ticks / span_ticks).clamp(0.0, 1.0);
        let bpm_at_tick = seg.start_bpm + (seg.end_bpm - seg.start_bpm) * frac;
        let total_quarters = span_ticks / self.ppqn;
        let delta_sec =
            (60.0 * total_quarters / (seg.end_bpm - seg.start_bpm)) * (bpm_at_tick / seg.start_bpm).ln();

        if delta_sec.is_finite() {
            seg.start_sec + delta_sec
        } else {
            seg.start_sec
        }
    }

    pub fn seconds_to_tick(&self, seconds: f64) -> f64 {
        if !seconds.is_finite() || seconds <= 0.0 {
            return 0.0;
        }
        let seg_idx = self.segment_index_for_seconds(seconds);
        let seg = &self.segments[seg_idx];
        let rel_sec = (seconds - seg.start_sec).max(0.0);

        if !seg.is_ramp {
            let ticks_per_sec = (seg.start_bpm * self.ppqn) / 60.0;
            return seg.start_tick as f64 + rel_sec * ticks_per_sec;
        }

        let Some(end_tick) = seg.end_tick else {
            let ticks_per_sec = (seg.start_bpm * self.ppqn) / 60.0;
            return seg.start_tick as f64 + rel_sec * ticks_per_sec;
        };

        let span_ticks = (end_tick - seg.start_tick) as f64;
        let bpm_diff = seg.end_bpm - seg.start_bpm;
        if span_ticks <= 0.0 || bpm_diff.abs() <= BPM_EPSILON {
            let ticks_per_sec = (seg.start_bpm * self.ppqn) / 60.0;
            return seg.start_tick as f64 + rel_sec * ticks_per_sec;
        }

        let total_quarters = span_ticks / self.ppqn;
        let exponent = (bpm_diff * rel_sec) / (60.0 * total_quarters);
        let bpm_target = seg.start_bpm * exponent.exp();
        let frac = ((bpm_target - seg.start_bpm) / bpm_diff).clamp(0.0, 1.0);

        if frac.is_finite() {
            seg.start_tick as f64 + frac * span_ticks
        } else {
            seg.start_tick as f64
        }
    }

    pub fn bpm_at_tick(&self, tick: f64) -> f64 {
        if !tick.is_finite() || tick <= 0.0 {
            return self.segments.first().map(|s| s.start_bpm).unwrap_or(DEFAULT_BPM);
        }
        let seg = &self.segments[self.segment_index_for_tick(tick)];
        if !seg.is_ramp {
            return seg.start_bpm;
        }
        let Some(end_tick) = seg.end_tick else {
            return seg.start_bpm;
        };
        let span = (end_tick - seg.start_tick) as f64;
        if span <= 0.0 {
            return seg.start_bpm;
        }
        let frac = ((tick - seg.start_tick as f64) / span).clamp(0.0, 1.0);
        seg.start_bpm + (seg.end_bpm - seg.start_bpm) * frac
    }

    fn segment_index_for_tick(&self, tick: f64) -> usize {
        let idx = self
            .segments
            .partition_point(|seg| (seg.start_tick as f64) <= tick);
        idx.saturating_sub(1).min(self.segments.len().saturating_sub(1))
    }

    fn segment_index_for_seconds(&self, seconds: f64) -> usize {
        let idx = self
            .segments
            .partition_point(|seg| seg.start_sec <= seconds);
        idx.saturating_sub(1).min(self.segments.len().saturating_sub(1))
    }
}

fn segment_duration_seconds(
    ppqn: f64,
    span_ticks: f64,
    start_bpm: f64,
    end_bpm: f64,
    is_ramp: bool,
) -> f64 {
    if span_ticks <= 0.0 {
        return 0.0;
    }
    let quarters = span_ticks / ppqn;
    if !is_ramp || (end_bpm - start_bpm).abs() <= BPM_EPSILON {
        return (60.0 * quarters) / start_bpm;
    }
    let sec = (60.0 * quarters / (end_bpm - start_bpm)) * (end_bpm / start_bpm).ln();
    if sec.is_finite() && sec >= 0.0 {
        sec
    } else {
        (60.0 * quarters) / start_bpm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_tempo_round_trip_no_drift() {
        let map = TempoMap::from_points(
            480,
            &[
                TempoPoint {
                    tick: 0,
                    bpm: 120.0,
                    curve: TempoCurveKind::Step,
                },
                TempoPoint {
                    tick: 1920,
                    bpm: 60.0,
                    curve: TempoCurveKind::Step,
                },
                TempoPoint {
                    tick: 3840,
                    bpm: 180.0,
                    curve: TempoCurveKind::Step,
                },
            ],
        );

        assert!((map.tick_to_seconds(1920.0) - 2.0).abs() < 1e-12);
        assert!((map.tick_to_seconds(3840.0) - 6.0).abs() < 1e-12);
        assert!((map.tick_to_seconds(5760.0) - (6.0 + 4.0 / 3.0)).abs() < 1e-12);

        for tick in [0.0, 240.0, 1920.0, 2880.0, 3840.0, 9600.0] {
            let sec = map.tick_to_seconds(tick);
            let recovered = map.seconds_to_tick(sec);
            assert!((recovered - tick).abs() < 1e-6, "tick={tick}, recovered={recovered}");
        }
    }

    #[test]
    fn linear_bpm_ramp_and_equal_bpm_degenerate_guard() {
        let map = TempoMap::from_points(
            480,
            &[
                TempoPoint {
                    tick: 0,
                    bpm: 60.0,
                    curve: TempoCurveKind::LinearBpm,
                },
                TempoPoint {
                    tick: 1920,
                    bpm: 120.0,
                    curve: TempoCurveKind::LinearBpm,
                },
                // Equal BPM ramp segment: must never produce NaN (0/0 guard).
                TempoPoint {
                    tick: 3840,
                    bpm: 120.0,
                    curve: TempoCurveKind::LinearBpm,
                },
                TempoPoint {
                    tick: 5760,
                    bpm: 90.0,
                    curve: TempoCurveKind::Step,
                },
            ],
        );

        // Analytical duration for 4 quarters ramping linearly 60 -> 120 BPM: (60 * 4 / 60) * ln(2) = 4 * ln(2).
        let expected_ramp_sec = 4.0 * 2.0_f64.ln();
        assert!((map.tick_to_seconds(1920.0) - expected_ramp_sec).abs() < 1e-12);
        assert!((map.tick_to_seconds(3840.0) - (expected_ramp_sec + 2.0)).abs() < 1e-12);

        let mut prev_sec = -1.0;
        for step in 0..=80 {
            let tick = step as f64 * 96.0;
            let sec = map.tick_to_seconds(tick);
            assert!(sec.is_finite());
            assert!(sec >= prev_sec);
            prev_sec = sec;

            let back = map.seconds_to_tick(sec);
            assert!((back - tick).abs() < 1e-6, "tick={tick}, back={back}");
        }
    }

    #[test]
    fn non_finite_inputs_are_safe() {
        let map = TempoMap::from_points(
            480,
            &[TempoPoint {
                tick: 0,
                bpm: f64::NAN,
                curve: TempoCurveKind::LinearBpm,
            }],
        );
        assert_eq!(map.tick_to_seconds(f64::NAN), 0.0);
        assert_eq!(map.seconds_to_tick(f64::NEG_INFINITY), 0.0);
        assert!(map.tick_to_seconds(480.0).is_finite());
    }
}
