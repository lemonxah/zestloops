let density = ask("Density", 0.6, 0.05, 1.0);
let low = degree(ask("Lowest key", 60, 24, 96));
let high = degree(ask("Highest key", 79, 24, 108));
let leap = ask("Largest jump", 3, 1, 7);
let at = random(low, max(low, high));
notes = [];
for i in 0..length / step {
    if random() >= density {
        continue;
    }
    at = min(max(low, high), max(low, at + random(-leap, leap)));
    let next = note(scale_key(at), i * step, step);
    next.velocity = random(0.6, 0.95);
    notes.push(next);
}
