const OFF = 0;
const FAINT = 1;
const ON = 21;
const HEAD = 3;
const GRIDS = [12, 13, 14];

fn start() {
    this.top = 0;
    this.page = 0;
    this.lights = #{};
    programmed(true);
}

fn programmed(on) {
    for grid in global::GRIDS {
        send([0xF0, 0x00, 0x20, 0x29, 0x02, grid, 0x0E, if on { 1 } else { 0 }, 0xF7]);
    }
}

fn show(key, colour) {
    let name = key.to_string();
    if this.lights[name] != colour {
        this.lights[name] = colour;
        send(0x90, key, colour);
    }
}

fn midi(status, a, b) {
    if b == 0 { return; }
    let kind = status & 0xF0;
    if (kind == 0xB0 || kind == 0x90) && a % 10 == 9 && a < 90 {
        run("play");
        return;
    }
    if kind == 0xB0 {
        switch a {
            91 | 80 => this.top = max(this.top - 1, 0),
            92 | 70 => this.top = min(this.top + 1, max(channels() - 8, 0)),
            93 => this.page = max(this.page - 1, 0),
            94 => this.page = min(this.page + 1, (steps() - 1) / 8),
        }
        return;
    }
    let row = 8 - a / 10;
    let column = a % 10 - 1;
    if kind != 0x90 || row < 0 || row > 7 || column < 0 || column > 7 { return; }
    let channel = this.top + row;
    let at = this.page * 8 + column;
    set_step(channel, at, !is_step(channel, at));
}

fn refresh() {
    let now = step();
    for row in 0..8 {
        for column in 0..8 {
            let at = this.page * 8 + column;
            let colour = global::OFF;
            if at == now {
                colour = global::HEAD;
            } else if is_step(this.top + row, at) {
                colour = global::ON;
            } else if this.top + row < channels() && at % 4 == 0 {
                colour = global::FAINT;
            }
            this.show((8 - row) * 10 + column + 1, colour);
        }
        this.show((8 - row) * 10 + 9, if is_playing() { global::ON } else { global::FAINT });
    }
}

fn stop() {
    for row in 1..9 {
        for column in 1..10 { send(0x90, row * 10 + column, 0); }
    }
    programmed(false);
}
