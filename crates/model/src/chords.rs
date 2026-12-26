use crate::note_tools::ROOTS;
use crate::project::Note;
use crate::time::Tick;

const KINDS: [(&str, &[u8]); 26] = [
    ("", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("7", &[0, 4, 7, 10]),
    ("m7", &[0, 3, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("sus4", &[0, 5, 7]),
    ("sus2", &[0, 2, 7]),
    ("dim", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("m7b5", &[0, 3, 6, 10]),
    ("dim7", &[0, 3, 6, 9]),
    ("add9", &[0, 2, 4, 7]),
    ("madd9", &[0, 2, 3, 7]),
    ("9", &[0, 2, 4, 7, 10]),
    ("m9", &[0, 2, 3, 7, 10]),
    ("maj9", &[0, 2, 4, 7, 11]),
    ("7sus4", &[0, 5, 7, 10]),
    ("mmaj7", &[0, 3, 7, 11]),
    ("7", &[0, 4, 10]),
    ("m7", &[0, 3, 10]),
    ("maj7", &[0, 4, 11]),
    ("7b9", &[0, 1, 4, 7, 10]),
    ("7#5", &[0, 4, 8, 10]),
    ("5", &[0, 7]),
];

pub const PROGRESSIONS: [(&str, &[&str]); 3] = [
    (
        "Major",
        &["1 5 6m 4", "6m 4 1 5", "1 6m 4 5", "1 4 6m 5", "1 4 5 4", "2m7 57 1maj7 6m7", "1 3m 4 5", "1 5 6m 3m 4 1 4 5"],
    ),
    ("Minor", &["1m b6 b3 b7", "1m b7 b6 b7", "1m 4m b7 b3", "1m b7 b6 5", "1m 4m 5m 1m", "1m b6 4m 5", "1m7 4m7 b7 b3maj7"]),
    ("Blues", &["17 17 17 17 47 47 17 17 57 47 17 57"]),
];

const LONG: usize = 8;

pub fn chord_name(keys: &[u8]) -> Option<String> {
    let bass = keys.iter().min()? % 12;
    let mut notes: Vec<u8> = keys.iter().map(|k| k % 12).collect();
    notes.sort_unstable();
    notes.dedup();
    let kind = |root: u8| {
        let mut steps: Vec<u8> = notes.iter().map(|n| (n + 12 - root) % 12).collect();
        steps.sort_unstable();
        KINDS.iter().find(|k| k.1 == steps).map(|k| k.0)
    };
    let roots = std::iter::once(bass).chain(notes.iter().copied().filter(|n| *n != bass));
    let (root, kind) = roots.filter_map(|root| Some((root, kind(root)?))).min_by_key(|(root, kind)| {
        let place = KINDS.iter().position(|k| k.0 == *kind).unwrap_or(0);
        if *root == bass { place } else { place + 8 }
    })?;
    let name = format!("{}{kind}", ROOTS[root as usize]);
    Some(if root == bass { name } else { format!("{name}/{}", ROOTS[bass as usize]) })
}

fn chord(text: &str) -> Option<(u8, &'static [u8])> {
    let (flat, rest) = text.strip_prefix('b').map_or((0, text), |rest| (1, rest));
    let degree = rest.chars().next()?.to_digit(10)? as usize;
    let root = [0, 2, 4, 5, 7, 9, 11].get(degree.checked_sub(1)?)? - flat;
    let kind = KINDS.iter().find(|k| k.0 == &rest[1..])?.1;
    Some((root, kind))
}

pub fn spelled(text: &str, root: u8) -> String {
    let name = |(degree, kind): (u8, &[u8])| {
        let kind = KINDS.iter().find(|k| k.1 == kind).map_or("", |k| k.0);
        format!("{}{kind}", ROOTS[(root + degree) as usize % 12])
    };
    let mut names: Vec<String> = text.split(' ').filter_map(chord).map(name).collect();
    if names.len() <= LONG {
        return names.join("  ");
    }
    let count = names.len();
    let mut seen = Vec::new();
    names.retain(|n| !seen.contains(n) && { seen.push(n.clone()); true });
    format!("{count} bars, {}", names.join("  "))
}

fn near(root: u8, kind: &[u8], middle: f32) -> Vec<u8> {
    let average = |keys: &[u8]| keys.iter().map(|k| *k as f32).sum::<f32>() / keys.len() as f32;
    let voicing = |turn: usize, octave: u8| -> Vec<u8> {
        let mut keys: Vec<u8> = kind.iter().enumerate().map(|(i, k)| octave * 12 + root + k + if i < turn { 12 } else { 0 }).collect();
        keys.sort_unstable();
        keys
    };
    let all = (3..7).flat_map(|octave| (0..kind.len()).map(move |turn| (turn, octave))).map(|(turn, octave)| voicing(turn, octave));
    all.min_by(|a, b| (average(a) - middle).abs().total_cmp(&(average(b) - middle).abs())).unwrap_or_default()
}

pub fn progression(text: &str, root: u8, start: Tick, each: Tick) -> Vec<Note> {
    let mut notes = Vec::new();
    let mut middle = 64.0;
    for (i, (degree, kind)) in text.split(' ').filter_map(chord).enumerate() {
        let keys = near((root + degree) % 12, kind, middle);
        middle = (middle + keys.iter().map(|k| *k as f32).sum::<f32>() / keys.len().max(1) as f32) / 2.0;
        notes.extend(keys.into_iter().map(|key| Note::new(start + i as Tick * each, each, key)));
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_are_named() {
        let cases: [(&[u8], &str); 12] = [
            (&[60, 64, 67], "C"),
            (&[57, 60, 64], "Am"),
            (&[52, 60, 67], "C/E"),
            (&[62, 65, 69, 72], "Dm7"),
            (&[55, 59, 62, 65], "G7"),
            (&[60, 64, 67, 69], "C6"),
            (&[57, 60, 64, 67], "Am7"),
            (&[60, 65, 67], "Csus4"),
            (&[61, 68], "C#5"),
            (&[48, 60, 64, 67, 76], "C"),
            (&[59, 62, 65], "Bdim"),
            (&[53, 57, 60, 64], "Fmaj7"),
        ];
        for (keys, name) in cases {
            assert_eq!(chord_name(keys).as_deref(), Some(name), "{keys:?}");
        }
        assert_eq!(chord_name(&[60]), None);
        assert_eq!(chord_name(&[60, 61, 62]), None);
        assert_eq!(chord_name(&[]), None);
    }

    #[test]
    fn progressions_are_written_with_small_steps() {
        for (_, list) in PROGRESSIONS {
            for text in list {
                assert!(text.split(' ').all(|c| chord(c).is_some()), "{text}");
                let notes = progression(text, 9, 960, 3840);
                let count = text.split(' ').count() as Tick;
                assert_eq!(notes.iter().map(Note::end).max(), Some(960 + count * 3840), "{text}");
                assert!(notes.iter().all(|n| (45..85).contains(&n.key)), "{text}: {:?}", notes.iter().map(|n| n.key).collect::<Vec<_>>());
            }
        }
        assert_eq!(spelled("1 5 6m 4", 0), "C  G  Am  F");
        assert_eq!(spelled("1m b6 b3 b7", 9), "Am  F  C  G");
        assert_eq!(spelled(PROGRESSIONS[2].1[0], 0), "12 bars, C7  F7  G7");
        let names: Vec<_> = (0..4)
            .map(|i| {
                let notes = progression("1 5 6m 4", 0, 0, 3840);
                let keys: Vec<u8> = notes.iter().filter(|n| n.start == i * 3840).map(|n| n.key).collect();
                chord_name(&keys).unwrap().split('/').next().unwrap().to_string()
            })
            .collect();
        assert_eq!(names, ["C", "G", "Am", "F"]);
    }
}
