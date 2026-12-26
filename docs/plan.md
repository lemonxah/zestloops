# ZestStepper plan

ZestStepper is a pattern-based music production program for Linux, written in Rust with an iced interface. Songs are built from step patterns, notes, audio clips and automation, arranged on a timeline and mixed in a mixer with plugin effects.

Status: version 0.1.0 works from an empty project to an exported song. It has not been released. The tables under Features show what is done.

## Views

| View | Contents |
| --- | --- |
| Rack | The project's channels, one row each, with step buttons or a note preview |
| Notes | Note editor for one channel, with lanes for note properties and events |
| Song | Timeline with pattern, audio and automation clips |
| Mixer | Tracks, routing, effect slots, meters |
| Browser | Samples, instruments, effects, plugins, patterns, favourites |
| Device | The knobs of a device or plugin, a patch with its wires, drum pads, an audio clip |
| Motion | Modulators, and automation inside patterns |
| Analysis | Spectrum, oscilloscope, stereo picture, loudness, tuner |

## Companion programs

ZestStepper, ZestBay and ZestKeys are separate programs. None requires another. Each integration is detected while running and is hidden when the other program is missing.

| Installed | Result |
| --- | --- |
| ZestStepper only | Everything in this plan except the two integration sections |
| With ZestKeys | Its instruments appear in the browser under their own group. The keys of its drums are named in the note editor. A template starts with its instruments |
| With ZestBay | Shared transport and tempo, actions, connections, plugin folders, presets, sessions, and plugins that move from one program to the other |

No ZestKeys code is copied or linked. Packages list both programs as optional dependencies.

## Architecture

### Crates

| Crate | Responsibility | May depend on |
| --- | --- | --- |
| `zeststepper-model` | Project data, tempo map, undo, file format | nothing with audio or UI |
| `zeststepper-engine` | Sequencing, mixer graph, automation, latency compensation, offline render | model |
| `zeststepper-dsp` | Built-in instruments and effects | nothing |
| `zeststepper-audio` | Audio and MIDI ports, transport, audio files | engine |
| `zeststepper-link` | ZestBay's control socket, plugin folders and presets. Finding the plugin process | `zestbay-ctl`, `zest-host-ipc` |
| `zeststepper-plugin-host` | The program that runs one plugin or scans for plugins. MIT licence | `zest-host` |
| `zest-host` | Plugin scanning, hosting, plugin windows. Lives in the `zest-host` repository | nothing from ZestBay |
| `zest-host-ipc` | Shared memory and messages between a program and its plugin processes. Lives in the `zest-host` repository | nothing from ZestBay |
| `zeststepper` | iced interface | all of the above |

### Threads and processes

- The audio thread never allocates, locks, or does file access. Tests enforce this.
- The interface changes the model. The engine receives compiled snapshots through a lock-free queue, and old snapshots are freed off the audio thread.
- The mixer runs on the audio thread and, in heavy projects, on helper threads. Each track is a task that waits for the tracks it needs. The helpers have a lower priority than the audio thread.
- Plugins always run in separate processes. The engine writes a block to shared memory, wakes the process and waits for the result.
- Built-in instruments and effects always run inside ZestStepper.

### Audio and MIDI ports

ZestStepper is a JACK client and uses PipeWire's JACK library. One client then covers audio, MIDI, transport and timebase. PipeWire's native filter API has no call for publishing a tempo, and the JACK API does.

The `jack` crate wraps transport start, stop and locate, but not the timebase callback. That callback needs a small binding.

### Timing

- Positions are stored in ticks, 960 per quarter note.
- Notes and automation are placed on exact samples inside a block.
- The tempo can be automated along the song. The time signature can change at any bar.

### Project files

- One `.zeststep` file: a zip with a JSON manifest, plugin state and, optionally, the samples used.
- The manifest has a version number. Newer programs open older files.
- Saving writes a new file and renames it over the old one.
- Autosave is kept separately from the project. The last ten saved versions are kept in a folder beside it.
- A missing plugin becomes a placeholder that keeps its state, notes, automation and routing.

## Shared plugin host

ZestBay hosts CLAP, VST3, VST2, LV2 and LADSPA, with scanning, crash protection and plugin windows. That code has been moved out of `zestbay-core` into a repository of its own, `zest-host`, that both programs use.

### Extraction

The repository has the crates `zest-host`, `zest-host-ipc` and `zestbay-ui-toolkit`. ZestBay and ZestStepper each name the git revision they use in their `Cargo.toml`. `zestbay-ctl` is still used by path from a ZestBay checkout beside this one.

