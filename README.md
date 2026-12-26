# ZestLoops

<p align="center">
  <img src="images/zestloops-logo.svg" alt="ZestLoops" width="420">
</p>

ZestLoops is a pattern-based music production program for Linux, written in Rust with an iced interface. Songs are made from step patterns, notes, audio clips and automation, arranged on a timeline and mixed on mixer tracks with effects and plugins.

![Song tracks with pattern, audio and automation clips above the rack with its step buttons](images/screenshots/song.png)

| | |
| --- | --- |
| Notes<br>![Chords in the note editor with their velocities below](images/screenshots/notes.png) | Mixer<br>![Mixer tracks with levels, and the effects and routes of one track](images/screenshots/mixer.png) |
| Synth<br>![The controls of the Synth instrument](images/screenshots/synth.png) | Drum Pads<br>![Sixteen pads with their sounds and keys](images/screenshots/pads.png) |
| Equaliser<br>![An equaliser curve over the spectrum of the track](images/screenshots/equaliser.png) | Analysis<br>![Spectrum, oscilloscope, stereo picture and loudness](images/screenshots/analysis.png) |

## What it does

| Part | Contents |
| --- | --- |
| Rack | Channels with step buttons, volume, pan, mute, solo, swing, groups and cut groups. Patterns of up to 2048 steps, with a shorter repeat per channel if wanted. A graph for the properties of the steps. Random and evenly spaced fills. Arpeggiator, note echo, key range and transposition per channel. A channel can play other channels too |
| Notes | Drawing, selecting, cutting, chords, chord progressions, scales, quantise, humanise, strum, arpeggio, legato, chop, join, reverse, mirror, mute. The name of the chord under the playhead or selection. Velocity, pan, fine pitch, chance, release, cutoff, resonance and two free controls per note. Slide notes. Notes of other channels can be seen and edited. [Scripts](docs/scripts.md) that change notes |
| Song | Pattern, audio and automation clips, loop range, markers, time signature changes, several arrangements. Song tracks can be grouped, locked and folded. Clips can be started by hand or from MIDI pads |
| Audio | Pitch, speed, length in beats, fades, crossfades and reverse per clip. Finding the tempo of a sound. Rendering a clip or a pattern to audio. An editor for sound files with pitch correction by hand and a split into drums and the rest. A split into drums, bass, vocals and the rest with `demucs` |
| Mixer | Up to 500 tracks and a master, 25 effects per track, sends before or after the fader, sidechains, latency compensation, stereo width, polarity. Tracks can be frozen. Presets for whole tracks. Own input and output ports per track. External inserts with a measured round trip. Several outputs per plugin. Work is shared between processor cores in heavy projects |
| Automation | Ready-made shapes and linear, hold and bent segments for tempo, swing, the mixer, sends and every device or plugin parameter, in the song or inside a pattern. Knob movements can be recorded. Curves can be drawn with a formula. Modulators: six wave shapes, the level of a mixer track, or a value of the last note of a channel |
| Recording | Notes from MIDI keyboards and the typing keyboard, on top of the old notes or in their place, with patterns that grow and a start with the first note. Sound from one input, or from several at once on their own tracks, with takes over a loop and punch-in. Count-in. Notes played without recording can be written afterwards |
| MIDI | Import and export of MIDI files. Knobs of a MIDI controller can be linked to parameters. [Controller scripts](docs/controllers.md) for controllers with lights and pages. Channels can play external instruments |
| Export | WAV, FLAC, Ogg Vorbis, Opus and MP3 of the song, the loop or one pattern, with a file per mixer track if wanted. Fixed peak or loudness. DAWproject files |
| Analysis | Spectrum, oscilloscope, stereo picture, loudness, tuner |

Instruments: Sampler, Slicer, Drum Synth, Synth, FM Synth, Wavetable Synth, Additive Synth, Plucked String, Granular Player, SoundFont Player, SFZ Player, MIDI Out, Drum Pads, Patch.

Effects: Equaliser, Filter, Compressor, Limiter, Gate, Multiband Compressor, Transient Shaper, Delay, Multi-tap Delay, Reverb, Convolution Reverb, Chorus, Flanger, Phaser, Tremolo, Step Gate, Stutter, Pitch Shifter, Frequency Shifter, Pitch Correction, Vocoder, Amplifier, Distortion, Bit Crusher, Stereo, Gain, Patch.

