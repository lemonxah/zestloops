let amount = ask("Notes to remove", 0.3, 0.0, 1.0);
let keep = ask("Keep the beats", true);
notes = notes.filter(|n| keep && n.start % beat == 0 || random() >= amount);