| In `zest-host` | In ZestBay |
| --- | --- |
| `clap`, `vst3`, `vst2`, `lv2`, `ladspa` | `pipewire` |
| `plugin/types`, `scan`, `sandbox`, `paths` | `plugin/filter`, `plugin/manager` |
| `BlockTime` and `Meter` from `tempo` | Tempo settings and graph following |
| MIDI event types | MIDI mapping, conversion to PipeWire sequences |
| `ui-toolkit`, the messages of `ui-bridge` | The program `zestbay-ui-bridge` |

ZestBay's behaviour and saved sessions must not change. Its existing tests have to pass before and after each step.

### Additions a sequencer needs

| Addition | Needed for | State |
| --- | --- | --- |
| A driver that runs plugin processes from ZestStepper's engine through shared memory | Everything. Export runs faster than realtime, and the engine controls the processing order | Done |
| Offline rendering mode | Export | Done |
| Parameter changes inside a block | Exact automation | Done. Jumps arrive at their exact sample, ramps in steps of 64 samples |
| Pan and pitch per note in CLAP and VST3 | Properties per note for plugins | Done |
| A second input | Sidechains into plugins | Done. The key goes to channels 3 and 4 of the plugin |
| Several outputs | Plugins with more than one output bus | Done. Each pair of outputs can go to its own mixer track |
| Program changes | Factory presets | Done for CLAP and VST2, whose changed parameters are read again. LV2 plugins receive them. VST3 plugins do not |

## ZestBay integration

Works with ZestBay 1.7.0.

| Feature | How | State |
| --- | --- | --- |
| Play, stop and position | ZestStepper publishes JACK transport and timebase. ZestBay's plugins follow both | Done |
| Tempo and time signature | Sent through ZestBay's control socket. Can be switched off in the settings | Done |
| Open ZestBay's window | Button in the settings | Done |
| Connections through ZestBay | ZestStepper connects its own ports. When ZestBay's exclusive mode removes a link, ZestStepper asks ZestBay to connect it. ZestBay learns a rule, so the link stays | Done |
| Ports per mixer track | Ports are named after mixer tracks, so patchbay rules can match them | Done |
| Remote actions | ZestStepper registers as an extension of ZestBay while both run. Its commands can be bound to keys, OSC and the tray in ZestBay | Done |
| Record from any app | A mixer track lists the inputs, programs and outputs it can take its sound from. It can also be connected in ZestBay | Done |
| External insert | A mixer slot that sends sound out and takes it back. The round trip is measured with a click and compensated | Done. Works without ZestBay too |
| Shared plugin folders and presets | Read from ZestBay's settings | Done. State files of presets are not read |
| Sessions | A project can name a ZestBay session. ZestStepper asks whether to switch when the project is opened | Done |
| Move an effect chain | The plugins of a mixer track are loaded and connected in ZestBay, and an external insert takes their place | Done for parameter values. Other plugin state is not moved. ZestBay does not group them as a subgraph. The way back is Undo |

If ZestBay stops while ZestStepper runs, playback continues and existing connections stay. ZestStepper reconnects to it when it returns.

## ZestKeys integration

ZestKeys instruments are hosted as plugins, like any other.

| Feature | How | State |
| --- | --- | --- |
| Detection | Plugin ids or paths that contain `zestkeys` | Done |
| No duplicates | When a plugin is installed as CLAP and VST3, only CLAP is listed | Done |
| Browser group | Instruments listed together, before other plugins | Done |
| Offline export | CLAP render mode | Done |
| Factory presets | A MIDI program change selects one | Done, with a stepper on the plugin's page. It shows numbers, not names |
| Preset names in the browser | CLAP preset discovery and loading | Not done. `nice-plug` 0.4.2 has no support for it |
| Preset names | Read from the plugin through CLAP preset discovery. A preset with the load key `program:N` is chosen with program change N, counted from 0 | Done in the host. ZestKeys 0.1.1 does not provide them yet |
| Drum names in Notes | General MIDI names for `zestkeys.drums` | Done |
| Arpeggiator and strumming in time | ZestStepper moves the tempo knob of ZestKeys Guitar and ZestKeys Synth with the tempo of the song | Done. Can be switched off for each plugin, and switched on for other plugins with a tempo knob |
| Starting project | A template with ZestKeys Drums, Bass, Piano and Strings | Done. The default starting project uses built-in instruments |

A project that uses ZestKeys still opens without it: the channel becomes a placeholder. Rendering the clips to audio or freezing the tracks before sharing a project avoids this.

## Features

