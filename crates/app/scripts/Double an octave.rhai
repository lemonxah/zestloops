let octaves = ask("Octaves", -1, -3, 3);
let loudness = ask("Velocity", 0.8, 0.1, 1.0);
let all = notes;
for n in notes {
    let copy = n.copy();
    copy.key += octaves * 12;
    copy.velocity *= loudness;
    all.push(copy);
}
notes = all;
