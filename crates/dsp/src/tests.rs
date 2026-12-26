use std::f32::consts::TAU;
use std::sync::Arc;

use super::*;
use crate::common::{Noise, db_to_gain};

const RATE: f32 = 48_000.0;

fn sine(hertz: f32, frames: usize, level: f32) -> Vec<f32> {
    (0..frames).map(|i| (i as f32 * hertz / RATE * TAU).sin() * level).collect()
}

fn peak(data: &[f32]) -> f32 {
    data.iter().fold(0.0, |a, x| a.max(x.abs()))
}

fn loudness(data: &[f32]) -> f32 {
    (data.iter().map(|x| x * x).sum::<f32>() / data.len() as f32).sqrt()
}

fn crossings(data: &[f32]) -> usize {
    data.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
}

fn set(kind: &str, mut f: impl FnMut(usize, f32), values: &[(&str, f32)]) {
    let kind = device(kind).unwrap();
    for (id, value) in values {
        f(kind.param(id).unwrap_or_else(|| panic!("no {id}")), *value);
    }
}

fn run_effect(kind: &str, values: &[(&str, f32)], input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut effect = create_effect(kind, RATE, None).unwrap();
    set(kind, |i, v| effect.set_param(i, v), values);
    effect.reset();
    let (mut left, mut right) = (input.to_vec(), input.to_vec());
    for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
        effect.process(l, r, None, &Context::default());
    }
    (left, right)
}

fn play(kind: &str, sample: Option<Arc<Sample>>, values: &[(&str, f32)], key: f32, frames: usize) -> Vec<f32> {
    let mut instrument = create_instrument(kind, RATE, sample).unwrap();
    set(kind, |i, v| instrument.set_param(i, v), values);
    instrument.note_on(NoteOn { id: 1, key, velocity: 1.0, pan: 0.0, ..Default::default() });
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
        instrument.render(l, r, &Context::default());
    }
    left
}

#[test]
fn every_listed_device_exists_and_its_parameters_are_sound() {
    for kind in DEVICES {
        match kind.kind {
            DeviceType::Instrument => assert!(create_instrument(kind.id, RATE, None).is_some(), "{}", kind.id),
            DeviceType::Effect => assert!(create_effect(kind.id, RATE, None).is_some(), "{}", kind.id),
        }
        for (i, spec) in kind.params.iter().enumerate() {
            assert_eq!(kind.param(spec.id), Some(i), "{} has {} twice", kind.id, spec.id);
            assert!(spec.min < spec.max && spec.clamp(spec.default) == spec.default, "{} {}", kind.id, spec.id);
            for value in [spec.min, spec.default, spec.max] {
                let back = spec.from_unit(spec.to_unit(value));
                assert!((back - value).abs() <= (spec.max - spec.min) * 1e-3, "{} {} {value} {back}", kind.id, spec.id);
            }
        }
    }
}

#[test]
fn no_setting_makes_a_device_blow_up() {
    let mut noise = Noise::default();
    let sample = Arc::new(Sample::mono(sine(300.0, 9000, 0.9), 44_100.0));
    for kind in DEVICES {
        let mut effect = create_effect(kind.id, RATE, None);
        let mut instrument = create_instrument(kind.id, RATE, Some(sample.clone()));
        for round in 0..150 {
            for (i, spec) in kind.params.iter().enumerate() {
                let value = match round % 5 {
                    0 => spec.min,
                    1 => spec.max,
                    _ => spec.from_unit(noise.next() * 0.5 + 0.5),
                };
                if let Some(e) = &mut effect {
                    e.set_param(i, value);
                }
                if let Some(n) = &mut instrument {
                    n.set_param(i, value);
                }
            }
            let mut left: Vec<f32> = (0..700).map(|_| noise.next()).collect();
            let mut right = left.clone();
            if let Some(e) = &mut effect {
                e.process(&mut left, &mut right, None, &Context { bpm: 20.0 + round as f32 * 3.0, playing: true, quarter: round as f64 * 0.3 });
            }
            if let Some(n) = &mut instrument {
                n.note_on(NoteOn { id: round, key: (round % 128) as f32, velocity: 1.0, pan: noise.next(), ..Default::default() });
                n.render(&mut left, &mut right, &Context::default());
                n.note_off(round.saturating_sub(3));
            }
            let worst = peak(&left).max(peak(&right));
            assert!(worst.is_finite() && worst < 2000.0, "{} reached {worst} in round {round}", kind.id);
        }
    }
}

#[test]
fn a_sample_plays_at_the_pitch_of_the_key() {
    let sample = Arc::new(Sample::mono(sine(440.0 * 48_000.0 / 44_100.0, 48_000, 0.5), 44_100.0));
    let root = play("sampler", Some(sample.clone()), &[], 60.0, 24_000);
    assert!((crossings(&root) as i32 - 220).abs() <= 2, "{}", crossings(&root));
    let octave = play("sampler", Some(sample.clone()), &[], 72.0, 12_000);
    assert!((crossings(&octave) as i32 - 220).abs() <= 2, "{}", crossings(&octave));
    let tuned = play("sampler", Some(sample), &[("tune", 12.0)], 60.0, 12_000);
    assert_eq!(crossings(&tuned), crossings(&octave));
}

