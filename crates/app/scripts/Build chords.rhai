let voices = ask("Notes in a chord", 3, 2, 6);
let apart = ask("Scale steps apart", 2, 1, 4);
let all = [];
for n in notes {
    let at = degree(n.key);
    for i in 0..voices {
        let voice = n.copy();
        voice.key = scale_key(at + i * apart);
        all.push(voice);
    }
}
notes = all;
