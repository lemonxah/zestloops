const FIRST_FADER = 0;
const FIRST_KNOB = 16;
const FIRST_SOLO = 32;
const FIRST_MUTE = 48;
const FIRST_CHOOSE = 64;
const PLAY = 41;
const STOP = 42;
const RECORD = 45;
const BACK = [43, 58];
const NEXT = [44, 59];
const NATIVE = [0xF0, 0x42, 0x40, 0x00, 0x01, 0x13, 0x00, 0x00, 0x00];

fn start() {
    this.bank = 0;
    this.lights = #{};
    send(global::NATIVE + [1, 0xF7]);
}

fn stop() {
    for number in this.lights.keys() {
        this.light(parse_int(number), false);
    }
    send(global::NATIVE + [0, 0xF7]);
}

fn light(number, on) {
    let name = number.to_string();
    if this.lights[name] != on {
        this.lights[name] = on;
        send(0xB0, number, if on { 127 } else { 0 });
        send(0xBF, number, if on { 127 } else { 0 });
    }
}

fn place(number, first) {
    if number >= first && number < first + 8 { this.bank * 8 + number - first } else { -1 }
}

fn midi(status, a, b) {
    if (status & 0xF0) != 0xB0 { return; }
    let fader = this.place(a, global::FIRST_FADER);
    let knob = this.place(a, global::FIRST_KNOB);
    if fader >= 0 { set_track(fader, "volume", b / 127.0); }
    if knob >= 0 { set_track(knob, "pan", b / 127.0); }
    if fader >= 0 || knob >= 0 || b == 0 { return; }

    let solo = this.place(a, global::FIRST_SOLO);
    let mute = this.place(a, global::FIRST_MUTE);
    let choose = this.place(a, global::FIRST_CHOOSE);
    if solo >= 0 { set_track(solo, "solo", get_track(solo, "solo") < 0.5); }
    if mute >= 0 { set_track(mute, "mute", get_track(mute, "mute") < 0.5); }
    if choose >= 0 && choose < tracks() { select_track(choose); }
    if a == global::PLAY { run("start"); }
    if a == global::STOP { run("stop"); }
    if a == global::RECORD { run("record"); }
    if a in global::BACK { this.bank = max(this.bank - 1, 0); }
    if a in global::NEXT { this.bank = min(this.bank + 1, (tracks() - 1) / 8); }
}

fn refresh() {
    this.light(global::PLAY, is_playing());
    this.light(global::RECORD, is_recording());
    for i in 0..8 {
        let at = this.bank * 8 + i;
        this.light(global::FIRST_SOLO + i, get_track(at, "solo") > 0.5);
        this.light(global::FIRST_MUTE + i, get_track(at, "mute") > 0.5);
        this.light(global::FIRST_CHOOSE + i, track() == at);
    }
}