#[test]
fn a_sample_starts_ends_loops_and_reverses() {
    let ramp: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
    let sample = Arc::new(Sample::mono(ramp, RATE));
    let plain = play("sampler", Some(sample.clone()), &[], 60.0, 1500);
    assert!((plain[500] - 0.5).abs() < 0.01 && plain[1200] == 0.0);
    let half = play("sampler", Some(sample.clone()), &[("start", 50.0)], 60.0, 1500);
    assert!((half[0] - 0.5).abs() < 0.01 && half[600] == 0.0);
    let back = play("sampler", Some(sample.clone()), &[("reverse", 1.0)], 60.0, 1500);
    assert!(back[10] > 0.95 && back[900] < 0.2);
    let looped = play("sampler", Some(sample), &[("loop", 1.0)], 60.0, 1500);
    assert!((looped[1300] - 0.3).abs() < 0.01);
}

#[test]
fn drums_sound_and_then_end() {
    for kind in 0..instruments::drum::TYPES.len() {
        let out = play("drum", None, &[("type", kind as f32), ("decay", 30.0)], 60.0, 96_000);
        let name = instruments::drum::TYPES[kind];
        assert!(peak(&out[..4800]) > 0.1, "{name} is too quiet: {}", peak(&out[..4800]));
        assert!(peak(&out) < 1.5, "{name} is too loud: {}", peak(&out));
        assert!(peak(&out[90_000..]) < 1e-3, "{name} does not end");
    }
}

#[test]
fn the_synth_is_in_tune_and_releases() {
    let settings = [("wave_a", 3.0), ("mix", 0.0), ("filter_env", 0.0), ("cutoff", 20_000.0)];
    let out = play("synth", None, &settings, 69.0, 48_000);
    assert!((crossings(&out) as i32 - 440).abs() <= 1, "{}", crossings(&out));
    let mut synth = create_instrument("synth", RATE, None).unwrap();
    synth.note_on(NoteOn { id: 7, key: 60.0, velocity: 1.0, pan: -1.0, ..Default::default() });
    let block = |synth: &mut Box<dyn Instrument>, frames| {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        synth.render(&mut l, &mut r, &Context::default());
        (peak(&l), peak(&r))
    };
    let (left, right) = block(&mut synth, 4800);
    assert!(left > 0.05 && right == 0.0);
    synth.note_off(7);
    block(&mut synth, 48_000);
    assert_eq!(block(&mut synth, 4800).0, 0.0);
}

fn felt(kind: &str, feel: Feel, settings: &[(&str, f32)]) -> (f32, f32) {
    let tone: Vec<f32> = (0..96_000).map(|i| ((i as f32 * 0.05).sin() + (i as f32 * 0.61).sin()) * 0.4).collect();
    let mut player = create_instrument(kind, RATE, Some(Arc::new(Sample::mono(tone, RATE)))).unwrap();
    let info = device(kind).unwrap();
    for (id, value) in settings {
        player.set_param(info.params.iter().position(|p| p.id == *id).unwrap(), *value);
    }
    player.note_on(NoteOn { id: 1, key: 60.0, velocity: 1.0, feel, ..Default::default() });
    let block = |player: &mut Box<dyn Instrument>, frames: usize| {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        player.render(&mut l, &mut r, &Context::default());
        l
    };
    let held = block(&mut player, 9600);
    player.note_off(1);
    let rest = block(&mut player, 24_000);
    let high: f32 = held.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / held.iter().map(|x| x.abs()).sum::<f32>().max(1e-9);
    (high, rest.iter().map(|x| x.abs()).sum::<f32>() / held.iter().map(|x| x.abs()).sum::<f32>())
}

#[test]
fn notes_change_their_own_release_and_filter() {
    let feel = |release, cutoff| Feel { release, cutoff, ..Default::default() };
    for kind in ["sampler", "synth", "fm", "wavetable", "additive", "pluck", "grain", "slicer"] {
        let mut settings = vec![("release", 100.0), ("hold", 0.0)];
        settings.retain(|s| device(kind).unwrap().param(s.0).is_some());
        let tails = [-1.0, 0.0, 1.0].map(|r| felt(kind, feel(r, 0.0), &settings).1);
        assert!(tails[0] < tails[1] * 0.8 && tails[1] * 1.3 < tails[2], "{kind}: {tails:?}");
    }
    for (kind, settings) in [("sampler", &[("filter", 1.0), ("cutoff", 1500.0)][..]), ("synth", &[("filter_env", 0.0), ("cutoff", 600.0)]), ("wavetable", &[("filter", 1.0), ("cutoff", 400.0)])] {
        let bright = [-1.0, 0.0, 1.0].map(|c| felt(kind, feel(0.0, c), settings).0);
        assert!(bright[0] < bright[1] * 0.9 && bright[1] * 1.05 < bright[2], "{kind}: {bright:?}");
        let sharp = Feel { resonance: 1.0, ..Feel::default() };
        assert_ne!(felt(kind, sharp, settings).0, bright[1], "{kind}");
    }
}

#[test]
fn a_limiter_never_passes_its_ceiling_and_reports_its_delay() {
    let mut input = sine(100.0, 24_000, 0.2);
    input[5000] = 4.0;
    input[9000..9100].fill(-3.0);
    let (left, _) = run_effect("limiter", &[("ceiling", -6.0), ("gain", 6.0)], &input);
    assert!(peak(&left) <= db_to_gain(-6.0) + 1e-5);
    let delay = create_effect("limiter", RATE, None).unwrap().latency();
    let quiet = sine(100.0, 4000, 0.1);
    let (out, _) = run_effect("limiter", &[], &quiet);
    assert!((out[2000 + delay] - quiet[2000]).abs() < 1e-5);
}

