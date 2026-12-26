let hits = ask("Hits", 5, 1, 32);
let turn = ask("Turn", 0, 0, 31);
let key = ask("Key", 60, 0, 127);
let steps = length / step;
notes = [];
for i in 0..steps {
    if (i + turn) * hits % steps < hits {
        notes.push(note(key, i * step, step));
    }
}
