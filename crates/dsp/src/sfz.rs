use std::collections::HashMap;

use crate::sample::Sample;

const NESTED: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Looping {
    #[default]
    Unset,
    Never,
    ToEnd,
    Always,
    WhileHeld,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterKind {
    #[default]
    Low,
    High,
    Band,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub sound: usize,
    pub keys: (u8, u8),
    pub levels: (u8, u8),
    pub root: f32,
    pub tune: f32,
    pub key_track: f32,
    pub gain: f32,
    pub velocity: f32,
    pub pan: f32,
    pub from: f64,
    pub to: Option<f64>,
    pub looping: Looping,
    pub loops: Option<(f64, f64)>,
    pub delay: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub cutoff: Option<f32>,
    pub filter: FilterKind,
    pub q: f32,
    pub filter_key: f32,
    pub filter_velocity: f32,
    pub turn: (u32, u32),
    pub chance: (f32, f32),
    pub group: i64,
    pub off_by: Option<i64>,
    pub off_fast: bool,
    pub on_release: bool,
    pub switch: Option<u8>,
    pub fade_keys: [(u8, u8); 2],
    pub fade_levels: [(u8, u8); 2],
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Patch {
    pub sounds: Vec<Sample>,
    pub zones: Vec<Zone>,
    pub switches: Option<(u8, u8)>,
    pub first_switch: Option<u8>,
}

type Values = HashMap<String, String>;

fn key_number(text: &str) -> Option<i32> {
    let text = text.trim();
    if let Ok(number) = text.parse::<i32>() {
        return Some(number);
    }
    let mut chars = text.chars();
    let step = match chars.next()?.to_ascii_lowercase() {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (shift, rest) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    Some((rest.parse::<i32>().ok()? + 1) * 12 + step + shift)
}

pub fn joined(text: &str, read: &mut dyn FnMut(&str) -> Option<String>) -> String {
    fn walk(text: &str, read: &mut dyn FnMut(&str) -> Option<String>, words: &mut Vec<(String, String)>, depth: usize, out: &mut String) {
        let mut rest = text;
        let mut clean = String::with_capacity(text.len());
        while let Some(at) = rest.find("/*") {
            clean.push_str(&rest[..at]);
            rest = rest[at..].find("*/").map_or("", |end| &rest[at + end + 2..]);
        }
        clean.push_str(rest);
        for line in clean.lines() {
            let line = line.split("//").next().unwrap_or_default().trim();
            if let Some(name) = line.strip_prefix("#include") {
                let name = name.trim().trim_matches('"');
                if let Some(more) = (depth < NESTED).then(|| read(name)).flatten() {
                    walk(&more, read, words, depth + 1, out);
                }
                continue;
            }
            if let Some(rule) = line.strip_prefix("#define") {
                let mut parts = rule.split_whitespace();
                if let (Some(name), Some(value)) = (parts.next(), parts.next()) {
                    words.retain(|w| w.0 != name);
                    words.push((name.into(), value.into()));
                    words.sort_by_key(|w| std::cmp::Reverse(w.0.len()));
                }
                continue;
            }
            let mut line = line.to_string();
            if line.contains('$') {
                words.iter().for_each(|(name, value)| line = line.replace(name, value));
            }
            if !line.is_empty() {
                out.push_str(&line);
                out.push('\n');
            }
        }
    }
    let mut out = String::new();
    walk(text, read, &mut Vec::new(), 0, &mut out);
    out
}

fn sections(text: &str) -> Vec<(String, Values)> {
    let mut found: Vec<(String, Values)> = Vec::new();
    let is_name = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    for line in text.lines() {
        let mut open: Option<String> = None;
        let line = line.replace('<', " <").replace('>', "> ");
        for word in line.split(' ') {
            if let Some(name) = word.strip_prefix('<').and_then(|w| w.strip_suffix('>')) {
                found.push((name.to_lowercase(), Values::new()));
                open = None;
                continue;
            }
            let Some((_, values)) = found.last_mut() else { continue };
            match word.split_once('=').filter(|(name, _)| is_name(name)) {
                Some((name, value)) => {
                    let name = name.to_lowercase();
                    values.insert(name.clone(), value.into());
                    open = Some(name);
                }
                None => {
                    if let Some(value) = open.as_ref().and_then(|name| values.get_mut(name)) {
                        value.push(' ');
                        value.push_str(word);
                    }
                }
            }
        }
    }
    found.iter_mut().flat_map(|f| f.1.values_mut()).for_each(|v| *v = v.trim().to_string());
    found
}

fn number(values: &Values, name: &str) -> Option<f32> {
    values.get(name)?.parse().ok()
}

fn is_reachable(values: &Values, control: &Values) -> bool {
    let default = |cc: &str| {
        number(control, &format!("set_cc{cc}")).unwrap_or(match cc {
            "7" => 100.0,
            "10" => 64.0,
            "11" => 127.0,
            _ => 0.0,
        })
    };
    let low = values.iter().filter_map(|(name, value)| Some((name.strip_prefix("locc")?, value.parse::<f32>().ok()?)));
    let high = values.iter().filter_map(|(name, value)| Some((name.strip_prefix("hicc")?, value.parse::<f32>().ok()?)));
    let starts_by_control = values.keys().any(|n| n.starts_with("on_locc") || n.starts_with("start_locc"));
    !starts_by_control && low.into_iter().all(|(cc, v)| default(cc) >= v) && high.into_iter().all(|(cc, v)| default(cc) <= v)
}

fn zone(values: &Values, control: &Values, sound: usize) -> Option<Zone> {
    let shift = number(control, "note_offset").unwrap_or(0.0) + number(control, "octave_offset").unwrap_or(0.0) * 12.0;
    let raw = |name: &str| values.get(name).and_then(|v| key_number(v));
    let key = |name: &str| raw(name).map(|k| (k + shift as i32).clamp(-1, 127));
    let whole = |name: &str, other: u8| number(values, name).map_or(other, |v| v.clamp(0.0, 127.0) as u8);
    let one = key("key");
    let (low, high) = (key("lokey").or(one).unwrap_or(0), key("hikey").or(one).unwrap_or(127));
    if high < 0 || low > high || number(values, "end") == Some(-1.0) {
        return None;
    }
    let get = |name: &str, other: f32| number(values, name).unwrap_or(other);
    let decibels = get("volume", 0.0) + get("group_volume", 0.0) + get("master_volume", 0.0) + get("global_volume", 0.0);
    let looping = match values.get("loop_mode").or(values.get("loopmode")).map(String::as_str) {
        Some("no_loop") => Looping::Never,
        Some("one_shot") => Looping::ToEnd,
        Some("loop_continuous") => Looping::Always,
        Some("loop_sustain") => Looping::WhileHeld,
        _ => Looping::Unset,
    };
    let loops = number(values, "loop_start").or(number(values, "loopstart")).zip(number(values, "loop_end").or(number(values, "loopend")));
    let kind = values.get("fil_type").or(values.get("filtype")).map_or("lpf", String::as_str);
    let cents = |name: &str| get(name, 0.0) / 1200.0;
    let fade = |a: &str, b: &str, other: (u8, u8)| match (raw(a).or(number(values, a).map(|v| v as i32)), raw(b).or(number(values, b).map(|v| v as i32))) {
        (None, None) => other,
        (low, high) => (low.unwrap_or(other.0 as i32).clamp(0, 127) as u8, high.unwrap_or(other.1 as i32).clamp(0, 127) as u8),
    };
    Some(Zone {
        sound,
        keys: (low.max(0) as u8, high as u8),
        levels: (whole("lovel", 0), whole("hivel", 127)),
        root: key("pitch_keycenter").or(one).unwrap_or(60) as f32,
        tune: get("transpose", 0.0) + (get("tune", 0.0) + get("pitch", 0.0)) / 100.0,
        key_track: get("pitch_keytrack", 100.0) / 100.0,
        gain: 10f32.powf(decibels / 20.0) * get("amplitude", 100.0) / 100.0,
        velocity: (get("amp_veltrack", 100.0) / 100.0).clamp(-1.0, 1.0),
        pan: (get("pan", 0.0) / 100.0).clamp(-1.0, 1.0),
        from: get("offset", 0.0).max(0.0) as f64,
        to: number(values, "end").map(|v| v as f64 + 1.0),
        looping,
        loops: loops.map(|(a, b)| (a as f64, b as f64 + 1.0)),
        delay: (get("delay", 0.0) + get("ampeg_delay", 0.0)).max(0.0),
        attack: get("ampeg_attack", 0.0).max(0.0),
        decay: get("ampeg_decay", 0.0).max(0.0),
        sustain: (get("ampeg_sustain", 100.0) / 100.0).clamp(0.0, 1.0),
        release: get("ampeg_release", 0.03).max(0.005),
        cutoff: number(values, "cutoff").filter(|c| *c > 0.0),
        filter: if kind.starts_with("hpf") { FilterKind::High } else if kind.starts_with("bpf") { FilterKind::Band } else { FilterKind::Low },
        q: 0.707 * 10f32.powf(get("resonance", 0.0).clamp(0.0, 40.0) / 20.0),
        filter_key: cents("fil_keytrack"),
        filter_velocity: cents("fil_veltrack"),
        turn: (get("seq_position", 1.0).max(1.0) as u32 - 1, get("seq_length", 1.0).max(1.0) as u32),
        chance: (get("lorand", 0.0), get("hirand", 1.0)),
        group: get("group", 0.0) as i64,
        off_by: number(values, "off_by").or(number(values, "offby")).map(|v| v as i64),
        off_fast: values.get("off_mode").is_none_or(|m| m != "normal"),
        on_release: values.get("trigger").is_some_and(|t| t.starts_with("release")),
        switch: key("sw_last").map(|k| k.max(0) as u8),
        fade_keys: [fade("xfin_lokey", "xfin_hikey", (0, 0)), fade("xfout_lokey", "xfout_hikey", (127, 127))],
        fade_levels: [fade("xfin_lovel", "xfin_hivel", (0, 0)), fade("xfout_lovel", "xfout_hivel", (127, 127))],
    })
}

const CYCLE: usize = 2048;
const MIDDLE_C: f32 = 261.625_58;
const BANDS: [(u8, u8); 9] = [(0, 23), (24, 35), (36, 47), (48, 59), (60, 71), (72, 83), (84, 95), (96, 107), (108, 127)];

pub fn is_made(name: &str) -> bool {
    name.starts_with('*')
}

pub fn made(name: &str) -> Option<Sample> {
    let (wave, top) = name.strip_prefix('*')?.split_once(' ')?;
    if wave == "noise" {
        let mut dice = 0x2545_f491u32;
        let mut roll = || {
            dice ^= dice << 13;
            dice ^= dice >> 17;
            dice ^= dice << 5;
            dice as f32 / u32::MAX as f32 - 0.5
        };
        return Some(Sample::mono((0..96_000).map(|_| roll()).collect(), 48_000.0));
    }
    let highest = MIDDLE_C * ((top.parse::<f32>().ok()? - 60.0) / 12.0).exp2();
    let count = ((20_000.0 / highest) as usize).clamp(1, CYCLE / 4);
    let part = |n: usize| match wave {
        "saw" => 0.6 / n as f32,
        "square" if n % 2 == 1 => 0.8 / n as f32,
        "triangle" | "tri" if n % 2 == 1 => (if n % 4 == 1 { 0.8 } else { -0.8 }) / (n * n) as f32,
        "sine" if n == 1 => 1.0,
        _ => 0.0,
    };
    let parts: Vec<(usize, f32)> = (1..=count).map(|n| (n, part(n))).filter(|p| p.1 != 0.0).collect();
    let at = |i: usize| parts.iter().map(|(n, level)| level * (std::f32::consts::TAU * ((n * i) % CYCLE) as f32 / CYCLE as f32).sin()).sum();
    Some(Sample::mono((0..CYCLE).map(at).collect(), CYCLE as f32 * MIDDLE_C))
}

fn made_zones(wave: &str, zone: &Zone, layout: &mut Layout) {
    for (low, high) in BANDS {
        let (from, to) = (zone.keys.0.max(low), zone.keys.1.min(high));
        if from > to {
            continue;
        }
        let name = format!("*{wave} {high}");
        let sound = layout.names.iter().position(|n| *n == name).unwrap_or(layout.names.len());
        if sound == layout.names.len() {
            layout.names.push(name);
        }
        let key_track = if wave == "noise" { 0.0 } else { zone.key_track };
        layout.patch.zones.push(Zone { sound, keys: (from, to), root: 60.0, key_track, looping: Looping::Always, loops: None, to: None, from: 0.0, ..zone.clone() });
    }
}

pub struct Layout {
    pub names: Vec<String>,
    pub patch: Patch,
}

pub fn read(text: &str) -> Result<Layout, String> {
    let mut control = Values::new();
    let mut levels: [Values; 3] = Default::default();
    let mut layout = Layout { names: Vec::new(), patch: Patch::default() };
    for (name, values) in sections(text) {
        let depth = match name.as_str() {
            "control" => {
                control.extend(values);
                continue;
            }
            "global" => 0,
            "master" => 1,
            "group" => 2,
            "region" => 3,
            _ => continue,
        };
        if depth < 3 {
            levels[depth] = values;
            levels[depth + 1..].iter_mut().for_each(HashMap::clear);
            continue;
        }
        let mut all = levels[0].clone();
        levels[1..].iter().chain([&values]).for_each(|v| all.extend(v.iter().map(|(a, b)| (a.clone(), b.clone()))));
        let Some(sample) = all.get("sample").filter(|s| *s != "*silence" && !s.is_empty()) else { continue };
        if !is_reachable(&all, &control) {
            continue;
        }
        let path = format!("{}{}", control.get("default_path").map_or("", String::as_str), sample).replace('\\', "/");
        let sound = layout.names.iter().position(|n| *n == path).unwrap_or(layout.names.len());
        let made = sample.strip_prefix('*').map(str::to_lowercase);
        let Some(zone) = zone(&all, &control, sound) else { continue };
        if made.is_none() && sound == layout.names.len() {
            layout.names.push(path);
        }
        let key = |name: &str| all.get(name).and_then(|v| key_number(v)).map(|k| k.clamp(0, 127) as u8);
        if let Some(range) = key("sw_lokey").zip(key("sw_hikey")) {
            layout.patch.switches.get_or_insert(range);
        }
        if layout.patch.first_switch.is_none() {
            layout.patch.first_switch = key("sw_default");
        }
        match made {
            Some(wave) => made_zones(&wave, &zone, &mut layout),
            None => layout.patch.zones.push(zone),
        }
    }
    if layout.patch.zones.is_empty() { Err("the SFZ file has no sounds in it".into()) } else { Ok(layout) }
}

impl Patch {
    pub fn seconds_loaded(&self) -> f64 {
        self.sounds.iter().map(Sample::seconds).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_pass_their_values_down() {
        let main = "// a piano\n#define $VEL 64\n<control> default_path=My Sounds\\ note_offset=12\n<global> ampeg_release=0.4 volume=-6\n\
            <group> lovel=$VEL /* loud\nones */ hivel=127\n<region> sample=C 4 loud.wav key=c4 pan=-50\n\
            <region>sample=e4.wav lokey=62 hikey=e4 pitch_keycenter=64 seq_length=2 seq_position=2\n#include \"more.sfz\"\n\
            <group>\n<region> sample=pedal.wav locc64=64\n<region> sample=*silence\n<region> sample=C 4 loud.wav key=36 end=-1";
        let mut asked = Vec::new();
        let text = joined(main, &mut |name| {
            asked.push(name.to_string());
            Some("<region> sample=g4.wav key=67 trigger=release volume=0".into())
        });
        assert_eq!(asked, ["more.sfz"]);
        let layout = read(&text).unwrap();
        assert_eq!(layout.names, ["My Sounds/C 4 loud.wav", "My Sounds/e4.wav", "My Sounds/g4.wav"]);
        let zones = &layout.patch.zones;
        assert_eq!(zones.len(), 3);
        assert_eq!((zones[0].keys, zones[0].root, zones[0].levels, zones[0].pan), ((72, 72), 72.0, (64, 127), -0.5));
        assert!((zones[0].gain - 0.501).abs() < 1e-3 && zones[0].release == 0.4);
        assert_eq!((zones[1].keys, zones[1].turn), ((74, 76), (1, 2)));
        assert!(zones[2].on_release && zones[2].gain == 1.0 && zones[2].levels.0 == 64);
        assert!(read("<region> key=3").is_err());
        assert_eq!((key_number("c#-1"), key_number("Bb3"), key_number("a4"), key_number("x")), (Some(1), Some(58), Some(69), None));
    }

    #[test]
    fn generated_waves_are_in_tune() {
        let layout = read("<region> sample=*saw lokey=30 <region> sample=*silence").unwrap();
        assert_eq!(layout.patch.zones.len(), 8);
        assert_eq!((layout.patch.zones[0].keys, layout.names[0].as_str()), ((30, 35), "*saw 35"));
        let mut patch = layout.patch;
        patch.sounds = layout.names.iter().map(|n| made(n).unwrap()).collect();
        patch.zones.iter_mut().for_each(|z| z.loops = Some((0.0, patch.sounds[z.sound].len() as f64)));
        let sample = Sample::font(crate::Font::of_patch("Saw".into(), patch));
        let mut player = crate::instruments::sfz::SfzPlayer::new(48_000.0, Some(&sample));
        use crate::Instrument;
        player.note_on(crate::NoteOn { id: 1, key: 69.0, velocity: 1.0, pan: 0.0, ..Default::default() });
        let (mut left, mut right) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        player.render(&mut left, &mut right, &crate::Context { bpm: 120.0, playing: true, quarter: 0.0 });
        let rises = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((439..=441).contains(&rises), "{rises}");
        assert!(left.iter().any(|x| x.abs() > 0.2));
    }
}