#[test]
fn a_compressor_turns_down_by_its_ratio_and_listens_to_its_key() {
    let input = sine(1000.0, 48_000, 1.0);
    let settings = [("threshold", -20.0), ("ratio", 4.0), ("knee", 0.0), ("attack", 0.1), ("release", 500.0)];
    let (out, _) = run_effect("compressor", &settings, &input);
    let level = 20.0 * peak(&out[40_000..]).log10();
    assert!((level + 15.0).abs() < 0.7, "{level}");
    let mut keyed = create_effect("compressor", RATE, None).unwrap();
    let (mut left, mut right) = (vec![0.01; 4800], vec![0.01; 4800]);
    keyed.process(&mut left, &mut right, Some((&input[..4800], &input[..4800])), &Context::default());
    assert!(left[4799] < 0.005);
}

#[test]
fn a_delay_repeats_on_the_beat() {
    let mut input = vec![0.0; 60_000];
    input[0] = 1.0;
    let settings = [("sync", 9.0), ("feedback", 50.0), ("low_cut", 20.0), ("high_cut", 20_000.0), ("mix", 50.0)];
    let (out, _) = run_effect("delay", &settings, &input);
    let loudest = (1000..40_000).max_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs())).unwrap();
    assert!(loudest.abs_diff(24_000) <= 1, "{loudest}");
    let next = (30_000..60_000).max_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs())).unwrap();
    assert!(next.abs_diff(48_000) <= 3 && out[next].abs() < out[loudest].abs(), "{next}");
}

#[test]
fn a_reverb_rings_and_dies_away() {
    let mut input = vec![0.0; 144_000];
    input[0] = 1.0;
    let (out, right) = run_effect("reverb", &[("decay", 1.0), ("mix", 100.0)], &input);
    let early = loudness(&out[4800..14_400]);
    let late = loudness(&out[48_000 + 4800..48_000 + 14_400]);
    let drop = 20.0 * (early / late).log10();
    assert!(early > 1e-4 && (40.0..85.0).contains(&drop), "{early} {drop}");
    assert_ne!(out[9000], right[9000]);
}

#[test]
fn an_equaliser_does_what_its_curve_says() {
    let settings = [("mid_a_gain", 12.0), ("mid_a_hz", 1000.0), ("low_cut", 1.0), ("low_cut_hz", 200.0)];
    let kind = device("eq").unwrap();
    let mut values: Vec<f32> = kind.params.iter().map(|p| p.default).collect();
    for (id, value) in settings {
        values[kind.param(id).unwrap()] = value;
    }
    for hertz in [60.0, 1000.0, 5000.0] {
        let input = sine(hertz, 48_000, 0.1);
        let (out, _) = run_effect("eq", &settings, &input);
        let measured = 20.0 * (loudness(&out[24_000..]) / loudness(&input[24_000..])).log10();
        let drawn = effects::eq::response(&values, hertz, RATE);
        assert!((measured - drawn).abs() < 0.2, "{hertz} Hz: {measured} is not {drawn}");
    }
}

#[test]
fn mono_flip_and_width_act_on_the_sides() {
    let mut stereo = create_effect("stereo", RATE, None).unwrap();
    stereo.set_param(0, 0.0);
    stereo.reset();
    let (mut left, mut right) = (vec![1.0; 64], vec![0.0; 64]);
    stereo.process(&mut left, &mut right, None, &Context::default());
    assert_eq!((left[50], right[50]), (0.5, 0.5));
    let mut gain = create_effect("gain", RATE, None).unwrap();
    set("gain", |i, v| gain.set_param(i, v), &[("flip_left", 1.0), ("balance", 100.0)]);
    gain.reset();
    let (mut left, mut right) = (vec![1.0; 64], vec![1.0; 64]);
    gain.process(&mut left, &mut right, None, &Context::default());
    assert_eq!((left[10].abs(), right[10]), (0.0, 1.0));
}

#[test]
fn every_preset_fits_its_device_and_can_be_heard() {
    for kind in DEVICES {
        for preset in presets(kind.id) {
            for (id, value) in preset.values {
                let spec = kind.params[kind.param(id).unwrap_or_else(|| panic!("{}: {id}", preset.name))];
                assert_eq!(spec.clamp(*value), *value, "{} {id}", preset.name);
            }
            if kind.kind != DeviceType::Instrument {
                continue;
            }
            let sample = (kind.id == "grain").then(|| Arc::new(Sample::mono(sine(261.63, 200_000, 0.5), RATE)));
            let mut instrument = create_instrument(kind.id, RATE, sample).unwrap();
            set(kind.id, |i, v| instrument.set_param(i, v), preset.values);
            instrument.reset();
            let key = if preset.name.contains("bass") { 36.0 } else { 60.0 };
            instrument.note_on(NoteOn { id: 1, key, velocity: 0.8, pan: 0.0, ..Default::default() });
            let (mut left, mut right) = (vec![0.0; 96_000], vec![0.0; 96_000]);
            for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
                instrument.render(l, r, &Context::default());
            }
            let peak = left.iter().chain(&right).fold(0.0f32, |a, x| a.max(x.abs()));
            assert!((0.05..=1.3).contains(&peak), "{} {} peaks at {peak}", kind.id, preset.name);
        }
    }
}