| Area | Done | Not done |
| --- | --- | --- |
| Rack | Steps, up to 2048 per pattern, with a repeat length per channel. Volume, pan, mute, solo and mixer track per channel. Swing for the project and per channel. Patterns are named, coloured, copied, inserted, moved, split by channel and transposed. Graph for velocity, pan, fine pitch and chance. Fill, shift, clear, random and Euclidean fills. Copy, move, colour and group channels. Cut groups. Channels that play other channels too. Arpeggiator, note echo, key range and transposition per channel. The effects of the channel and of the pattern in a row above | |
| Notes | Draw, select, cut, erase, copy, paste, duplicate, zoom, audition. Snap from a quarter step to a bar, with triplets. Snapping to the edges of other notes. Velocity, pan, fine pitch, chance, release, cutoff, resonance, mute and two free controls per note. The free controls can move any parameter. Slide notes. Notes of other channels behind, which can be edited in place. Scales, chords, chord progressions, chord names, key names. Quantise, humanise, legato, chop, join, strum, arpeggio, reverse, mirror, move into the scale. Scripts | |
| Song | Pattern, audio and automation clips on any song track. Snapping to steps, beats, bars, or the edges of clips and markers. Draw, move, trim both ends, slip the contents, split, mute, duplicate, make unique. Fade handles. Markers. Loop range. Time signature changes. Several arrangements. Track groups, locks and folding. Takes. Starting clips by hand or from MIDI pads | |
| Audio | Pitch, speed, length in beats, reverse, fades, crossfades, level, stretching without changing pitch. Tempo detection. Rendering of clips. Editor for cutting, fading, levels, pitch by hand, and a split into drums and the rest. A split into drums, bass, vocals and the rest with the program `demucs` | An own split into four parts |
| Automation | Linear, hold and bent segments, in the song and inside patterns. Tempo, swing, mixer, sends, device and plugin parameters. Knobs follow while the song plays. Recording of knob movements. Modulators with wave shapes, the level of a track or a value of the last note. Links to MIDI controllers, for a project or for all. Formulas. Scripts for controllers | |
| Mixer | 500 tracks and a master. 25 slots per track with order, bypass and mix. Effects that work only while chosen patterns play. Sends before and after the fader. Sidechains for built-in effects and plugins. Latency compensation. Width, polarity. Peak meters, loudness. Freezing. Presets for tracks. Ports per track. Patches inside a slot. External inserts. Tracks in parallel on several cores. Several outputs per plugin | |
| Recording | Notes from MIDI keyboards and the typing keyboard, on top of the old ones or in their place. Start with the first note. Patterns that grow while recording. The sustain pedal lengthens notes. In Song mode, a new clip where the pattern has none. Writing down what was played before. One stereo sound input, or several at once on their own tracks, with latency correction, takes over a loop and punch-in. Count-in | |
| Instruments | Sampler, slicer, drum synth, subtractive, FM, wavetable, additive, plucked string and granular synths, SoundFont and SFZ players, drum pads with velocity layers and choke groups, patches, MIDI output | |
| Effects | Equaliser, filter, compressor, limiter, gate, multiband compressor, transient shaper, delay, multi-tap delay, reverb, convolution reverb, chorus, flanger, phaser, tremolo, step gate, stutter with tape stop, pitch shifter, frequency shifter, pitch correction, vocoder, amplifier, distortion, bit crusher, stereo, gain | |
| Browser | Folders, search, preview, preview of loops at the tempo of the song, favourites. Samples, SoundFonts, instruments, effects, plugins and patterns. Dragging to the song, rack, mixer, devices and pads. Files dropped on the window. Tags. Dragging from one window to another | |
| Files | Projects with their samples, templates, autosave, backups. WAV, FLAC, MP3, OGG, AIFF, M4A and CAF import. WAV, FLAC, Ogg Vorbis, Opus and MP3 export with one file per track, a loop, and a fixed loudness. MIDI files and DAWproject in and out | |
| Program | Undo, redo and a list of the steps. Colour palettes, colours from zesthue, interface size. Pages in their own windows. Shortcuts that can be changed. Presets, supplied and own. Typing keyboard as a piano. Plugins that stop can be started again. Load per plugin. Commands from the command line | |

Acoustic instruments are left to ZestKeys, SoundFonts, SFZ files and other plugins.

## Next

| Order | Work |
| --- | --- |
| 1 | Make the `zest-host` repository public, release the ZestBay version that uses it, and depend on a revision of `zestbay-ctl` instead of a path |
| 2 | Judge time-stretch, pitch correction and the drum split by listening. They have only been measured |
| 3 | Try the supplied controller scripts with the controllers they are for. They follow the makers' manuals and were tested with a stand-in |
| 4 | In ZestKeys: provide the preset names through CLAP preset discovery |

## Tests

