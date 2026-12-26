#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preset {
    pub name: &'static str,
    pub values: &'static [(&'static str, f32)],
}

const fn preset(name: &'static str, values: &'static [(&'static str, f32)]) -> Preset {
    Preset { name, values }
}

const SYNTH: &[Preset] = &[
    preset("Init", &[]),
    preset(
        "Round bass",
        &[("wave_a", 0.0), ("wave_b", 1.0), ("octave_b", -1.0), ("mix", 40.0), ("sub", 45.0), ("cutoff", 420.0), ("resonance", 18.0), ("filter_env", 30.0), ("f_decay", 260.0), ("f_sustain", 10.0), ("decay", 700.0), ("sustain", 65.0), ("release", 90.0), ("mono", 1.0), ("volume", -7.0)],
    ),
    preset(
        "Sub bass",
        &[("wave_a", 3.0), ("wave_b", 2.0), ("mix", 15.0), ("sub", 30.0), ("cutoff", 900.0), ("resonance", 0.0), ("filter_env", 0.0), ("sustain", 100.0), ("release", 60.0), ("mono", 1.0), ("volume", -5.0)],
    ),
    preset(
        "Acid line",
        &[("wave_a", 0.0), ("mix", 0.0), ("cutoff", 380.0), ("resonance", 78.0), ("filter_env", 62.0), ("f_attack", 0.0), ("f_decay", 220.0), ("f_sustain", 0.0), ("decay", 400.0), ("sustain", 60.0), ("release", 40.0), ("mono", 1.0), ("glide", 60.0), ("volume", -10.0)],
    ),
    preset(
        "Growl bass",
        &[("wave_a", 0.0), ("wave_b", 1.0), ("octave_b", -1.0), ("tune_b", 0.12), ("mix", 50.0), ("unison", 3.0), ("detune", 18.0), ("spread", 30.0), ("cutoff", 620.0), ("resonance", 45.0), ("filter_env", 20.0), ("lfo_rate", 5.0), ("lfo_filter", 45.0), ("mono", 1.0), ("release", 80.0), ("volume", -10.0)],
    ),
    preset(
        "Pluck",
        &[("wave_a", 0.0), ("wave_b", 2.0), ("mix", 40.0), ("cutoff", 700.0), ("resonance", 22.0), ("filter_env", 55.0), ("f_attack", 0.0), ("f_decay", 180.0), ("f_sustain", 0.0), ("attack", 1.0), ("decay", 380.0), ("sustain", 0.0), ("release", 260.0)],
    ),
    preset(
        "Bell",
        &[("wave_a", 3.0), ("wave_b", 3.0), ("octave_b", 2.0), ("tune_b", 7.02), ("mix", 28.0), ("cutoff", 12_000.0), ("resonance", 0.0), ("filter_env", 0.0), ("attack", 1.0), ("decay", 2200.0), ("sustain", 0.0), ("release", 1500.0)],
    ),
    preset(
        "Wide saws",
        &[("wave_a", 0.0), ("wave_b", 0.0), ("tune_b", 0.1), ("mix", 50.0), ("unison", 7.0), ("detune", 38.0), ("spread", 100.0), ("cutoff", 9000.0), ("resonance", 5.0), ("filter_env", 10.0), ("attack", 6.0), ("sustain", 90.0), ("release", 320.0), ("volume", -13.0)],
    ),
    preset(
        "Lead",
        &[("wave_a", 1.0), ("wave_b", 0.0), ("octave_b", 0.0), ("tune_b", 0.09), ("mix", 45.0), ("width", 38.0), ("cutoff", 4200.0), ("resonance", 18.0), ("filter_env", 18.0), ("sustain", 90.0), ("release", 160.0), ("lfo_rate", 5.5), ("lfo_pitch", 4.0), ("mono", 1.0), ("glide", 45.0)],
    ),
    preset(
        "Warm pad",
        &[("wave_a", 0.0), ("wave_b", 2.0), ("octave_b", -1.0), ("mix", 45.0), ("unison", 5.0), ("detune", 24.0), ("spread", 90.0), ("cutoff", 1100.0), ("resonance", 8.0), ("filter_env", 25.0), ("f_attack", 1400.0), ("f_decay", 2500.0), ("f_sustain", 45.0), ("attack", 700.0), ("decay", 2000.0), ("sustain", 85.0), ("release", 1800.0), ("lfo_rate", 0.3), ("lfo_filter", 14.0), ("volume", -11.0)],
    ),
    preset(
        "Glass pad",
        &[("wave_a", 2.0), ("wave_b", 3.0), ("octave_b", 1.0), ("tune_b", 0.05), ("mix", 50.0), ("unison", 4.0), ("detune", 14.0), ("spread", 100.0), ("cutoff", 5200.0), ("resonance", 10.0), ("filter_env", 0.0), ("attack", 420.0), ("sustain", 80.0), ("release", 2400.0), ("lfo_rate", 0.2), ("lfo_filter", 10.0)],
    ),
    preset(
        "Organ",
        &[("wave_a", 3.0), ("wave_b", 3.0), ("octave_b", 1.0), ("tune_b", 0.0), ("mix", 45.0), ("sub", 40.0), ("cutoff", 6500.0), ("resonance", 0.0), ("filter_env", 0.0), ("attack", 2.0), ("sustain", 100.0), ("release", 40.0), ("lfo_rate", 6.2), ("lfo_pitch", 2.0)],
    ),
    preset(
        "Brass",
        &[("wave_a", 0.0), ("wave_b", 0.0), ("tune_b", 0.07), ("mix", 50.0), ("unison", 2.0), ("detune", 12.0), ("cutoff", 900.0), ("resonance", 12.0), ("filter_env", 42.0), ("f_attack", 60.0), ("f_decay", 500.0), ("f_sustain", 60.0), ("attack", 25.0), ("sustain", 85.0), ("release", 180.0)],
    ),
    preset(
        "Noise rise",
        &[("mix", 0.0), ("noise", 100.0), ("filter", 1.0), ("cutoff", 500.0), ("resonance", 35.0), ("filter_env", 90.0), ("f_attack", 4000.0), ("f_sustain", 100.0), ("attack", 2500.0), ("sustain", 100.0), ("release", 500.0), ("volume", -14.0)],
    ),
];

const DRUM: &[Preset] = &[
    preset("Kick", &[]),
    preset("Long kick", &[("tune", -5.0), ("decay", 82.0), ("tone", 30.0), ("snap", 40.0), ("drive", 30.0)]),
    preset("Tight kick", &[("tune", 2.0), ("decay", 28.0), ("tone", 60.0), ("snap", 75.0)]),
    preset("Hard kick", &[("tune", 0.0), ("decay", 50.0), ("tone", 70.0), ("snap", 80.0), ("drive", 80.0)]),
    preset("Snare", &[("type", 1.0)]),
    preset("Low snare", &[("type", 1.0), ("tune", -4.0), ("decay", 62.0), ("tone", 40.0)]),
    preset("Crack snare", &[("type", 1.0), ("tune", 4.0), ("decay", 32.0), ("snap", 85.0), ("drive", 40.0)]),
    preset("Clap", &[("type", 2.0)]),
    preset("Closed hat", &[("type", 3.0), ("decay", 22.0)]),
    preset("Open hat", &[("type", 3.0), ("decay", 78.0)]),
    preset("Low tom", &[("type", 4.0), ("tune", -7.0), ("decay", 60.0)]),
    preset("High tom", &[("type", 4.0), ("tune", 5.0), ("decay", 45.0)]),
    preset("Rim", &[("type", 5.0)]),
    preset("Cowbell", &[("type", 6.0)]),
    preset("Cymbal", &[("type", 7.0), ("decay", 80.0)]),
];

const EQ: &[Preset] = &[
    preset("Flat", &[]),
    preset("Clear the lows", &[("low_cut", 1.0), ("low_cut_hz", 120.0)]),
    preset("Vocal", &[("low_cut", 1.0), ("low_cut_hz", 90.0), ("mid_a_gain", -3.0), ("mid_a_hz", 320.0), ("mid_b_gain", 3.0), ("mid_b_hz", 3500.0), ("high_gain", 2.5), ("high_hz", 10_000.0)]),
    preset("Kick", &[("low_gain", 3.0), ("low_hz", 65.0), ("mid_a_gain", -5.0), ("mid_a_hz", 380.0), ("mid_b_gain", 3.0), ("mid_b_hz", 3800.0)]),
    preset("Telephone", &[("low_cut", 1.0), ("low_cut_hz", 400.0), ("mid_b_gain", 6.0), ("mid_b_hz", 1500.0), ("high_cut", 1.0), ("high_cut_hz", 3200.0)]),
];

const COMPRESSOR: &[Preset] = &[
    preset("Init", &[]),
    preset("Glue", &[("threshold", -16.0), ("ratio", 2.0), ("knee", 10.0), ("attack", 30.0), ("release", 180.0), ("makeup", 2.0)]),
    preset("Punch", &[("threshold", -20.0), ("ratio", 5.0), ("knee", 3.0), ("attack", 28.0), ("release", 90.0), ("makeup", 5.0)]),
    preset("Vocal", &[("threshold", -24.0), ("ratio", 3.5), ("knee", 8.0), ("attack", 6.0), ("release", 110.0), ("makeup", 6.0)]),
    preset("Pump from a key", &[("threshold", -32.0), ("ratio", 12.0), ("knee", 2.0), ("attack", 1.0), ("release", 190.0)]),
];

const DELAY: &[Preset] = &[
    preset("Init", &[]),
    preset("Slap", &[("sync", 0.0), ("time", 95.0), ("feedback", 8.0), ("mix", 28.0)]),
    preset("Quarter echo", &[("sync", 9.0), ("feedback", 45.0), ("low_cut", 250.0), ("high_cut", 4500.0)]),
    preset("Ping-pong", &[("sync", 6.0), ("feedback", 48.0), ("pingpong", 1.0), ("mix", 32.0)]),
    preset("Dub", &[("sync", 8.0), ("feedback", 78.0), ("low_cut", 400.0), ("high_cut", 2200.0), ("mix", 38.0)]),
];

const REVERB: &[Preset] = &[
    preset("Init", &[]),
    preset("Small room", &[("size", 20.0), ("decay", 0.5), ("predelay", 2.0), ("mix", 18.0)]),
    preset("Plate", &[("size", 45.0), ("decay", 1.6), ("damping", 9500.0), ("predelay", 8.0), ("low_cut", 260.0)]),
    preset("Hall", &[("size", 80.0), ("decay", 3.4), ("damping", 5000.0), ("predelay", 28.0), ("mix", 28.0)]),
    preset("Endless", &[("size", 100.0), ("decay", 14.0), ("damping", 3800.0), ("predelay", 40.0), ("low_cut", 300.0), ("mix", 45.0)]),
];

const DISTORTION: &[Preset] = &[
    preset("Init", &[]),
    preset("Warm", &[("type", 2.0), ("drive", 8.0), ("tone", 7000.0), ("output", -4.0)]),
    preset("Crunch", &[("type", 1.0), ("drive", 22.0), ("tone", 6000.0), ("output", -12.0)]),
    preset("Fold", &[("type", 3.0), ("drive", 18.0), ("tone", 9000.0), ("output", -11.0)]),
];

const CHORUS: &[Preset] = &[
    preset("Init", &[]),
    preset("Wide", &[("rate", 0.35), ("depth", 55.0), ("voices", 4.0), ("mix", 50.0)]),
    preset("Flanger", &[("rate", 0.18), ("depth", 70.0), ("delay", 2.0), ("feedback", 70.0), ("voices", 1.0), ("mix", 50.0)]),
    preset("Vibrato", &[("rate", 5.0), ("depth", 22.0), ("delay", 5.0), ("voices", 1.0), ("mix", 100.0)]),
];

const FLANGER: &[Preset] = &[
    preset("Slow sweep", &[]),
    preset("Jet", &[("rate", 0.07), ("depth", 5.0), ("feedback", 85.0), ("spread", 30.0)]),
    preset("Tape", &[("rate", 0.1), ("delay", 0.0), ("depth", 3.0), ("feedback", 0.0), ("through", 1.0), ("spread", 0.0)]),
    preset("Hollow", &[("rate", 0.25), ("delay", 0.4), ("depth", 1.6), ("feedback", -75.0), ("spread", 120.0)]),
    preset("Metal", &[("rate", 0.02), ("delay", 3.0), ("depth", 0.4), ("feedback", 94.0)]),
];

const FM: &[Preset] = &[
    preset("Electric piano", &[]),
    preset(
        "Bell",
        &[("way", 3.0), ("a_ratio", 1.0), ("a_decay", 5000.0), ("a_sustain", 0.0), ("a_release", 3000.0), ("b_ratio", 3.5), ("b_level", 55.0), ("b_decay", 3500.0), ("b_release", 2500.0), ("c_ratio", 2.76), ("c_level", 45.0), ("c_decay", 3000.0), ("c_sustain", 0.0), ("c_release", 2000.0), ("d_ratio", 7.1), ("d_level", 35.0), ("d_decay", 1200.0), ("d_sustain", 0.0)],
    ),
    preset(
        "Solid bass",
        &[("way", 0.0), ("a_sustain", 70.0), ("a_decay", 900.0), ("a_release", 80.0), ("b_ratio", 1.0), ("b_level", 55.0), ("b_decay", 350.0), ("b_sustain", 25.0), ("b_release", 80.0), ("c_ratio", 2.0), ("c_level", 30.0), ("c_decay", 160.0), ("c_sustain", 0.0), ("d_ratio", 1.0), ("d_level", 20.0), ("d_decay", 90.0), ("d_sustain", 0.0), ("volume", -4.0)],
    ),
    preset(
        "Metal bass",
        &[("way", 1.0), ("feedback", 55.0), ("a_sustain", 80.0), ("a_release", 90.0), ("b_ratio", 0.5), ("b_level", 70.0), ("b_decay", 600.0), ("b_sustain", 40.0), ("c_ratio", 3.0), ("c_level", 45.0), ("c_decay", 220.0), ("c_sustain", 10.0), ("d_ratio", 1.0), ("d_level", 45.0), ("d_decay", 500.0), ("d_sustain", 30.0), ("volume", -6.0)],
    ),
    preset(
        "Brass",
        &[("way", 1.0), ("feedback", 45.0), ("a_attack", 40.0), ("a_sustain", 90.0), ("a_release", 160.0), ("b_ratio", 1.0), ("b_level", 60.0), ("b_attack", 70.0), ("b_decay", 900.0), ("b_sustain", 75.0), ("c_ratio", 1.0), ("c_level", 25.0), ("c_attack", 60.0), ("c_sustain", 60.0), ("d_ratio", 1.0), ("d_level", 30.0), ("d_attack", 90.0), ("d_sustain", 70.0)],
    ),
    preset(
        "Organ",
        &[("way", 7.0), ("touch", 0.0), ("a_ratio", 0.5), ("a_level", 80.0), ("a_sustain", 100.0), ("a_release", 60.0), ("b_ratio", 1.0), ("b_level", 90.0), ("b_sustain", 100.0), ("b_release", 60.0), ("c_ratio", 1.5), ("c_level", 60.0), ("c_sustain", 100.0), ("c_release", 60.0), ("d_ratio", 4.0), ("d_level", 45.0), ("d_sustain", 100.0), ("d_release", 60.0), ("lfo_rate", 6.4), ("lfo_pitch", 6.0), ("volume", -8.0)],
    ),
    preset(
        "Mallet",
        &[("way", 3.0), ("a_decay", 700.0), ("a_sustain", 0.0), ("a_release", 400.0), ("b_ratio", 4.0), ("b_level", 38.0), ("b_attack", 0.0), ("b_decay", 90.0), ("b_release", 80.0), ("c_ratio", 3.94), ("c_level", 32.0), ("c_decay", 160.0), ("c_sustain", 0.0), ("c_release", 120.0), ("d_ratio", 10.0), ("d_level", 25.0), ("d_decay", 30.0), ("d_sustain", 0.0)],
    ),
    preset(
        "Soft pad",
        &[("way", 3.0), ("a_attack", 900.0), ("a_sustain", 90.0), ("a_release", 2200.0), ("b_ratio", 2.0), ("b_level", 32.0), ("b_attack", 1600.0), ("b_decay", 6000.0), ("b_sustain", 60.0), ("b_release", 2000.0), ("c_ratio", 1.005), ("c_level", 85.0), ("c_attack", 1100.0), ("c_sustain", 90.0), ("c_release", 2400.0), ("d_ratio", 1.0), ("d_level", 30.0), ("d_attack", 2200.0), ("d_sustain", 70.0), ("d_release", 2000.0)],
    ),
    preset(
        "Harsh lead",
        &[("way", 0.0), ("feedback", 80.0), ("a_sustain", 100.0), ("a_release", 120.0), ("b_ratio", 2.0), ("b_level", 50.0), ("b_sustain", 60.0), ("c_ratio", 1.0), ("c_level", 45.0), ("c_sustain", 60.0), ("d_ratio", 3.0), ("d_level", 40.0), ("d_sustain", 60.0), ("lfo_rate", 5.6), ("lfo_pitch", 9.0), ("volume", -11.0)],
    ),
];

const MULTIBAND: &[Preset] = &[
    preset("Init", &[]),
    preset("Glue", &[("attack", 25.0), ("release", 200.0), ("low_ratio", 2.0), ("mid_ratio", 1.8), ("high_ratio", 1.8), ("low_gain", 1.5), ("mid_gain", 1.0), ("high_gain", 1.5)]),
    preset("Loud", &[("attack", 6.0), ("release", 90.0), ("low_threshold", -30.0), ("low_ratio", 5.0), ("low_gain", 9.0), ("mid_threshold", -32.0), ("mid_ratio", 5.0), ("mid_gain", 9.0), ("high_threshold", -36.0), ("high_ratio", 5.0), ("high_gain", 11.0)]),
    preset("Tame the top", &[("attack", 1.0), ("release", 60.0), ("high_split", 5000.0), ("low_ratio", 1.0), ("mid_ratio", 1.0), ("high_threshold", -30.0), ("high_ratio", 6.0)]),
];

const STEPS: &[Preset] = &[
    preset("Every other", &[]),
    preset(
        "Off beat",
        &[("s1", 0.0), ("s2", 0.0), ("s3", 100.0), ("s4", 100.0), ("s5", 0.0), ("s7", 100.0), ("s8", 100.0), ("s9", 0.0), ("s11", 100.0), ("s12", 100.0), ("s13", 0.0), ("s15", 100.0), ("s16", 100.0)],
    ),
    preset(
        "Three three two",
        &[("s2", 0.0), ("s3", 0.0), ("s4", 100.0), ("s5", 0.0), ("s7", 100.0), ("s8", 0.0), ("s9", 100.0), ("s10", 0.0), ("s11", 0.0), ("s12", 100.0), ("s13", 0.0), ("s15", 100.0)],
    ),
    preset(
        "Duck",
        &[("length", 0.0), ("count", 8.0), ("smooth", 25.0), ("s1", 5.0), ("s2", 25.0), ("s3", 50.0), ("s4", 75.0), ("s5", 90.0), ("s6", 100.0), ("s7", 100.0), ("s8", 100.0)],
    ),
];

const TREMOLO: &[Preset] = &[
    preset("Init", &[]),
    preset("Auto-pan", &[("sync", 11.0), ("depth", 80.0), ("offset", 180.0)]),
    preset("Chopper", &[("sync", 3.0), ("depth", 100.0), ("shape", 100.0)]),
];

const PITCH: &[Preset] = &[
    preset("Fifth up", &[]),
    preset("Octave down", &[("semitones", -12.0), ("window", 80.0)]),
    preset("Doubler", &[("semitones", 0.0), ("fine", 9.0), ("window", 40.0)]),
    preset("Rising echo", &[("semitones", 12.0), ("window", 150.0), ("feedback", 65.0), ("mix", 40.0)]),
];

const TRANSIENT: &[Preset] = &[
    preset("Init", &[]),
    preset("More hit", &[("attack", 60.0), ("output", -3.0)]),
    preset("Shorter", &[("sustain", -60.0)]),
    preset("Longer", &[("sustain", 55.0), ("output", -2.0)]),
];

const WAVETABLE: &[Preset] = &[
    preset("Init", &[]),
    preset("Moving pad", &[("table", 2.0), ("position", 20.0), ("lfo_position", 35.0), ("unison", 5.0), ("detune", 30.0), ("spread", 90.0), ("cutoff", 4500.0), ("attack", 700.0), ("release", 1600.0), ("volume", -9.0)]),
    preset("Talking bass", &[("table", 3.0), ("position", 10.0), ("env_position", 60.0), ("octave", -1.0), ("sub", 40.0), ("cutoff", 2400.0), ("resonance", 25.0), ("m_decay", 350.0), ("sustain", 70.0), ("release", 90.0), ("volume", -6.0)]),
    preset("Sync lead", &[("table", 4.0), ("position", 15.0), ("env_position", 70.0), ("m_decay", 900.0), ("unison", 3.0), ("detune", 15.0), ("cutoff", 12000.0), ("release", 200.0), ("volume", -8.0)]),
    preset("Glass bell", &[("table", 6.0), ("position", 40.0), ("lfo_position", 10.0), ("cutoff", 16000.0), ("attack", 0.0), ("decay", 2600.0), ("sustain", 0.0), ("release", 1800.0), ("volume", -6.0)]),
    preset("Folded growl", &[("table", 5.0), ("position", 30.0), ("lfo_position", 60.0), ("octave", -1.0), ("sub", 30.0), ("cutoff", 1800.0), ("resonance", 40.0), ("lfo_filter", 40.0), ("release", 90.0), ("volume", -8.0)]),
    preset("Pulse pluck", &[("table", 1.0), ("position", 60.0), ("env_position", -40.0), ("cutoff", 1500.0), ("env_filter", 60.0), ("m_decay", 220.0), ("decay", 400.0), ("sustain", 0.0), ("release", 200.0), ("volume", -5.0)]),
];

const GRAIN: &[Preset] = &[
    preset("Init", &[]),
    preset("Frozen pad", &[("speed", 0.0), ("position", 30.0), ("size", 220.0), ("overlap", 6.0), ("spray", 35.0), ("spread", 90.0), ("attack", 900.0), ("release", 2000.0), ("volume", -4.0)]),
    preset("Cloud", &[("speed", 25.0), ("size", 120.0), ("overlap", 7.0), ("spray", 60.0), ("pitch_spray", 0.2), ("spread", 100.0), ("attack", 400.0), ("release", 1500.0), ("volume", -6.0)]),
    preset("Shattered", &[("speed", 100.0), ("size", 25.0), ("overlap", 1.5), ("spray", 45.0), ("reverse", 40.0), ("spread", 80.0), ("volume", 0.0)]),
    preset("Slow motion", &[("speed", 20.0), ("size", 90.0), ("overlap", 4.0), ("spray", 4.0), ("volume", 0.0)]),
    preset("Octave dust", &[("speed", 50.0), ("size", 60.0), ("overlap", 4.0), ("spray", 30.0), ("pitch_spray", 12.0), ("spread", 100.0), ("attack", 100.0), ("release", 900.0), ("volume", -6.0)]),
];

const PLUCK: &[Preset] = &[
    preset("Init", &[]),
    preset("Nylon guitar", &[("decay", 3.0), ("bright", 45.0), ("hard", 45.0), ("place", 25.0), ("body", 2.0), ("double", 2.0)]),
    preset("Steel guitar", &[("decay", 6.0), ("bright", 78.0), ("hard", 80.0), ("place", 14.0), ("body", 2.0), ("double", 5.0)]),
    preset("Harp", &[("decay", 7.0), ("bright", 55.0), ("hard", 50.0), ("place", 35.0), ("body", 1.0), ("double", 0.0), ("ring", 1.0)]),
    preset("Bass guitar", &[("decay", 5.0), ("bright", 40.0), ("hard", 55.0), ("place", 12.0), ("body", 0.0), ("double", 0.0), ("octave", -1.0), ("release", 80.0), ("volume", 3.0)]),
    preset("Dulcimer", &[("decay", 8.0), ("bright", 88.0), ("hard", 95.0), ("place", 10.0), ("body", 3.0), ("double", 12.0), ("ring", 1.0), ("volume", -4.0)]),
    preset("Muted", &[("decay", 0.35), ("bright", 30.0), ("hard", 60.0), ("place", 8.0), ("body", 1.0), ("double", 0.0), ("release", 40.0), ("volume", 3.0)]),
];

const ADDITIVE: &[Preset] = &[
    preset("Init", &[]),
    preset("Drawbar organ", &[("partials", 12.0), ("tilt", -3.0), ("ripple", 70.0), ("ripple_size", 3.0), ("damp", 0.0), ("attack", 2.0), ("sustain", 100.0), ("release", 40.0), ("volume", -12.0)]),
    preset("Hollow", &[("partials", 24.0), ("tilt", -5.0), ("even", -100.0), ("damp", 20.0), ("sustain", 70.0), ("volume", -8.0)]),
    preset("Bell", &[("partials", 20.0), ("tilt", -3.0), ("stretch", 45.0), ("damp", 55.0), ("attack", 0.0), ("decay", 5000.0), ("sustain", 0.0), ("release", 2500.0), ("volume", -8.0)]),
    preset("Choir", &[("partials", 40.0), ("tilt", -9.0), ("peak", 6.0), ("peak_gain", 16.0), ("shimmer", 35.0), ("spread", 80.0), ("attack", 400.0), ("sustain", 90.0), ("release", 900.0), ("volume", -12.0)]),
    preset("Glass", &[("partials", 32.0), ("tilt", -1.0), ("stretch", 12.0), ("peak", 14.0), ("peak_gain", 8.0), ("damp", 70.0), ("decay", 2200.0), ("sustain", 0.0), ("release", 1200.0), ("volume", -14.0)]),
];

const CONVOLVER: &[Preset] = &[
    preset("Init", &[]),
    preset("Small room", &[("space", 0.0), ("length", 80.0), ("mix", 20.0)]),
    preset("Concert hall", &[("space", 1.0), ("before", 22.0), ("low_cut", 160.0), ("mix", 28.0)]),
    preset("Church", &[("space", 2.0), ("before", 35.0), ("low_cut", 200.0), ("high_cut", 8000.0), ("mix", 35.0)]),
    preset("Vocal plate", &[("space", 3.0), ("before", 30.0), ("low_cut", 300.0), ("mix", 22.0)]),
    preset("Guitar spring", &[("space", 4.0), ("mix", 30.0)]),
    preset("Tunnel", &[("space", 5.0), ("mix", 45.0)]),
];

const TAPS: &[Preset] = &[
    preset("Init", &[]),
    preset("Ping-pong", &[("taps", 4.0), ("shape", 1.0), ("sides", 1.0), ("mix", 35.0)]),
    preset("Growing", &[("taps", 8.0), ("shape", 2.0), ("mix", 30.0)]),
    preset("Bouncing ball", &[("taps", 12.0), ("push", -60.0), ("shape", 1.0), ("mix", 40.0)]),
];

const VOCODER: &[Preset] = &[
    preset("Init", &[]),
    preset("Robot", &[("carrier", 1.0), ("chord", 0.0), ("key", 40.0), ("bands", 16.0), ("breath", 30.0)]),
    preset("Choir of saws", &[("carrier", 1.0), ("chord", 2.0), ("key", 45.0), ("bands", 24.0), ("breath", 20.0)]),
    preset("Whisper", &[("carrier", 3.0), ("bands", 20.0), ("breath", 0.0)]),
    preset("Other track", &[("carrier", 0.0), ("bands", 24.0), ("breath", 25.0)]),
];

const STUTTER: &[Preset] = &[
    preset("Init", &[]),
    preset("Eighths", &[("repeat", 6.0)]),
    preset("Fast roll", &[("repeat", 2.0), ("fade", 15.0)]),
    preset("Backwards", &[("repeat", 7.0), ("reverse", 1.0)]),
    preset("Tape stop", &[("stop", 1.0), ("stop_time", 900.0)]),
    preset("Half speed", &[("half", 1.0)]),
];

const SHIFTER: &[Preset] = &[
    preset("Init", &[]),
    preset("Slow phase", &[("shift", 0.0), ("fine", 0.4), ("mix", 50.0), ("opposite", 1.0)]),
    preset("Metal", &[("shift", 230.0), ("mix", 70.0)]),
    preset("Ring", &[("mode", 1.0), ("shift", 440.0), ("mix", 60.0)]),
    preset("Falling echo", &[("shift", -25.0), ("feedback", 70.0), ("mix", 40.0)]),
];

const AMP: &[Preset] = &[
    preset("Init", &[]),
    preset("Clean", &[("drive", 12.0), ("tight", 10.0), ("power", 15.0), ("cabinet", 1.0), ("level", 4.0)]),
    preset("Crunch", &[("drive", 45.0), ("tight", 30.0), ("middle", 3.0), ("power", 35.0), ("cabinet", 2.0)]),
    preset("High gain", &[("drive", 88.0), ("tight", 70.0), ("bass", 3.0), ("middle", -3.0), ("treble", 3.0), ("power", 45.0), ("cabinet", 2.0), ("level", -5.0)]),
    preset("Bass", &[("drive", 25.0), ("tight", 0.0), ("bass", 5.0), ("middle", 2.0), ("treble", -3.0), ("power", 30.0), ("cabinet", 3.0), ("level", 1.0)]),
];

const TUNER: &[Preset] = &[
    preset("Init", &[]),
    preset("Gentle", &[("speed", 150.0), ("amount", 70.0)]),
    preset("Hard", &[("speed", 0.0), ("amount", 100.0)]),
    preset("Octave down", &[("speed", 20.0), ("shift", -12.0)]),
];

pub fn presets(kind: &str) -> &'static [Preset] {
    match kind {
        "synth" => SYNTH,
        "drum" => DRUM,
        "eq" => EQ,
        "compressor" => COMPRESSOR,
        "delay" => DELAY,
        "reverb" => REVERB,
        "distortion" => DISTORTION,
        "chorus" => CHORUS,
        "flanger" => FLANGER,
        "fm" => FM,
        "multiband" => MULTIBAND,
        "steps" => STEPS,
        "tremolo" => TREMOLO,
        "pitch" => PITCH,
        "transient" => TRANSIENT,
        "wavetable" => WAVETABLE,
        "grain" => GRAIN,
        "pluck" => PLUCK,
        "additive" => ADDITIVE,
        "convolver" => CONVOLVER,
        "taps" => TAPS,
        "vocoder" => VOCODER,
        "stutter" => STUTTER,
        "shifter" => SHIFTER,
        "amp" => AMP,
        "tuner" => TUNER,
        _ => &[],
    }
}