#[test]
fn a_slicer_finds_the_hits_and_plays_them_from_the_keys() {
    let mut noise = common::Noise::default();
    let mut data = vec![0.0; 48_000];
    let starts = [0, 12_000, 21_000, 36_000];
    for (i, start) in starts.iter().enumerate() {
        for (n, x) in data[*start..*start + 6000].iter_mut().enumerate() {
            *x = noise.next() * (0.3 + 0.2 * i as f32) * (-(n as f32) / 1500.0).exp();
        }
    }
    let sample = Arc::new(Sample::mono(data.clone(), RATE));
    let hits = instruments::slicer::Hits::of(&sample);
    let cuts = hits.cuts(0.0, 50.0, data.len());
    assert_eq!(cuts.len(), 4, "{cuts:?}");
    for (cut, start) in cuts.iter().zip(starts) {
        assert!(cut.abs_diff(start) < 24, "{cuts:?}");
    }
    assert_eq!(hits.cuts(1.0, 50.0, data.len()), [0, 12_000, 24_000, 36_000]);
    let third = play("slicer", Some(sample.clone()), &[], 62.0, 15_000);
    assert!((third[100..2000].iter().zip(&data[cuts[2] + 100..]).all(|(a, b)| (a - b).abs() < 1e-3)));
    assert!(peak(&third[14_995..]) < 0.2);
    assert_eq!(peak(&play("slicer", Some(sample.clone()), &[], 64.0, 4000)), 0.0);
    assert_eq!(peak(&play("slicer", Some(sample), &[], 40.0, 4000)), 0.0);
}

fn loudest(data: &[f32]) -> f32 {
    let size = 8192;
    let level = |hertz: f32| {
        let turn = |i: usize| std::f32::consts::TAU * hertz * i as f32 / RATE;
        let window = |i: usize| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos();
        let part = |f: fn(f32) -> f32| data[..size].iter().enumerate().map(|(i, x)| x * window(i) * f(turn(i))).sum::<f32>();
        part(f32::sin).powi(2) + part(f32::cos).powi(2)
    };
    (100..1200).map(|h| h as f32).max_by(|a, b| level(*a).total_cmp(&level(*b))).unwrap()
}

#[test]
fn held_notes_slide_to_another_key() {
    let sample = Arc::new(Sample::mono(sine(261.63, 200_000, 0.5), RATE));
    let plain: &[(&str, f32)] = &[("wave_a", 3.0), ("mix", 0.0), ("cutoff", 20_000.0), ("filter_env", 0.0)];
    let bare: &[(&str, f32)] = &[("b_level", 0.0), ("c_level", 0.0), ("d_level", 0.0)];
    let string: &[(&str, f32)] = &[("double", 0.0), ("decay", 20.0), ("body", 0.0), ("bright", 40.0), ("hard", 10.0)];
    let kinds = [("sampler", &[][..]), ("synth", plain), ("fm", bare), ("wavetable", &[("position", 0.0), ("table", 0.0)]), ("additive", &[]), ("pluck", string)];
    let font = Arc::new(Sample::font(Font::read(&small_font()).unwrap()));
    let drum: &[(&str, f32)] = &[("decay", 100.0), ("tone", 0.0), ("snap", 0.0), ("drive", 0.0)];
    let kinds = kinds.map(|(kind, values)| (kind, values, sample.clone(), 60.0, 261.6));
    let more = [
        ("slicer", &[("cut", 1.0)][..], sample.clone(), 60.0, 261.6),
        ("soundfont", &[("reverb", 0.0)], font, 60.0, 262.2),
        ("drum", drum, sample.clone(), 90.0, 260.2),
    ];
    for (kind, values, sample, key, hertz) in kinds.into_iter().chain(more) {
        let mut instrument = create_instrument(kind, RATE, Some(sample)).unwrap();
        set(kind, |i, v| instrument.set_param(i, v), values);
        instrument.note_on(NoteOn { id: 1, key, velocity: 1.0, pan: 0.0, ..Default::default() });
        let mut render = |frames: usize| {
            let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
            instrument.render(&mut left, &mut right, &Context::default());
            instrument.slide(key + 7.0, 4800.0);
            left
        };
        let before = loudest(&render(9600));
        assert!((before - hertz).abs() < if kind == "drum" { 16.0 } else { 4.0 }, "{kind}: {before}");
        render(4800);
        let after = loudest(&render(9600));
        assert!((after - hertz * 1.4983).abs() < 4.0, "{kind}: {after}");
    }
}

#[test]
fn soundfont_notes_have_their_own_pitch_and_side() {
    let font = Arc::new(Sample::font(Font::read(&small_font()).unwrap()));
    let mut player = create_instrument("soundfont", RATE, Some(font)).unwrap();
    set("soundfont", |i, v| player.set_param(i, v), &[("reverb", 0.0)]);
    let mut run = |notes: &[(u32, f32, f32)], off: &[u32], slide: Option<f32>| {
        off.iter().for_each(|id| player.note_off(*id));
        notes.iter().for_each(|(id, key, pan)| player.note_on(NoteOn { id: *id, key: *key, velocity: 1.0, pan: *pan, ..Default::default() }));
        if let Some(key) = slide {
            player.slide(key, 100.0);
        }
        let (mut left, mut right) = (vec![0.0; 14_400], vec![0.0; 14_400]);
        player.render(&mut left, &mut right, &Context::default());
        (left.split_off(6000), right.split_off(6000))
    };
    let (left, right) = run(&[(1, 69.5, -1.0), (2, 57.0, 1.0)], &[], None);
    assert!((loudest(&left) - 453.9).abs() < 3.0, "{}", loudest(&left));
    assert!((loudest(&right) - 220.5).abs() < 3.0, "{}", loudest(&right));
    let (left, right) = run(&[], &[], Some(60.0));
    assert!((loudest(&left) - 453.9).abs() < 3.0 && (loudest(&right) - 262.2).abs() < 3.0, "only the nearest note slides");
    let many: Vec<_> = (0..40).map(|i| (10 + i, 40.0 + i as f32, 0.0)).collect();
    run(&many, &[1, 2], None);
    let ids: Vec<u32> = many.iter().map(|n| n.0).collect();
    run(&[], &ids, None);
    run(&[], &[], None);
    assert!(peak(&run(&[], &[], None).0) < 1e-3, "every note ends");
}

