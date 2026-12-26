let amount = ask("Amount", 0.33, 0.0, 0.9);
for n in notes {
    if (n.start / step) % 2 == 1 {
        let late = step * amount;
        n.start += late;
        n.length = max(1, n.length - late.to_int());
    }
}
