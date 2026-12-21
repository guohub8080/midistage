use crate::model::{BarBeatPosition, MetronomeAccent, MetronomeBeat, TimeSignaturePoint};

#[derive(Debug, Clone, PartialEq, Eq)]
struct TimeSigSegment {
    start_tick: u64,
    end_tick: Option<u64>,
    start_bar: u32,
    numerator: u8,
    denominator: u16,
    beat_ticks: u64,
    bar_ticks: u64,
}

#[derive(Debug, Clone)]
pub struct TimeSigMap {
    segments: Vec<TimeSigSegment>,
}

fn sanitize_denominator(denominator: u16) -> u16 {
    if denominator == 0 || !denominator.is_power_of_two() || denominator > 64 {
        return 4;
    }
    denominator
}

impl TimeSigMap {
    pub fn from_points(ppqn: u32, points: &[TimeSignaturePoint]) -> Self {
        let safe_ppqn = ppqn.max(1) as u64;
        let mut sorted: Vec<TimeSignaturePoint> = points
            .iter()
            .map(|p| TimeSignaturePoint {
                tick: p.tick,
                numerator: p.numerator.max(1),
                denominator: sanitize_denominator(p.denominator),
                custom_bar_ticks: p.custom_bar_ticks.filter(|&v| v > 0),
            })
            .collect();

        sorted.sort_by_key(|p| p.tick);

        // Deduplicate same tick, keeping last event.
        let mut deduped: Vec<TimeSignaturePoint> = Vec::with_capacity(sorted.len() + 1);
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
                TimeSignaturePoint {
                    tick: 0,
                    numerator: 4,
                    denominator: 4,
                    custom_bar_ticks: None,
                },
            );
        }

        let mut segments = Vec::with_capacity(deduped.len());
        let mut current_bar: u32 = 1;

        for idx in 0..deduped.len() {
            let point = &deduped[idx];
            let next = deduped.get(idx + 1);
            let beat_ticks = ((safe_ppqn * 4) / u64::from(point.denominator)).max(1);
            let default_bar_ticks = beat_ticks.saturating_mul(u64::from(point.numerator)).max(1);
            let bar_ticks = point.custom_bar_ticks.unwrap_or(default_bar_ticks);
            let end_tick = next.map(|n| n.tick);

            segments.push(TimeSigSegment {
                start_tick: point.tick,
                end_tick,
                start_bar: current_bar,
                numerator: point.numerator,
                denominator: point.denominator,
                beat_ticks,
                bar_ticks,
            });

            if let Some(next_tick) = end_tick {
                let span = next_tick.saturating_sub(point.tick);
                // Partial bars before a time-signature change still advance the bar counter by 1.
                let bars_elapsed = span.div_ceil(bar_ticks);
                current_bar = current_bar.saturating_add(bars_elapsed as u32);
            }
        }

        Self { segments }
    }

    pub fn common_time(ppqn: u32) -> Self {
        Self::from_points(ppqn, &[])
    }

    pub fn tick_to_bar_beat(&self, tick: u64) -> BarBeatPosition {
        let seg = &self.segments[self.segment_index_for_tick(tick)];
        let rel_ticks = tick.saturating_sub(seg.start_tick);
        let bars_in_seg = (rel_ticks / seg.bar_ticks) as u32;
        let tick_in_bar = rel_ticks % seg.bar_ticks;
        let beat_zero_based = (tick_in_bar / seg.beat_ticks) as u32;
        let tick_in_beat = tick_in_bar % seg.beat_ticks;

        BarBeatPosition {
            bar: seg.start_bar.saturating_add(bars_in_seg),
            beat: beat_zero_based.saturating_add(1),
            tick_in_beat,
            beat_ticks: seg.beat_ticks,
            numerator: seg.numerator,
            denominator: seg.denominator,
        }
    }

    pub fn bar_beat_to_tick(&self, bar: u32, beat: u32) -> u64 {
        let safe_bar = bar.max(1);
        let safe_beat = beat.max(1);
        let idx = self
            .segments
            .partition_point(|seg| seg.start_bar <= safe_bar);
        let seg = &self.segments[idx.saturating_sub(1).min(self.segments.len().saturating_sub(1))];

        let rel_bars = u64::from(safe_bar.saturating_sub(seg.start_bar));
        let rel_beats = u64::from(safe_beat.saturating_sub(1));
        seg.start_tick
            .saturating_add(rel_bars.saturating_mul(seg.bar_ticks))
            .saturating_add(rel_beats.saturating_mul(seg.beat_ticks))
    }

    /// Appends every metronome beat falling inside `[start_tick, end_tick)` into `out` without reallocating.
    pub fn collect_beats_in_range(
        &self,
        start_tick: u64,
        end_tick: u64,
        out: &mut Vec<MetronomeBeat>,
    ) {
        out.clear();
        if end_tick <= start_tick {
            return;
        }

        let mut seg_idx = self.segment_index_for_tick(start_tick);
        while seg_idx < self.segments.len() {
            let seg = &self.segments[seg_idx];
            if seg.start_tick >= end_tick {
                break;
            }
            let seg_end = seg.end_tick.map_or(end_tick, |e| e.min(end_tick));
            let window_start = start_tick.max(seg.start_tick);

            let rel_start = window_start.saturating_sub(seg.start_tick);
            let mut bar_idx = rel_start / seg.bar_ticks;
            let tick_in_bar = rel_start % seg.bar_ticks;
            let mut beat_in_bar = tick_in_bar.div_ceil(seg.beat_ticks);

            loop {
                let beat_offset_in_bar = beat_in_bar.saturating_mul(seg.beat_ticks);
                if beat_offset_in_bar >= seg.bar_ticks {
                    bar_idx = bar_idx.saturating_add(1);
                    beat_in_bar = 0;
                    continue;
                }

                let tick = seg
                    .start_tick
                    .saturating_add(bar_idx.saturating_mul(seg.bar_ticks))
                    .saturating_add(beat_offset_in_bar);
                if tick >= seg_end {
                    break;
                }

                let accent = classify_beat(beat_in_bar as u32, seg.numerator, seg.denominator);
                out.push(MetronomeBeat { tick, accent });
                beat_in_bar = beat_in_bar.saturating_add(1);
            }

            seg_idx += 1;
        }
    }

    fn segment_index_for_tick(&self, tick: u64) -> usize {
        let idx = self.segments.partition_point(|seg| seg.start_tick <= tick);
        idx.saturating_sub(1).min(self.segments.len().saturating_sub(1))
    }
}