#[test]
fn a_step_gate_follows_the_song() {
    let mut effect = create_effect("steps", RATE, None).unwrap();
    set("steps", |i, v| effect.set_param(i, v), &[("smooth", 0.0)]);
    let (mut left, mut right) = (vec![1.0; 12_000], vec![1.0; 12_000]);
    effect.process(&mut left, &mut right, None, &Context { bpm: 120.0, playing: true, quarter: 4.25 });
    assert!(left[3000] < 0.01 && left[9000] > 0.99, "{} {}", left[3000], left[9000]);
}

#[test]
fn the_bands_of_a_compressor_add_up_to_the_input() {
    for hertz in [60.0, 160.0, 700.0, 2800.0, 9000.0] {
        let input = sine(hertz, 24_000, 0.5);
        let ratios = [("low_ratio", 1.0), ("mid_ratio", 1.0), ("high_ratio", 1.0)];
        let (out, _) = run_effect("multiband", &ratios, &input);
        assert!((peak(&out[12_000..]) - 0.5).abs() < 0.02, "{hertz}: {}", peak(&out[12_000..]));
        let (out, _) = run_effect("multiband", &[], &input);
        assert!(peak(&out[12_000..]) < 0.35, "{hertz}: {}", peak(&out[12_000..]));
    }
}

#[test]
fn a_shifted_pitch_and_a_shaped_transient() {
    let input = sine(300.0, 48_000, 0.5);
    let (out, _) = run_effect("pitch", &[("semitones", 12.0), ("mix", 100.0)], &input);
    assert!((loudest(&out[20_000..]) - 600.0).abs() < 12.0, "{}", loudest(&out[20_000..]));
    let hit: Vec<f32> = sine(200.0, 24_000, 0.5).iter().enumerate().map(|(i, x)| x * (-(i as f32) / 6000.0).exp()).collect();
    let ratio = |values: &[(&str, f32)]| {
        let out = run_effect("transient", values, &hit).0;
        peak(&out[..1200]) / peak(&out[9600..12_000])
    };
    let plain = ratio(&[]);
    assert!(ratio(&[("attack", 80.0)]) > plain * 1.2 && ratio(&[("sustain", 80.0)]) < plain * 0.8);
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out.resize(out.len() + body.len() % 2, 0);
    out
}

fn named(name: &str) -> [u8; 20] {
    std::array::from_fn(|i| name.as_bytes().get(i).copied().unwrap_or(0))
}

fn little(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn small_font() -> Vec<u8> {
    let period = 100;
    let wave: Vec<u16> = (0..period * 20 + 46)
        .map(|i| if i < period * 20 { ((i as f32 / period as f32 * std::f32::consts::TAU).sin() * 20_000.0) as i16 as u16 } else { 0 })
        .collect();
    let text = |body: &str| {
        let mut bytes = body.as_bytes().to_vec();
        bytes.resize((body.len() + 2) & !1, 0);
        bytes
    };
    let info = [b"INFO".to_vec(), chunk(b"ifil", &little(&[2, 1])), chunk(b"isng", &text("EMU8000")), chunk(b"INAM", &text("Test"))].concat();
    let data = [b"sdta".to_vec(), chunk(b"smpl", &little(&wave))].concat();
    let preset = |name: &str, program: u16, bag: u16| [named(name).to_vec(), little(&[program, 0, bag]), vec![0; 12]].concat();
    let instrument = |name: &str, bag: u16| [named(name).to_vec(), little(&[bag])].concat();
    let numbers = |values: [u32; 5]| values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let header = |name: &str, values: [u32; 5], key: u8, kind: u16| {
        [named(name).to_vec(), numbers(values), vec![key, 0], little(&[0, kind])].concat()
    };
    let last = period as u32 * 20;
    let parts = [
        b"pdta".to_vec(),
        chunk(b"phdr", &[preset("Second", 5, 0), preset("First", 0, 1), preset("EOP", 0, 2)].concat()),
        chunk(b"pbag", &little(&[0, 0, 2, 0, 3, 0])),
        chunk(b"pmod", &[0; 10]),
        chunk(b"pgen", &little(&[51, 12, 41, 0, 41, 0, 0, 0])),
        chunk(b"inst", &[instrument("Tone", 0), instrument("EOI", 1)].concat()),
        chunk(b"ibag", &little(&[0, 0, 2, 0])),
        chunk(b"imod", &[0; 10]),
        chunk(b"igen", &little(&[54, 1, 53, 0, 0, 0])),
        chunk(b"shdr", &[header("Sine", [0, last, 0, last, 44_100], 69, 1), header("EOS", [0; 5], 0, 0)].concat()),
    ];
    let body = [b"sfbk".to_vec(), chunk(b"LIST", &info), chunk(b"LIST", &data), chunk(b"LIST", &parts.concat())].concat();
    chunk(b"RIFF", &body)
}

#[test]
fn a_soundfont_is_read_and_played() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tone.sf2");
    if !file.exists() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, small_font()).unwrap();
    }
    assert!(std::fs::read(&file).unwrap() == small_font());
    let font = Font::read(&small_font()).unwrap();
    let names: Vec<_> = font.sounds.iter().map(|s| (s.name.as_str(), s.bank, s.program)).collect();
    assert_eq!(names, [("First", 0, 0), ("Second", 0, 5)]);
    let sample = Arc::new(Sample::font(font));
    let dry = ("reverb", 0.0);
    let tone = play("soundfont", Some(sample.clone()), &[dry], 69.0, 24_000);
    assert!(peak(&tone) > 0.05 && (loudest(&tone[4000..]) - 441.0).abs() < 4.0, "{} {}", peak(&tone), loudest(&tone[4000..]));
    let other = play("soundfont", Some(sample.clone()), &[dry, ("sound", 1.0)], 69.0, 24_000);
    assert!((loudest(&other[4000..]) - 882.0).abs() < 6.0, "{}", loudest(&other[4000..]));
    let low = play("soundfont", Some(sample), &[dry, ("octave", -1.0)], 69.0, 24_000);
    assert!((loudest(&low[4000..]) - 220.5).abs() < 4.0);
    assert!(Font::read(b"RIFF nothing").is_err());
    assert_eq!(peak(&play("soundfont", None, &[], 60.0, 1000)), 0.0);
}

