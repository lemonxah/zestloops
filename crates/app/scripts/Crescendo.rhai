let from = ask("First velocity", 0.3, 0.0, 1.0);
let to = ask("Last velocity", 1.0, 0.0, 1.0);
let last = 1;
for n in notes {
    last = max(last, n.start);
}
for n in notes {
    n.velocity = from + (to - from) * n.start / last;
}