A Patch holds up to 64 instruments and effects with their own wires, key ranges and velocity ranges. Drum Pads are a patch shown as pads.

Plugins: CLAP, VST3, VST2, LV2 and LADSPA. Each plugin runs in its own process. When one stops, the rest keeps playing and the plugin can be started again. Presets for plugins can be saved and loaded in ZestLoops. A plugin that has its own tempo knob can follow the tempo of the song: tick "Song tempo" on its page.

[docs/plan.md](docs/plan.md) lists what is not done.

## With ZestBay and ZestKeys

Neither program is required.

| Installed | Result |
| --- | --- |
| [ZestBay](https://github.com/lemonxah/zestbay) | ZestLoops sends its tempo and time signature to ZestBay. ZestBay's plugins follow play, stop and position.<br>ZestLoops' commands can be bound to keys, OSC and the tray in ZestBay.<br>Connections that ZestBay's exclusive mode removes are made again through ZestBay.<br>ZestBay's extra plugin folders are scanned, and its plugin presets are offered.<br>A project can name a ZestBay session. ZestLoops asks whether to switch when the project is opened.<br>The plugins of a mixer track can be moved to ZestBay |
| ZestKeys | Its instruments are listed in their own group in the browser. ZestKeys Drums shows the drum names on the keys in the note editor.<br>The template "ZestKeys band" starts a project with its drums, bass, piano and strings.<br>The plugin's page chooses its factory presets, by name if the installed ZestKeys provides the names and by number if not.<br>The tempo knobs of ZestKeys Guitar and ZestKeys Synth follow the song. This can be switched off on the plugin's page |

## Packages

| Kind | Built from | Where |
| --- | --- | --- |
| Release | `main` | [Latest release](https://github.com/lemonxah/zestloops/releases/latest), and `zestloops` in the AUR |
| Dev build | Each push to `dev` | [Dev builds](https://github.com/lemonxah/zestloops/releases?q=tag%3Adev-build). The last 10 are kept. `zestloops-dev` in the AUR installs the newest one |
| Nightly | `dev`, at night if it changed | [Nightly builds](https://github.com/lemonxah/zestloops/releases?q=tag%3Anightly). The last 14 are kept |

Releases, dev builds and nightlies have an AppImage, a `.deb` for Debian 12 and Ubuntu 24.04, a `.deb` for Debian 13, an `.rpm` for Fedora and an archive with the same files. All are for x86_64.

## Requirements

- PipeWire with its JACK library, or a JACK server. The package with the library is called `pipewire-jack` on Arch, Debian and Ubuntu and `pipewire-jack-audio-connection-kit` on Fedora. The AppImage has its own copy
- X11 or XWayland for plugin windows
- lilv for LV2 plugins
- `ffmpeg` for export as Ogg Vorbis, Opus or MP3. For MP3, `lame` is used when it is installed. WAV and FLAC need neither
- `demucs` for the split into drums, bass, vocals and the rest

To build:

- Rust 1.97 or later
- `just`
- Development files for JACK, lilv and X11

Cargo downloads the plugin hosting code from [zest-host](https://github.com/lemonxah/zest-host) and the crate `zestbay-ctl` from [ZestBay](https://github.com/lemonxah/zestbay).

## Build and run

```sh
just build
just run
```

ZestLoops uses PipeWire's JACK library when no JACK server runs. `ZESTLOOPS_JACK_LIBRARY` names another file to use instead.

`just install` copies the program into `/usr` with `sudo`. `just uninstall` removes it. `just` lists all commands.

```
zestloops [--no-audio] [PROJECT]
zestloops do COMMAND
```

`PROJECT` is a `.zestloops` project, a `.dawproject` file or a MIDI file. `--no-audio` runs without a sound server.

`do` sends a command to the ZestLoops that is running, for example `zestloops do play`. `zestloops do list` lists the commands. They can be bound to keys of the desktop.

## First song

1. Click steps in the rack. Press Space to play.
2. Press the knob button at the end of a channel's row to open its instrument. Presets are at the top right.
3. Choose a channel and press F6 to write notes.
4. Press F4 or the plus button beside the pattern list for the next pattern, type its name and press Enter.
5. Click in the song to place the pattern. Choose Song at the top to play the arrangement.
6. Press "Effect" above the rack to add an effect to the chosen channel. F7 opens the mixer.
7. Press Ctrl+S to save and Ctrl+E to export.

Right-click a knob to type a value, automate it or link it to a MIDI controller. F1 lists all keys, and they can be changed there.

## Moving and selecting

| Mouse | Result |
| --- | --- |
| Drag with the middle button, in the song and the notes | Moves the view, with every tool |
| Drag with the hand tool | The same with the left button. A right-click opens the menu of a clip |
| Wheel, with Shift, with Ctrl | Moves up and down, moves sideways, zooms |
| Drag the bar below the song, the notes or the rack | Moves sideways |
| Click a clip | Selects it. Shift adds clips |
| Drag on an empty place with the select tool, or with Ctrl held | Selects all clips in the frame |
| Click the name of a song track | Selects its clips |
| Double-click the title of a clip, or the name of its track | Opens the clip: a pattern in the rack or the notes, a sound on the Device page, automation on the Motion page |
| Double-click the curve of an automation clip | Adds a point. A right-click on a point removes it |
| Right-click a clip | Opens its menu with the select tool and the hand tool. Removes the clip with the other tools |
| Right-click an empty place in the song | Opens a menu that adds automation, a clip or a marker there |

The song view follows the playhead until the view is moved sideways. It then stays where it is, and a box with an arrow at the edge of the ruler shows the bar of the playhead. Click the box to go there and follow it again.

Sounds, devices, plugins and patterns can be dragged from the browser to the song, the rack, a channel, a mixer track or a drum pad. This also works between two windows. The star beside a row puts it at the top of the browser. Right-click a row to give it tags. The search finds tags too.

## Patterns

A pattern holds the steps and notes of all channels. It gets longer in whole bars when notes need it.

| Keys | Action |
| --- | --- |
| F4 | Go to the next empty pattern and name it. A new one is made when none is left |
| Ctrl+F4 | The same without asking for a name |
| Shift+F4 | Go to the first empty pattern |
| F2 | Name and colour the pattern. Press F2 again for another colour |
| + and - on the number pad | Next and previous pattern |
| 1 to 9 on the number pad | Pattern 1 to 9 |
| Ctrl+Shift+C | Copy the pattern |
| Ctrl+Shift+Insert | Insert an empty pattern before this one |
| Ctrl+Shift+Delete | Remove the pattern |
| Ctrl+Shift+Up, Ctrl+Shift+Down | Move the pattern in the list |
| Ctrl+Shift+V | Give the selected clips their own copy of their pattern |
| Shift+L | Switch between playing the pattern and the song |

A pattern counts as empty when it has no notes, no automation and still its first name.

Right-click the pattern list, or a pattern in the browser, for splitting by channel, transposing and selecting its clips in the song. Splitting keeps the original pattern and its clips. Transposing leaves channels with plain steps as they are.

A click on a clip in the song chooses it for the pencil. A double click on a pattern clip opens its notes, or the rack when it has only steps.

## Swing and step values

"Song swing" above the rack delays every second step in all channels. The box beside it belongs to the selected channel and has its name and colour. "Swing share" is how much of the song's swing the channel takes. "Step values" shows a graph below the rack for velocity, pan and other values of each step. A channel with written notes has "Open notes" there instead. Its values are below the notes.

## Effects of a channel and of a pattern

The row of effects is above the rack, on the Notes page and on the Device page. In a small window the Notes page hides it. The knob button in its toolbar shows it again.

The box in the colour of the channel holds its instrument and the effects it goes through:

- Click a name to open its knobs. Right-click it for moving and removing.
- The power button switches the effect off and on. The knob is how much of it is heard.
- "Effect" adds one. If the channel shares its mixer track, it first gets its own, which leads into the old one.
- The button with the steps lets the effect work only while the shown pattern plays. It can be on for several patterns.

The box "Only in" lists every effect that is limited to the shown pattern, with its mixer track. "Effect" in this box adds one on the Master for the whole pattern. Other patterns and audio clips that play at the same time go through it too.

In the song, a limited effect works during the clips of its patterns that are not muted. Echoes and reverb ring out after the clip. A copied or split pattern keeps its effects. When the last pattern of an effect is removed, the effect is switched off.

## Automation

Automation moves a control while the song plays, for example the volume of a pad or the cutoff of a synth.

1. Press "Add" above the song and choose "Automation", or right-click an empty place in the song. The clip starts at the playhead, or at that place.
2. Choose the control. The one moved last is at the top, followed by the controls of the chosen channel and its mixer track. The search finds the controls of all channels, tracks and effects.
3. The Motion page opens with the curve. Press one of the shapes below it: rise, fall, up and down, down and up, wave, pumping, on and off.
4. Turn "Lowest" and "Highest" to set how far the control moves. They appear when the curve is not flat.

A right-click on a knob or fader and "Automate in the song" does steps 1 and 2 for this control.

To draw the curve, double-click it for a new point and drag the points. Drag the small circle between two points to bend the line. Right-click a point to remove it. This works on the Motion page and in the clip. A shape fills the whole clip: press it again after the clip got longer.

## Changing an effect during a pattern

1. Choose the channel in the rack.
2. Press "Effect" above the rack and choose the effect, for example Flanger. Its knobs open.
3. Right-click a knob and choose "Automate in this pattern", or press "Add" beside "Automation in" the pattern on the Motion page.
4. Choose a shape below the curve, or draw the curve as described above.

The curve starts again with every repeat of the pattern. "Automate in the song" makes a clip in the song instead, which can be longer than the pattern.

## Automation from a formula

Right-click an automation clip and choose "Draw with a formula", or press the same button on the Motion page. The formula is calculated along the clip and has to give a value from 0.0 to 1.0.

| Name | Value |
| --- | --- |
| `x` | Position in the clip, 0.0 to 1.0 |
| `beat`, `bar` | Position in beats and in bars |
| `y` | The old value at this place |
| `sine(t)`, `saw(t)`, `triangle(t)`, `square(t)` | One wave for each whole step of `t`, 0.0 to 1.0 |
| `noise(t)` | A random value for each whole step of `t` |

`sine(beat) * x` is a wave per beat that grows. `min`, `max`, `abs`, `sqrt`, `if` and the other parts of [Rhai](https://rhai.rs/book/) work too.

## Free controls of notes

Every note has the values Free control X and Free control Y, from -1.0 to 1.0. They do nothing until a knob is linked to them:

1. Right-click the knob and choose "Add a modulator". Its settings are on the Motion page.
2. There, choose "Last note of a channel" as its source, then the channel and the value: velocity, key, pan, X or Y.
3. In Notes, press "Velocity" and choose Free control X or Y. Draw the values below the notes.

This works for any knob, including those of plugins and the mixer. "Glide" smooths the steps between notes. Notes that sound together share the value of the last one.

## Recording notes from a keyboard

MIDI keyboards are connected by themselves. The name of the keyboard and a light are at the bottom of the window. The light goes on with every note, and the Notes page lights up the pressed keys on its piano. If the name is missing, switch on "Connect every MIDI keyboard" in the settings.

1. Select the channel that you want to play, and the pattern for the notes.
2. Press the record button or Ctrl+R. A row with the choices for the recording appears.
3. Press Space, play, and press Space again to stop.

| Choice | What it does |
|---|---|
| Start | At once, after one bar of clicks, or with the first note that you play |
| At the end of the pattern | "Go round again" adds to the same bars. "Go on" makes the pattern longer from the first note until you stop, up to 2048 steps. "Go on if it was empty" goes round when the pattern has notes already |
| Line up with the grid | Moves the notes to the grid of the Notes page. Without it they stay as they were played |
| Replace old notes | Takes away the notes of the channel that the playhead passes |

"Keep what was just played" or Ctrl+L writes the last notes into a new pattern, also when nothing was recording. A pause of four seconds starts a new phrase.

In Song mode the notes go into the clip of the selected pattern below the playhead. Where it has no clip, a new pattern and a clip for it are made.

The sustain pedal holds the notes of every instrument. The notes are written as long as they sound. The pedal itself, the pitch wheel and the modulation wheel are played but not recorded. To record a wheel, link it to a knob with "MIDI controls" in the settings.

## Recording sound

1. Switch on the record button and the microphone button.
2. Press Space. Without a loop, recording goes on until it is stopped.
3. With a loop, every pass becomes a take. The last take is heard and the others lie below it, muted. Right-click a take with the select tool and choose "Hear this take here" to swap. Cut a take first to swap only a part.
4. To record only one place, mark it as the loop, right-click the ruler and choose "Record only inside the loop". The song then plays from before the loop to after it.

### Several inputs at once

1. Select a mixer track, press "In" and choose where its sound comes from.
2. Press R on the track. Repeat for the other tracks.
3. Switch on the record button and the microphone button, and press Space.

Each track with R switched on is recorded to its own clip. When no track has it, the input from the settings is recorded.

"Hear it on this track" in the menu of the source switches off the sound of the input on that track. The recording does not change.

## External instruments and effects

MIDI Out sends the notes of a channel to the port `midi_out`. Connect it to a MIDI interface or another program with ZestBay or any other patchbay. All MIDI Out channels share the port and are told apart by their MIDI channel.

"Out" and "In" on a mixer track add ports for that track, named after it. The sound of an external instrument comes back through "In".

The effect External Insert sends the sound of a track to an external effect and takes it back:

1. Choose "Send to" and "Comes back from", or connect the ports with a patchbay.
2. Press "Measure the round trip". ZestLoops plays a click through the effect and sets the delay, so that the track stays in time with the others.

Measure again after changing the buffer size. When nothing is connected to the return, the sound passes unchanged.

"Move the plugins to ZestBay" in the menu of a mixer track loads the track's plugins in ZestBay, connects them, and puts an External Insert in their place. The values of the parameters are moved. Other plugin state, such as a loaded file, is not. Undo brings the plugins back here and leaves those in ZestBay.

## Files

| Path | Contents |
| --- | --- |
| `~/.config/zestloops/settings.json` | Settings |
| `~/.cache/zestloops/plugins.json` | Plugins found by the last scan |
| `~/.local/state/zestloops/autosave.zestloops` | Automatic copy of unsaved work |
| `~/.local/share/zestloops/presets` | Your presets for devices, patches and mixer tracks |
| `~/.local/share/zestloops/scripts` | Your note scripts |
| `~/.local/share/zestloops/controllers` | Your controller scripts |
| `~/.local/share/zestloops/templates` | Your project templates |
| `~/.local/share/zestloops/recordings` | Recorded and rendered audio |

A `.zestloops` file is a zip with the project as JSON, the plugin states and the samples. The last ten versions of a project are kept in a folder beside it that ends in `.backups`.

The palette "zesthue" follows the colours of the desktop when zesthue is installed.

## Limits

- Slide notes do not work with MIDI Out.
- Release, cutoff and resonance per note work with built-in instruments that have these controls. Cutoff and resonance need the filter of the instrument.
- Pan, fine pitch and slides per note reach CLAP and VST3 plugins that support them. Other plugins receive key and velocity.
- The SFZ Player reads the common opcodes and skips the rest.
- VST3 plugins do not receive program changes, so the program stepper does nothing for them.
- ZestBay presets carry parameter values. Presets that also have a state file lose that part.
- A patch cannot contain another patch.
- MIDI Out and external inserts are not part of exports. Record their sound first.
- Exports play the devices of frozen tracks, not the frozen recording.
- Tempo detection can report half or double the tempo. Adjust the length in beats of the clip in that case.
- DAWproject files do not carry swing, note chance, arpeggios, automation inside patterns, the patterns an effect is limited to, reversed clips, stereo width, or the settings of LV2, LADSPA and VST2 plugins. A message lists what was left out. Automation inside clips is also left out when such a file is opened.
- Tracks that depend on each other are processed one after the other. More cores help only with independent tracks. This can be switched off in the settings.
- The split into drums and the rest leaves much of the other instruments in the drums. In three test songs the drums came out about as loud as what remained of the other instruments, where `demucs` left them 8 dB below in the one compared. The part without the drums is cleaner.
- Stretching keeps the attacks of drums. Long tones can flutter slightly.
- The supplied controller scripts follow the manuals of the controllers and were tested with a program that behaves like them, not with the controllers themselves.

## Tests

```sh
just test
just lint
just test-installed
```

`just test-installed` loads the plugins installed on the machine.

`just screenshots` draws the pictures on this page again from a demo song in `crates/app/examples/screenshots.rs`. It needs ImageMagick.

## Branches and releases

Changes go to `dev`. `main` is locked: it takes pull requests with passing checks only.

1. `just release 0.2.0` on `dev` runs the tests, sets the version, pushes and opens the pull request into `main`.
2. Merging it makes GitHub tag the version, publish the release and build the packages.
3. `just aur` then updates `zestloops` in the AUR. Each dev build updates `zestloops-dev` when the repository has the secret `AUR_SSH_KEY`. `just aur zestloops-dev` does it by hand.

`just deb`, `just rpm` and `just appimage` build the packages in containers, into `target`.

## Licence

GPL-3.0-only, see [LICENSE](LICENSE). `crates/plugin-host` is under the MIT licence, see [its licence](crates/plugin-host/LICENSE). Songs made with ZestLoops belong to the person who made them.