#[test]
fn new_instruments_are_in_tune() {
    let string: &[(&str, f32)] = &[("double", 0.0), ("body", 0.0), ("bright", 70.0), ("decay", 8.0)];
    for (kind, values) in [("pluck", string), ("additive", &[]), ("wavetable", &[("position", 66.0)])] {
        for (key, hertz) in [(45.0, 110.0), (57.0, 220.0), (69.0, 440.0), (81.0, 880.0)] {
            let out = play(kind, None, values, key, 24_000);
            let found = loudest(&out[4800..]);
            let ratio = found / hertz;
            assert!((ratio - ratio.round()).abs() < 0.012 * ratio.max(1.0) && ratio > 0.98, "{kind} at {hertz}: {found}");
        }
    }
}

#[test]
fn every_wavetable_position_is_heard_and_stays_below_the_limit() {
    for table in 0..instruments::wavetable::TABLES.len() - 1 {
        for position in [0.0, 37.0, 100.0] {
            let values = [("table", table as f32), ("position", position), ("filter", 0.0)];
            for key in [30.0, 96.0] {
                let level = loudness(&play("wavetable", None, &values, key, 9600)[2400..]);
                assert!((0.03..0.6).contains(&level), "{table} {position} {key}: {level}");
            }
        }
    }
}

#[test]
fn a_table_made_from_a_sample_keeps_its_shape() {
    let cycle: Vec<f32> = (0..600).map(|i| (i as f32 / 600.0 * TAU * 3.0).sin()).collect();
    let sample = Arc::new(Sample::mono(cycle, RATE));
    let out = play("wavetable", Some(sample), &[("filter", 0.0)], 57.0, 24_000);
    assert!((loudest(&out[4800..]) - 660.0).abs() < 4.0, "{}", loudest(&out[4800..]));
}

#[test]
fn grains_keep_the_pitch_at_any_speed() {
    let sample = Arc::new(Sample::mono(sine(330.0, 96_000, 0.5), RATE));
    for speed in [0.0, 25.0, -100.0] {
        let out = play("grain", Some(sample.clone()), &[("speed", speed), ("position", 50.0), ("spread", 0.0)], 60.0, 30_000);
        assert!((loudest(&out[9600..]) - 330.0).abs() < 6.0, "{speed}: {}", loudest(&out[9600..]));
        assert!((0.1..1.2).contains(&peak(&out[9600..])), "{speed}: {}", peak(&out[9600..]));
    }
}

#[test]
fn a_convolution_with_one_click_is_a_delay() {
    let mut click = vec![0.0; 2000];
    click[1500] = 1.0;
    let mut effect = create_effect("convolver", RATE, Some(Arc::new(Sample::mono(click, RATE)))).unwrap();
    set("convolver", |i, v| effect.set_param(i, v), &[("mix", 100.0), ("low_cut", 20.0), ("high_cut", 20_000.0)]);
    let input = sine(300.0, 9600, 0.5);
    let (mut left, mut right) = (input.clone(), vec![0.0; 9600]);
    for (l, r) in left.chunks_mut(128).zip(right.chunks_mut(128)) {
        effect.process(l, r, None, &Context::default());
    }
    let late = 1500 + effect.latency();
    let worst = (4000..9000).map(|i| (left[i] - input[i - late] * 0.9).abs()).fold(0.0, f32::max);
    assert!(worst < 0.05, "{worst}");
    assert!(peak(&right) < 1e-4 && peak(&left[..late - 5]) < 1e-3);
}

#[test]
fn a_made_space_rings_and_dies_away() {
    let mut input = vec![0.0; 192_000];
    input[0] = 1.0;
    for space in 0..effects::convolver::SPACES.len() - 1 {
        let (out, right) = run_effect("convolver", &[("space", space as f32), ("mix", 100.0)], &input);
        let (early, late) = (loudness(&out[1000..9000]), loudness(&out[180_000..]));
        assert!(early > 1e-4 && late < early * 0.2, "{space}: {early} {late}");
        assert_ne!(out[5000], right[5000]);
    }
}

#[test]
fn a_frequency_is_shifted_without_a_mirror_image() {
    let input = sine(500.0, 24_000, 0.5);
    let (out, _) = run_effect("shifter", &[("shift", 100.0), ("mix", 100.0)], &input);
    assert!((loudest(&out[9600..]) - 600.0).abs() < 2.0);
    let level = loudness(&out[9600..]) / loudness(&input[9600..]);
    assert!((level - 1.0).abs() < 0.02, "{level}");
}

