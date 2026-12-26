use crate::common::{Biquad, Coefficients, DelayLine, Envelope, Glide, Noise, SPARE, db_to_gain, free_voice, key_to_hertz, nearest_glide, pan_gains};
use crate::params::{ParamSpec, Values, index};
use crate::{Context, Instrument, NoteOn, Scale};

const BODIES: &[&str] = &["None", "Small", "Large", "Metal"];
const PEAKS: [[(f32, f32, f32); 3]; 4] = [
    [(200.0, 1.0, 0.0), (500.0, 1.0, 0.0), (1000.0, 1.0, 0.0)],
    [(290.0, 3.0, 7.0), (580.0, 3.0, 4.0), (1450.0, 2.0, 3.0)],
    [(105.0, 3.0, 7.0), (215.0, 3.0, 6.0), (430.0, 2.5, 3.0)],
    [(1100.0, 5.0, 8.0), (2700.0, 5.0, 8.0), (4300.0, 4.0, 7.0)],
];

pub const PARAMS: &[ParamSpec] = &[
    ParamSpec::new("decay", "Decay", (0.1, 20.0), 4.0, "s", Scale::Log),
    ParamSpec::percent("bright", "Brightness", 60.0),
    ParamSpec::percent("hard", "Pick hardness", 65.0),
    ParamSpec::percent("place", "Pick place", 20.0),
    ParamSpec::percent("touch", "Velocity to tone", 60.0),
    ParamSpec::linear("double", "Second string", (0.0, 50.0), 4.0, "ct"),
    ParamSpec::percent("spread", "Spread", 40.0),
    ParamSpec::choice("body", "Body", BODIES, 1),
    ParamSpec::integer("octave", "Octave", (-3.0, 3.0), 0.0, "oct"),
    ParamSpec::toggle("ring", "Ring on", false),
    ParamSpec::millis("release", "Release", 5000.0, 120.0),
    ParamSpec::linear("volume", "Volume", (-40.0, 12.0), 0.0, "dB"),
];

const DECAY: usize = index(PARAMS, "decay");
const BRIGHT: usize = index(PARAMS, "bright");
const HARD: usize = index(PARAMS, "hard");
const PLACE: usize = index(PARAMS, "place");
const TOUCH: usize = index(PARAMS, "touch");
const DOUBLE: usize = index(PARAMS, "double");
const SPREAD: usize = index(PARAMS, "spread");
const BODY: usize = index(PARAMS, "body");
const OCTAVE: usize = index(PARAMS, "octave");
const RING: usize = index(PARAMS, "ring");
const RELEASE: usize = index(PARAMS, "release");
const VOLUME: usize = index(PARAMS, "volume");
const VOICES: usize = 16 + SPARE;
const LOWEST: f32 = 16.0;
const PART: usize = 16;
const STEADY: f32 = 0.02;
const MOST_GAIN: f32 = 1.03;

struct Line {
    delay: DelayLine,
    damp: f32,
    dc: (f32, f32),
}

struct Circle {
    damp: f32,
    keep: f32,
    hold: f32,
    lag: f32,
}

impl Circle {
    fn new(hertz: f32, rate: f32, bright: f32, decay: f32) -> Self {
        let turn = std::f32::consts::TAU * hertz / rate;
        let (sin, cos) = turn.sin_cos();
        let wanted = 0.001f32.powf(1.0 / (hertz * decay));
        let hold = 1.0 - STEADY * turn;
        let blocked = 2.0 * (turn / 2.0).sin() / (1.0 - 2.0 * hold * cos + hold * hold).sqrt();
        let lead = std::f32::consts::FRAC_PI_2 - turn / 2.0 - (hold * sin).atan2(1.0 - hold * cos);
        let least = (wanted / (blocked * MOST_GAIN)).powi(2);
        let (a, b) = (1.0 - least, 1.0 - least * cos);
        let most = if a > 1e-6 { (b - (b * b - a * a).max(0.0).sqrt()) / a } else { 0.0 };
        let damp = ((1.0 - bright).powi(2) * 0.75 + 0.02).min(most);
        let loss = (1.0 - damp) / (1.0 - 2.0 * damp * cos + damp * damp).sqrt();
        let lag = ((damp * sin).atan2(1.0 - damp * cos) - lead) / turn;
        Self { damp, keep: wanted / (loss * blocked), hold, lag }
    }
}

struct Voice {
    id: u32,
    glide: Glide,
    strings: [Line; 2],
    envelope: Envelope,
    burst: usize,
    period: usize,
    soft: f32,
    pick: f32,
    pan: (f32, f32),
    velocity: f32,
    age: u64,
}

pub struct Pluck {
    rate: f32,
    params: Values<{ PARAMS.len() }>,
    voices: Vec<Voice>,
    body: [[Biquad; 3]; 2],
    noise: Noise,
    age: u64,
}