| Test | State |
| --- | --- |
| Every built-in instrument and effect is run and its output checked | Done |
| The audio callback is checked for allocations with every built-in instrument and effect | Done |
| Two exports of a project are identical | Done |
| A test plugin runs in its own process, is stopped, and is started again | Done, CLAP only |
| The interface is driven without a window: mouse, keys, files and screenshots | Done |
| Source files are checked for comments | Done |
| Installed ZestKeys instruments make sound and take program changes | Done, run with `just test-installed` |
| Mixing on several cores gives the same samples as on one | Done |
| ZestBay's control socket: tempo, actions, sessions, moving plugins | Done, against a stand-in for ZestBay. Tried by hand with ZestBay 1.7.0 |
| The split into four parts with `demucs` | Done, run with `just test-installed` when `demucs` is installed |
| Automation reaches a plugin at its exact sample | Done |
| Projects from every released version are kept and opened | From the first release |
| Every key for patterns is pressed, and clips are clicked with each pattern | Done |
| Notes on high keys are checked for foreign tones, strings for their tuning and decay, and changed controls for clicks | Done |
| The supplied controller scripts are checked against the messages in the makers' manuals | Done, without the controllers |
| A DAWproject file saved by Bitwig Studio 5.0 opens | Tried by hand |
| Dependency licences are checked against a list. The plugin process contains no GPL code | Done |

## Libraries

| Use | Choice | Licence |
| --- | --- | --- |
| Interface | `iced` 0.14, as in ZestBay and zestfiles | MIT |
| Plugin formats | `clap-sys`, `vst3`, `lilv`, from ZestBay | MIT or Apache-2.0 for `clap-sys` and `vst3` |
| Audio file import | `symphonia` | MPL-2.0 |
| Audio ports, MIDI and transport | `jack`, `jack-sys` | MIT |
| Resampling, time-stretch | Own code in `zeststepper-dsp` | GPL-3.0-only |
| SoundFont | `rustysynth` | MIT |
| WAV files | `hound` | Apache-2.0 |
| MIDI files | `midly` | Unlicense |
| FLAC export | Own code in `zeststepper-audio` | GPL-3.0-only |
| Ogg Vorbis, Opus and MP3 export | The programs `ffmpeg` and `lame`, when installed | Not linked |
| DAWproject files | `roxmltree`, own writer | MIT or Apache-2.0 |
| Note scripts, controller scripts and formulas | `rhai` | MIT or Apache-2.0 |
| Project files | `zip`, `serde_json` | MIT, MIT or Apache-2.0 |
| File dialogs | `rfd`, through the desktop portal | MIT |

## Licence

| Part | Licence |
| --- | --- |
| All crates in this repository except the next one | GPL-3.0-only |
| `zeststepper-plugin-host` | MIT |
| `zest-host` and `zest-host-ipc`, in the `zest-host` repository | MIT |
| `zestbay-ctl` and a later `zest-ui`, in the ZestBay repository | MIT |
| ZestKeys, a separate program | MIT |
| Supplied presets | GPL-3.0-only, as part of the program. No samples are supplied |

- Anyone may use, change, share and sell ZestStepper. Anyone who distributes it, changed or not, or a program that contains its code, must provide the source under the same licence.
- Songs and exported audio belong to the person who made them. The licence does not apply to them.
- The copyright holder can also sell licences for use in closed programs. Dependencies must allow this, so GPL libraries are not used. This excludes Rubber Band.
- Code from other contributors is accepted only with an agreement that lets the copyright holder license it under other terms. Without the agreement, that code cannot be part of a closed licence.
- Code in `zest-host` can be used in closed programs by anyone, because it is MIT. Only hosting code goes there. The engine, instruments, effects and interface stay in this repository.
- The plugin process is a separate executable that contains no GPL code. Before closed plugins can run inside ZestStepper itself, `LICENSE` needs an additional permission under section 7 of the GPL that allows it.

## Risks

| Risk | Response |
| --- | --- |
| A change to the host crates breaks ZestBay or ZestStepper | Each program names the revision it uses and moves to a newer one after its own tests pass |
| One process per plugin costs too much in large projects | Measured: ZestKeys Piano, Bass and Strings with the built-in drums use 8 to 11% of the time available at 128 frames and 48 kHz. Tracks run in parallel in heavy projects. Another fallback is several plugins per process |
| Plugin windows need X11 | Same approach as ZestBay: X11 windows through XWayland |
| Time-stretch quality on vocals and full mixes | Not judged by listening yet |

## Not planned

- Windows and macOS versions
- Online sample library, accounts or cloud storage
- Assistant features
- Phone app
- Video playback
- Opening project files from other programs, except DAWproject and MIDI

## Decisions to make

| Decision | Proposal |
| --- | --- |
| Shared interface code | Move ZestBay's theme, menus and dialogs to a `zest-ui` crate after `zest-host` has proved the approach |