#[test]
fn a_wrong_note_is_moved_into_the_scale() {
    for (hertz, scale, right) in [(452.0, 0.0, 440.0), (277.2, 1.0, 293.7), (150.0, 0.0, 146.8)] {
        let wave: Vec<f32> = (0..48_000).map(|i| ((i as f32 * hertz / RATE * TAU).sin() + (i as f32 * hertz * 2.0 / RATE * TAU).sin() * 0.4) * 0.3).collect();
        let (out, _) = run_effect("tuner", &[("scale", scale), ("speed", 0.0)], &wave);
        let found = loudest(&out[24_000..]);
        let near = if (hertz - 277.2f32).abs() < 0.1 { (found - 293.7).abs() < 5.0 || (found - 261.6).abs() < 5.0 } else { (found - right).abs() < 3.0 };
        assert!(near, "{hertz} became {found}");
        assert!((0.15..0.6).contains(&peak(&out[24_000..])));
    }
}

#[test]
fn a_stutter_repeats_and_a_tape_stops() {
    let ramp: Vec<f32> = (0..48_000).map(|i| (i % 6000) as f32 / 6000.0 * if i < 6000 { 1.0 } else { -1.0 }).collect();
    let (out, _) = run_effect("stutter", &[("repeat", 4.0)], &ramp);
    assert!((out[3000] - 0.5).abs() < 0.01 && (out[9000] - 0.5).abs() < 0.02 && (out[33_000] - 0.5).abs() < 0.02, "{}", out[9000]);
    let (out, _) = run_effect("stutter", &[("repeat", 4.0), ("reverse", 1.0)], &ramp);
    assert!((out[6000 + 1500] - 0.75).abs() < 0.02, "{}", out[7500]);
    let tone = sine(400.0, 48_000, 0.5);
    let (out, _) = run_effect("stutter", &[("stop", 1.0), ("stop_time", 500.0)], &tone);
    assert!(peak(&out[2000..6000]) > 0.4 && peak(&out[30_000..]) < 0.01);
    assert!(crossings(&out[12_000..18_000]) < crossings(&tone[12_000..18_000]) * 2 / 3);
}

#[test]
fn a_vocoder_speaks_with_its_carrier() {
    let voice: Vec<f32> = sine(700.0, 24_000, 0.5).iter().enumerate().map(|(i, x)| if i < 12_000 { *x } else { 0.0 }).collect();
    let (out, _) = run_effect("vocoder", &[("breath", 0.0)], &voice);
    let (loud, quiet) = (loudness(&out[6000..12_000]), loudness(&out[21_000..]));
    assert!(loud > 0.02 && quiet < loud * 0.1, "{loud} {quiet}");
}

#[test]
fn taps_repeat_in_time() {
    let mut input = vec![0.0; 30_000];
    input[0] = 1.0;
    let values = [("sync", 3.0), ("taps", 4.0), ("sides", 0.0), ("shape", 0.0), ("mix", 100.0), ("high_cut", 20_000.0)];
    let (out, _) = run_effect("taps", &values, &input);
    for tap in 1..=4 {
        let at = tap * 6000;
        let near = (at - 20..at + 20).max_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs())).unwrap();
        assert!(near.abs_diff(at) <= 1 && out[near] > 0.5, "{tap}: {near} {}", out[near]);
    }
}

fn beside_the_note(data: &[f32], hertz: f32) -> f32 {
    let size = 32_768;
    let window = fft::hann(size);
    let mut re: Vec<f32> = data[..size].iter().zip(&window).map(|(x, w)| x * w * w).collect();
    let mut im = vec![0.0; size];
    fft::Fft::new(size).forward(&mut re, &mut im);
    let (mut own, mut other) = (0.0, 0.0);
    for i in 1..(18_000.0 / RATE * size as f32) as usize {
        let at = i as f32 * RATE / size as f32;
        let near = (at / hertz).round().max(1.0) * hertz;
        let sum = if (at - near).abs() < 8.0 * RATE / size as f32 { &mut own } else { &mut other };
        *sum += re[i] * re[i] + im[i] * im[i];
    }
    10.0 * (other / own).log10()
}

#[test]
fn high_notes_have_no_foreign_tones() {
    let saw: Vec<f32> = {
        let part = |i: usize, h: usize| (std::f64::consts::TAU * 261.6256 * h as f64 * i as f64 / RATE as f64).sin() / h as f64;
        (0..300_000).map(|i| (1..80).map(|h| part(i, h)).sum::<f64>() as f32 * 0.3).collect()
    };
    let sample = Arc::new(Sample::mono(saw, RATE));
    let open: &[(&str, f32)] = &[("mix", 0.0), ("cutoff", 20_000.0), ("filter_env", 0.0), ("sustain", 100.0)];
    let kinds = [
        ("synth", [open, &[("wave_a", 0.0)]].concat()),
        ("synth", [open, &[("wave_a", 1.0), ("width", 30.0)]].concat()),
        ("synth", [open, &[("wave_a", 2.0)]].concat()),
        ("sampler", vec![]),
    ];
    for (kind, values) in kinds {
        for key in [72.0f32, 81.0, 89.0, 97.0] {
            let data = play(kind, Some(sample.clone()), &values, key, 40_000);
            let level = beside_the_note(&data[4000..], common::key_to_hertz(key));
            assert!(level < -60.0, "{kind} {values:?} at {key}: {level}");
        }
    }
}