impl Pluck {
    pub fn new(rate: f32) -> Self {
        let line = || Line { delay: DelayLine::new((rate / LOWEST) as usize), damp: 0.0, dc: (0.0, 0.0) };
        let voice = || Voice {
            id: 0,
            glide: Glide::default(),
            strings: [line(), line()],
            envelope: Envelope::default(),
            burst: 0,
            period: 1,
            soft: 0.0,
            pick: 0.0,
            pan: (0.0, 0.0),
            velocity: 0.0,
            age: 0,
        };
        let mut new = Self {
            rate,
            params: Values::new(PARAMS),
            voices: (0..VOICES).map(|_| voice()).collect(),
            body: Default::default(),
            noise: Noise::default(),
            age: 0,
        };
        new.set_body();
        new
    }

    fn set_body(&mut self) {
        for side in &mut self.body {
            for (filter, (hertz, q, db)) in side.iter_mut().zip(PEAKS[self.params.whole(BODY)]) {
                filter.coefficients = Coefficients::peak(hertz, q, db, self.rate);
            }
        }
    }
}

impl Instrument for Pluck {
    fn set_param(&mut self, index: usize, value: f32) {
        if self.params.set(index, value) && index == BODY {
            self.set_body();
        }
    }

    fn note_on(&mut self, note: NoteOn) {
        self.age += 1;
        let key = note.key + self.params.get(OCTAVE) * 12.0;
        let period = (self.rate / key_to_hertz(key).max(LOWEST)).max(2.0);
        let touch = self.params.part(TOUCH);
        let hard = self.params.part(HARD) * (1.0 - touch + touch * note.velocity);
        let Some(voice) = free_voice(&mut self.voices, |v| v.envelope.use_since(v.age), |v| v.envelope.cut()) else { return };
        for line in &mut voice.strings {
            line.delay.reset();
            (line.damp, line.dc) = (0.0, (0.0, 0.0));
        }
        voice.id = note.id;
        voice.glide = Glide::at(key);
        voice.envelope.feel(note.feel);
        voice.envelope.set(0.0, 10.0, 1.0, self.params.seconds(RELEASE).max(0.01), self.rate);
        voice.envelope.start();
        voice.period = period as usize;
        voice.burst = voice.period;
        voice.soft = (-std::f32::consts::TAU * (300.0 * 60f32.powf(hard)).min(self.rate * 0.4) / self.rate).exp();
        voice.pick = 0.0;
        voice.pan = pan_gains(note.pan);
        voice.velocity = note.velocity;
        voice.age = self.age;
    }

    fn note_off(&mut self, id: u32) {
        if !self.params.on(RING) {
            self.voices.iter_mut().filter(|v| v.id == id).for_each(|v| v.envelope.release());
        }
    }

    fn slide(&mut self, key: f32, frames: f32) {
        let key = key + self.params.get(OCTAVE) * 12.0;
        let held = self.voices.iter_mut().filter(|v| v.envelope.is_held()).map(|v| &mut v.glide);
        if let Some(glide) = nearest_glide(held, key) {
            glide.toward(key, frames);
        }
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| v.envelope.cut());
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], _: &Context) {
        let p = &self.params;
        let volume = db_to_gain(p.get(VOLUME));
        let place = 0.02 + p.part(PLACE) * 0.48;
        let double = p.get(DOUBLE);
        let sides = [pan_gains(-p.part(SPREAD)), pan_gains(p.part(SPREAD))];
        let tunes = [2f32.powf(-double / 2400.0), 2f32.powf(double / 2400.0)];
        for (l, r) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
            let mut sum = [[0.0f32; PART]; 2];
            for voice in self.voices.iter_mut().filter(|v| v.envelope.is_on()) {
                let hertz = key_to_hertz(voice.glide.advance(l.len() as f32)).clamp(LOWEST, self.rate * 0.4);
                let circle = Circle::new(hertz, self.rate, p.part(BRIGHT), p.get(DECAY));
                let Circle { damp, keep, hold, .. } = circle;
                let times = tunes.map(|tune| (self.rate / (hertz * tune) - circle.lag - 1.0).max(1.0));
                let pick = (voice.period as f32 * place).max(1.0) as usize;
                for i in 0..l.len() {
                    let mut push = 0.0;
                    if voice.burst > 0 {
                        voice.burst -= 1;
                        let at = voice.period - voice.burst;
                        push = self.noise.next() * if at < pick { 1.0 } else { -0.5 };
                    }
                    voice.pick = push + (voice.pick - push) * voice.soft;
                    let push = voice.pick / (1.0 - voice.soft).sqrt();
                    let gain = voice.envelope.next() * volume * voice.velocity * 0.55;
                    for (side, line) in voice.strings.iter_mut().enumerate() {
                        let x = line.delay.read_between(times[side]);
                        line.damp = x * (1.0 - damp) + line.damp * damp;
                        let new = line.damp * keep + push;
                        line.dc.1 = new - line.dc.0 + hold * line.dc.1;
                        line.dc.0 = new;
                        line.delay.push(line.dc.1);
                        let y = line.dc.1 * gain;
                        sum[0][i] += y * sides[side].0 * voice.pan.0;
                        sum[1][i] += y * sides[side].1 * voice.pan.1;
                    }
                }
            }
            for i in 0..l.len() {
                let [a, b] = &mut self.body;
                l[i] += a.iter_mut().fold(sum[0][i], |x, f| f.next(x));
                r[i] += b.iter_mut().fold(sum[1][i], |x, f| f.next(x));
            }
        }
    }
}
