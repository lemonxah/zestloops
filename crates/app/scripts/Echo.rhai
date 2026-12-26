let times = ask("Repeats", 3, 1, 8);
let delay = ask("Steps between", 3, 1, 16);
let fade = ask("Fade", 0.6, 0.1, 1.0);
let all = [];
for n in notes {
    let loudness = n.velocity;
    all.push(n);
    for i in 1..=times {
        loudness *= fade;
        let again = n.copy();
        again.start += i * delay * step;
        again.velocity = loudness;
        if again.start < length {
            all.push(again);
        }
    }
}
notes = all;