#[test]
fn a_string_is_in_tune_and_rings_as_long_as_it_says() {
    let plain = [("double", 0.0), ("body", 0.0), ("spread", 0.0), ("ring", 1.0), ("place", 40.0)];
    for bright in [10.0, 60.0, 100.0] {
        for key in [28.0f32, 40.0, 52.0, 64.0, 76.0, 88.0, 100.0] {
            let values = [&plain[..], &[("bright", bright), ("decay", 2.0)]].concat();
            let data = play("pluck", None, &values, key, 80_000);
            let hertz = common::key_to_hertz(key);
            let level = |from: usize, hertz: f32| {
                let window = |i: usize| 0.5 - 0.5 * (i as f32 / 16_000.0 * std::f32::consts::TAU).cos();
                let part = |turn: f64| {
                    let one = |(i, x): (usize, &f32)| (x * window(i)) as f64 * (std::f64::consts::TAU * (hertz as f64 * i as f64 / RATE as f64 + turn)).sin();
                    data[from..from + 16_000].iter().enumerate().map(one).sum::<f64>()
                };
                part(0.0).hypot(part(0.25))
            };
            let cents = (-60..=60).map(|c| c as f32).max_by(|a, b| {
                let at = |c: f32| level(4000, hertz * 2f32.powf(c / 1200.0));
                at(*a).total_cmp(&at(*b))
            });
            assert!(cents.unwrap().abs() <= 3.0, "{key} at {bright}: {cents:?}");
            let fall = 20.0 * (level(4000, hertz) / level(52_000, hertz)).log10();
            assert!((fall - 30.0).abs() < 4.0, "{key} at {bright} falls by {fall}");
        }
    }
}

#[test]
fn a_string_never_grows() {
    for bright in [0.0, 50.0, 100.0] {
        for key in (0..=127).step_by(9) {
            let values = [("bright", bright), ("decay", 20.0), ("body", 0.0), ("ring", 1.0)];
            let data = play("pluck", None, &values, key as f32, 192_000);
            let energy = |part: &[f32]| part.iter().map(|x| x * x).sum::<f32>();
            let (first, last) = (energy(&data[..48_000]), energy(&data[144_000..]));
            assert!(peak(&data) < 3.0 && last <= first, "{key} at {bright}: {} {first} {last}", peak(&data));
        }
    }
}

fn bend(data: &[f32]) -> f32 {
    data.windows(4).map(|w| (w[3] - 3.0 * w[2] + 3.0 * w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn a_moved_control_does_not_click() {
    let tone = sine(130.0, 24_064, 0.5);
    for kind in DEVICES.iter().filter(|d| d.kind == DeviceType::Effect) {
        for (index, spec) in kind.params.iter().enumerate() {
            for part in [0.1, -0.1] {
                let mut effect = create_effect(kind.id, RATE, None).unwrap();
                let mut out = Vec::new();
                for (turn, block) in tone.chunks(256).enumerate() {
                    if turn == 47 {
                        effect.set_param(index, spec.from_unit(spec.to_unit(spec.default) + part));
                    }
                    let (mut left, mut right) = (block.to_vec(), block.to_vec());
                    effect.process(&mut left, &mut right, None, &Context::default());
                    out.extend(left);
                }
                let (before, after) = (bend(&out[6000..12_032]), bend(&out[12_028..18_000]));
                assert!(after < 0.1 + before * 2.0, "{} {} by {part}: {before} {after}", kind.id, spec.id);
            }
        }
    }
}

#[test]
fn a_control_arrives_at_its_value() {
    let level = |values: &[(f32, usize)]| {
        let mut effect = create_effect("gain", RATE, None).unwrap();
        let index = device("gain").unwrap().param("gain").unwrap();
        let mut last = 0.0;
        for (value, frames) in values {
            effect.set_param(index, *value);
            let (mut left, mut right) = (vec![1.0; *frames], vec![1.0; *frames]);
            effect.process(&mut left, &mut right, None, &Context::default());
            last = left[frames - 1];
        }
        last
    };
    assert!((level(&[(-6.0, 4000)]) - db_to_gain(-6.0)).abs() < 1e-3);
    assert!((level(&[(0.0, 4000), (-12.0, 8000)]) - db_to_gain(-12.0)).abs() < 1e-3);
    assert!((level(&[(0.0, 4000), (-12.0, 100), (3.0, 8000)]) - db_to_gain(3.0)).abs() < 2e-3);
}

#[test]
fn a_voice_that_is_taken_over_fades() {
    let sample = Arc::new(Sample::mono(sine(130.0, 200_000, 0.5), RATE));
    let round: &[(&str, f32)] = &[("wave_a", 3.0), ("mix", 0.0), ("cutoff", 20_000.0), ("filter_env", 0.0)];
    let bare: &[(&str, f32)] = &[("b_level", 0.0), ("c_level", 0.0), ("d_level", 0.0)];
    let kinds = [("sampler", &[("cut", 0.0)][..]), ("synth", round), ("fm", bare), ("wavetable", &[("position", 0.0), ("table", 0.0)])];
    for (kind, values) in kinds {
        let jump = |count: u32| {
            let mut instrument = create_instrument(kind, RATE, Some(sample.clone())).unwrap();
            set(kind, |i, v| instrument.set_param(i, v), values);
            let mut out = Vec::new();
            for id in 0..count {
                instrument.note_on(NoteOn { id, key: 48.0, velocity: 0.9, ..Default::default() });
                let (mut left, mut right) = (vec![0.0; 331], vec![0.0; 331]);
                instrument.render(&mut left, &mut right, &Context::default());
                out.extend(left);
            }
            bend(&out)
        };
        let (few, many) = (jump(10), jump(60));
        assert!(many < few * 2.5 + 1e-4, "{kind}: {few} {many}");
    }
}
