# Note scripts

A script changes the notes of one channel in the current pattern. Choose Scripts in the tools menu of the Notes page to open the window. The language is [Rhai](https://rhai.rs/book/).

Scripts work on the selected notes, or on all notes of the channel when none are selected. Run starts from the same notes each time until something else changes them, so a script can be tried with several settings. Undo takes the result back.

Own scripts are saved as `.rhai` files in `~/.local/share/zeststepper/scripts`.

## Example

```rhai
let amount = ask("Amount", 0.5, 0.0, 1.0);
for n in notes {
    if n.start % beat != 0 {
        n.velocity *= 1.0 - amount;
    }
}
```

## Values

| Name | Contents |
| --- | --- |
| `notes` | The list of notes. Notes can be added to and removed from it |
| `step`, `beat`, `quarter`, `bar` | Lengths in ticks. A quarter note has 960. `step` is the current snap |
| `length` | Length of the pattern in ticks |
| `root` | Root of the scale, 0 for C to 11 for B |
| `bpm` | Tempo of the song |

## Notes

| Property | Range |
| --- | --- |
| `start`, `length` | Ticks |
| `end` | Ticks, can only be read |
| `key` | 0 to 127, 60 is C4 |
| `velocity` | 0.02 to 1.0 |
| `pan` | -1.0 to 1.0 |
| `fine` | -100 to 100 cents |
| `chance` | 0.0 to 1.0 |
| `release`, `cutoff`, `resonance` | -1.0 to 1.0. 0.0 leaves the setting of the instrument |
| `x`, `y` | -1.0 to 1.0, the free controls |
| `slide`, `mute` | `true` or `false` |

Values outside a range are moved to its nearest end.

## Functions

| Function | Result |
| --- | --- |
| `note(key, start, length)` | A new note |
| `n.copy()` | A copy of a note |
| `in_scale(key)` | Whether the key is in the chosen scale |
| `to_scale(key)` | The nearest key in the scale |
| `degree(key)` | Number of the key in the scale, counted from the lowest key |
| `scale_key(degree)` | The key with that number |
| `random()` | A number from 0.0 to 1.0 |
| `random(low, high)` | A number between two whole or two real numbers |
| `ask(name, value, low, high)` | A knob in the script window. Returns its value |
| `ask(name, true)` | A tick box in the script window |
| `print(value)` | Writes into the script window |

`random` gives other numbers each time Run is pressed.

## Limits

- Scripts cannot read or write files, and cannot load other scripts.
- A script is stopped after 3 seconds and then changes nothing.
- A script can have 16 knobs and tick boxes, and 20 000 notes.
- A script with a mistake changes nothing. The message names the line.
