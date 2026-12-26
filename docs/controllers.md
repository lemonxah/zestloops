# Controller scripts

A controller script connects a MIDI controller to ZestStepper in both directions. It reads the messages of the controller, changes the project, and sends messages back for lights, motor faders and displays. For knobs that only turn a parameter, "Link to a MIDI control" in the menu of a parameter is enough.

The language is [Rhai](https://rhai.rs/book/).

## Use

1. Open MIDI controls in the main menu and choose a controller script.
2. Choose the controller, or connect the ports `control_in` and `control_out` with a patchbay. If a controller has several ports, use the one named MIDI, not the one named DAW.

The script starts again each time the controller is connected.

Own scripts are `.rhai` files in `~/.local/share/zeststepper/controllers`. The button beside the list reads the script again after a change. The dialog shows the last text written with `print`, or the mistake that stopped the script.

## Supplied scripts

| Script | For | Messages |
| --- | --- | --- |
| Eight faders | Korg nanoKONTROL2 | Control changes 0 to 7 set the volume and 16 to 23 the pan of eight mixer tracks. 32 to 39 solo, 48 to 55 mute and 64 to 71 choose a track. 41 plays, 42 stops, 45 arms recording. 43 and 58 go to the previous eight tracks, 44 and 59 to the next. The buttons are lit to match. The script switches the controller to its native mode and back when it stops |
| Step grid | Novation Launchpad X, Mini MK3 and Pro MK3 | An 8 by 8 grid that sends the notes 11 to 88, with the row in the first digit. A row is a channel and a column is a step. The ninth column plays and stops. Control changes 91 and 92, or 80 and 70, scroll through the channels, 93 and 94 through the steps. The script switches the controller to its Programmer mode, and to its Live mode when it stops |

Both follow the MIDI manuals of the makers. They were tested with a program that behaves as the manuals say, not with a controller. Copy one from [crates/app/controllers](../crates/app/controllers) and change the numbers for another controller.

## Functions a script can have

| Function | Called |
| --- | --- |
| `start()` | Once, when the script is chosen or ZestStepper starts |
| `midi(status, a, b)` | For each message of up to three bytes |
| `sysex(bytes)` | For each longer message, with a list of its bytes |
| `refresh()` | Many times per second, for lights and displays |
| `stop()` | Before another script is chosen or ZestStepper closes |

Values are kept from one call to the next in `this`, for example `this.bank = 0`. Constants are read inside functions as `global::NAME`.

## Reading

| Function | Result |
| --- | --- |
| `is_playing()`, `is_recording()`, `is_song()` | `true` or `false` |
| `beat()`, `step()` | Position. The step counts from 0 inside the pattern and is -1 while nothing plays |
| `tracks()`, `channels()`, `patterns()` | How many there are |
| `steps()` | Number of steps of the chosen pattern |
| `track()`, `channel()`, `pattern()` | Number of the chosen one |
| `track_name(n)`, `channel_name(n)` | Name |
| `level(n)` | Level of a mixer track, 0.0 to 1.0 |
| `is_step(channel, step)` | Whether the chosen pattern has a note on that step |
| `get(what)` | A value from 0.0 to 1.0: `"tempo"`, `"swing"`, `"master"`, or one of the chosen track, channel and device: `"track_volume"`, `"track_pan"`, `"channel_volume"`, `"channel_pan"`, `"knob_1"` to `"knob_8"` |
| `get_track(n, what)`, `get_channel(n, what)` | A value from 0.0 to 1.0: `"volume"`, `"pan"`, `"mute"`, `"solo"` |

Numbers start at 0. Mixer track 0 is the master.

## Changing

| Function | Effect |
| --- | --- |
| `send(status, a, b)`, `send([...])` | Sends a message to the controller. The list can have up to 60 bytes |
| `run(command)` | Runs a command. `zeststepper do list` lists them |
| `set(what, value)`, `set_track(n, what, value)`, `set_channel(n, what, value)` | The counterparts of `get`, with values from 0.0 to 1.0, `true` or `false` |
| `set_step(channel, step, on)` | Sets or clears a step in the chosen pattern |
| `select_track(n)`, `select_channel(n)`, `select_pattern(n)` | Chooses one |
| `print(value)` | Writes into the dialog |

Changes are carried out in order after the function has returned.

## Limits

- Scripts cannot read or write files, and cannot load other scripts.
- A script that makes a mistake or works too long in one call is stopped until it is chosen or read again.
- One script runs at a time.
