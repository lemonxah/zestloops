use serde::{Deserialize, Serialize};

pub type Tick = u32;

pub const TICKS_PER_QUARTER: Tick = 960;
pub const TICKS_PER_STEP: Tick = TICKS_PER_QUARTER / 4;
pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meter {
    pub beats: u32,
    pub unit: u32,
}

impl Default for Meter {
    fn default() -> Self {
        Self { beats: 4, unit: 4 }
    }
}

impl Meter {
    pub const UNITS: [u32; 5] = [1, 2, 4, 8, 16];

    pub fn new(beats: u32, unit: u32) -> Self {
        Self {
            beats: beats.clamp(1, 32),
            unit: if Self::UNITS.contains(&unit) { unit } else { 4 },
        }
    }

    pub fn ticks_per_beat(self) -> Tick {
        TICKS_PER_QUARTER * 4 / self.unit
    }

    pub fn ticks_per_bar(self) -> Tick {
        self.ticks_per_beat() * self.beats
    }

    pub fn label(self, tick: f64) -> String {
        let tick = tick.max(0.0);
        let bar = tick / self.ticks_per_bar() as f64;
        let beat = (tick % self.ticks_per_bar() as f64) / self.ticks_per_beat() as f64;
        let step = (tick % self.ticks_per_beat() as f64) / TICKS_PER_STEP as f64;
        format!("{:03}:{:02}:{:02}", bar as u32 + 1, beat as u32 + 1, step as u32 + 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeterChange {
    pub tick: Tick,
    pub meter: Meter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeterPart {
    pub tick: Tick,
    pub bar: u32,
    pub meter: Meter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeterMap {
    parts: Vec<MeterPart>,
}

impl Default for MeterMap {
    fn default() -> Self {
        Self::new(Meter::default(), &[])
    }
}

impl MeterMap {
    pub fn new(first: Meter, changes: &[MeterChange]) -> Self {
        let mut parts = vec![MeterPart { tick: 0, bar: 0, meter: first }];
        for change in changes {
            let last = parts[parts.len() - 1];
            if change.tick <= last.tick {
                parts.last_mut().expect("one part").meter = change.meter;
            } else {
                let bar = last.bar + (change.tick - last.tick).div_ceil(last.meter.ticks_per_bar());
                parts.push(MeterPart { tick: change.tick, bar, meter: change.meter });
            }
        }
        Self { parts }
    }

    pub fn at(&self, tick: f64) -> MeterPart {
        self.parts[self.parts.partition_point(|p| p.tick as f64 <= tick).saturating_sub(1)]
    }

    pub fn is_constant(&self) -> bool {
        self.parts.len() == 1
    }

    fn end_of(&self, part: MeterPart) -> Tick {
        self.parts.iter().find(|p| p.tick > part.tick).map_or(Tick::MAX, |p| p.tick)
    }

    pub fn bar_start(&self, tick: f64) -> Tick {
        let part = self.at(tick);
        let into = (tick.max(0.0) - part.tick as f64) / part.meter.ticks_per_bar() as f64;
        part.tick + into.floor().max(0.0) as Tick * part.meter.ticks_per_bar()
    }

    pub fn next_bar(&self, tick: f64) -> Tick {
        let start = self.bar_start(tick);
        let part = self.at(tick);
        start.saturating_add(part.meter.ticks_per_bar()).min(self.end_of(part))
    }

    pub fn nearest_bar(&self, tick: f64) -> Tick {
        let (before, after) = (self.bar_start(tick), self.next_bar(tick));
        if tick - before as f64 <= after as f64 - tick { before } else { after }
    }

    pub fn bar_at_or_after(&self, tick: f64) -> Tick {
        let start = self.bar_start(tick);
        if start as f64 >= tick { start } else { self.next_bar(tick) }
    }

    pub fn bar_number(&self, tick: f64) -> u32 {
        let part = self.at(tick);
        part.bar + (self.bar_start(tick) - part.tick) / part.meter.ticks_per_bar()
    }

    pub fn bars(&self, from: f64, to: f64) -> impl Iterator<Item = (Tick, u32, Meter)> + '_ {
        let first = self.bar_start(from);
        let next = move |tick: &Tick| Some(self.next_bar(*tick as f64)).filter(|n| n > tick && *n != Tick::MAX);
        std::iter::successors(Some(first), next)
            .take_while(move |tick| (*tick as f64) < to)
            .map(|tick| (tick, self.bar_number(tick as f64), self.at(tick as f64).meter))
    }

    pub fn label(&self, tick: f64) -> String {
        let tick = tick.max(0.0);
        let meter = self.at(tick).meter;
        let into = tick - self.bar_start(tick) as f64;
        let beat = into / meter.ticks_per_beat() as f64;
        let step = (into % meter.ticks_per_beat() as f64) / TICKS_PER_STEP as f64;
        format!("{:03}:{:02}:{:02}", self.bar_number(tick) + 1, beat as u32 + 1, step as u32 + 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Segment {
    tick: f64,
    bpm: f64,
    seconds: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TempoMap {
    segments: Vec<Segment>,
}

fn seconds_per_tick(bpm: f64) -> f64 {
    60.0 / (bpm * TICKS_PER_QUARTER as f64)
}

impl TempoMap {
    pub fn constant(bpm: f64) -> Self {
        Self::from_changes(bpm, std::iter::empty())
    }

    pub fn from_changes(bpm: f64, changes: impl IntoIterator<Item = (f64, f64)>) -> Self {
        let clamp = |bpm: f64| if bpm.is_finite() { bpm.clamp(MIN_BPM, MAX_BPM) } else { 120.0 };
        let mut segments = vec![Segment { tick: 0.0, bpm: clamp(bpm), seconds: 0.0 }];
        for (tick, bpm) in changes {
            let last = segments[segments.len() - 1];
            let bpm = clamp(bpm);
            if tick <= last.tick {
                segments.last_mut().expect("one segment").bpm = bpm;
            } else if bpm != last.bpm {
                let seconds = last.seconds + (tick - last.tick) * seconds_per_tick(last.bpm);
                segments.push(Segment { tick, bpm, seconds });
            }
        }
        Self { segments }
    }

    fn at_tick(&self, tick: f64) -> usize {
        self.segments.partition_point(|s| s.tick <= tick).saturating_sub(1)
    }

    pub fn bpm_at(&self, tick: f64) -> f64 {
        self.segments[self.at_tick(tick)].bpm
    }

    pub fn next_change(&self, tick: f64) -> Option<f64> {
        self.segments.get(self.at_tick(tick) + 1).map(|s| s.tick)
    }

    pub fn seconds_at(&self, tick: f64) -> f64 {
        let segment = self.segments[self.at_tick(tick)];
        segment.seconds + (tick - segment.tick) * seconds_per_tick(segment.bpm)
    }

    pub fn tick_at(&self, seconds: f64) -> f64 {
        let index = self.segments.partition_point(|s| s.seconds <= seconds).saturating_sub(1);
        let segment = self.segments[index];
        segment.tick + (seconds - segment.seconds) / seconds_per_tick(segment.bpm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_beats_and_steps_are_counted_from_one() {
        let four = Meter::default();
        assert_eq!(four.label(0.0), "001:01:01");
        assert_eq!(four.label(3840.0 + 960.0 + 480.0), "002:02:03");
        assert_eq!(Meter::new(6, 8).ticks_per_bar(), 2880);
        assert_eq!(Meter::new(0, 3), Meter { beats: 1, unit: 4 });
    }

    #[test]
    fn bars_change_their_length_with_the_meter() {
        let change = |tick, beats, unit| MeterChange { tick, meter: Meter::new(beats, unit) };
        let map = MeterMap::new(Meter::default(), &[change(7680, 3, 4), change(13_440, 6, 8)]);
        let bars: Vec<_> = map.bars(0.0, 18_000.0).map(|(tick, bar, _)| (tick, bar)).collect();
        assert_eq!(bars, [(0, 0), (3840, 1), (7680, 2), (10_560, 3), (13_440, 4), (16_320, 5)]);
        assert_eq!(map.label(10_560.0 + 960.0), "004:02:01");
        assert_eq!((map.bar_start(9000.0), map.next_bar(9000.0), map.nearest_bar(9000.0)), (7680, 10_560, 7680));
        assert_eq!((map.bar_at_or_after(3840.0), map.bar_at_or_after(3841.0)), (3840, 7680));
        let cut = MeterMap::new(Meter::default(), &[change(5000, 3, 4)]);
        assert_eq!(cut.bars(0.0, 6000.0).map(|b| (b.0, b.1)).collect::<Vec<_>>(), [(0, 0), (3840, 1), (5000, 2)]);
        for tick in [0.0, 3839.0, 5000.0, 90_000.0] {
            assert_eq!(MeterMap::default().label(tick), Meter::default().label(tick));
        }
    }

    #[test]
    fn seconds_and_ticks_are_each_others_inverse_across_changes() {
        let map = TempoMap::from_changes(120.0, [(1920.0, 60.0), (3840.0, 240.0)]);
        assert_eq!(map.seconds_at(1920.0), 1.0);
        assert_eq!(map.seconds_at(3840.0), 3.0);
        assert_eq!(map.seconds_at(4800.0), 3.25);
        for tick in [0.0, 100.0, 1920.0, 2500.0, 3840.0, 9000.0] {
            assert!((map.tick_at(map.seconds_at(tick)) - tick).abs() < 1e-6);
        }
        assert_eq!(map.bpm_at(1919.0), 120.0);
        assert_eq!(map.bpm_at(1920.0), 60.0);
        assert_eq!(map.next_change(1920.0), Some(3840.0));
        assert_eq!(map.next_change(4000.0), None);
    }

    #[test]
    fn a_change_at_the_start_replaces_the_first_tempo() {
        let map = TempoMap::from_changes(120.0, [(0.0, 90.0), (10.0, f64::NAN)]);
        assert_eq!(map.bpm_at(0.0), 90.0);
        assert_eq!(map.bpm_at(10.0), 120.0);
    }
}