fn classify_beat(beat_zero_based: u32, numerator: u8, denominator: u16) -> MetronomeAccent {
    if beat_zero_based == 0 {
        return MetronomeAccent::Downbeat;
    }
    // Compound meters (6/8, 9/8, 12/8): highlight every 3rd subdivision as secondary accent.
    if denominator == 8 && numerator >= 6 && numerator % 3 == 0 && beat_zero_based % 3 == 0 {
        return MetronomeAccent::SubAccent;
    }
    MetronomeAccent::Beat
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_meters_and_pickup_bar_round_trip() {
        let ppqn = 480;
        let map = TimeSigMap::from_points(
            ppqn,
            &[
                // Pickup bar of 1 quarter note (480 ticks) in 4/4
                TimeSignaturePoint {
                    tick: 0,
                    numerator: 4,
                    denominator: 4,
                    custom_bar_ticks: Some(480),
                },
                // Bar 2: standard 4/4 (1920 ticks/bar) for 2 bars -> ends at 480 + 3840 = 4320
                TimeSignaturePoint {
                    tick: 480,
                    numerator: 4,
                    denominator: 4,
                    custom_bar_ticks: None,
                },
                // Bar 4: 7/8 (7 * 240 = 1680 ticks/bar)
                TimeSignaturePoint {
                    tick: 4320,
                    numerator: 7,
                    denominator: 8,
                    custom_bar_ticks: None,
                },
                // Bar 5: 6/8 (6 * 240 = 1440 ticks/bar) at 4320 + 1680 = 6000
                TimeSignaturePoint {
                    tick: 6000,
                    numerator: 6,
                    denominator: 8,
                    custom_bar_ticks: None,
                },
            ],
        );

        let p0 = map.tick_to_bar_beat(0);
        assert_eq!((p0.bar, p0.beat), (1, 1));

        let p1 = map.tick_to_bar_beat(480);
        assert_eq!((p1.bar, p1.beat, p1.numerator, p1.denominator), (2, 1, 4, 4));
        assert_eq!(map.bar_beat_to_tick(2, 1), 480);

        let p4 = map.tick_to_bar_beat(4320 + 240 * 3);
        assert_eq!((p4.bar, p4.beat, p4.numerator, p4.denominator), (4, 4, 7, 8));
        assert_eq!(map.bar_beat_to_tick(4, 4), 4320 + 240 * 3);

        let p5 = map.tick_to_bar_beat(6000 + 240 * 3);
        assert_eq!((p5.bar, p5.beat, p5.numerator, p5.denominator), (5, 4, 6, 8));
        assert_eq!(map.bar_beat_to_tick(5, 4), 6000 + 240 * 3);
    }

    #[test]
    fn metronome_beats_cover_compound_and_changing_meters() {
        let map = TimeSigMap::from_points(
            480,
            &[
                TimeSignaturePoint {
                    tick: 0,
                    numerator: 3,
                    denominator: 4,
                    custom_bar_ticks: None,
                },
                TimeSignaturePoint {
                    tick: 1440,
                    numerator: 6,
                    denominator: 8,
                    custom_bar_ticks: None,
                },
            ],
        );

        let mut beats = Vec::new();
        map.collect_beats_in_range(0, 2880, &mut beats);
        assert_eq!(beats.len(), 9);
        assert_eq!(beats[0], MetronomeBeat { tick: 0, accent: MetronomeAccent::Downbeat });
        assert_eq!(beats[1], MetronomeBeat { tick: 480, accent: MetronomeAccent::Beat });
        assert_eq!(beats[2], MetronomeBeat { tick: 960, accent: MetronomeAccent::Beat });
        assert_eq!(beats[3], MetronomeBeat { tick: 1440, accent: MetronomeAccent::Downbeat });
        assert_eq!(beats[6], MetronomeBeat { tick: 2160, accent: MetronomeAccent::SubAccent });
    }
}
