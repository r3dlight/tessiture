<img src="docs/logo.svg" alt="Tessiture" width="230">

# Tessiture

*English · [Français](README.fr.md)*

A **monophonic** pitch editor for Linux, as a CLAP and VST3 plugin. It captures a voice or a solo
instrument while the host plays, detects the notes and shows them in a piano roll, coloured by how
well in tune they are.

The project exists because no note-by-note pitch editor runs natively on Linux inside a DAW such as
Bitwig Studio.

![The Tessiture interface with an analysed take](docs/tessiture.png)

## Project status

Tessiture is usable but still in development. It analyses a take and lets you correct the pitch, the
drift, the vibrato and the timing of its notes, with snapping to a scale and to the tempo grid.
Corrected notes are played back in sync with the host, and the rest of the audio passes through the
plugin unchanged.

What has been verified so far:

- By the automated tests, on synthetic signals: detection, transposition, drift and vibrato,
  splitting and merging, time shifting, the tempo grid, saving and reloading the state.
- By hand in Bitwig Studio on Linux (CLAP), on a real voice: capture, moving notes, snapping to a
  scale, drift and vibrato, "Correct all", splitting and merging, time shifting, snapping to the
  tempo grid, reopening a saved project.
- Bouncing a corrected track in Bitwig Studio has been confirmed too, and Bitwig does offer to save
  the project after a correction.
- "Quantize" has been confirmed on a real voice as well, after a fix for consonants that buzzed when
  they were stretched.

### What Tessiture will not do

- **Polyphony.** Separating the notes of a chord is a different problem altogether. Tessiture
  targets sources that play one note at a time.
- **ARA integration.** The plugin works by capture. It records what passes through during playback,
  which works in any CLAP or VST3 host.

## Features

- Captures the input, mono or stereo, exactly as the host delivers it (32-bit float), aligned on the
  host transport.
- A corrected note of a stereo track keeps its place between the speakers: each channel is
  corrected on its own, at the same instants.
- Pitch detection from roughly 65 Hz to 1100 Hz, in 5 ms frames.
- Note segmentation on pitch changes, silences and re-attacks at the same pitch. A vibrato stays
  within one note.
- Piano roll where each note is drawn at its exact pitch, with a thickness that follows the level
  and the pitch curve on top.
- Colour by distance to the nearest semitone: green (in tune, under about 8 cents), amber (slightly
  off, around 25 cents), red (out of tune, 40 cents and more).
- Tooltip on each note with its name, its deviation in cents and its duration.
- Notes can be moved with the mouse, by semitones or freely, up to an octave. One click corrects
  every note. Every change to the notes can be undone and redone, clearing the take included (the
  last hundred changes are kept); a new capture starts the history afresh.
- Transposition of the whole take, by an octave or a semitone up or down, keeping the corrections
  of each note.
- Snapping to a scale: chromatic, major, minor, harmonic minor, pentatonics, in any key.
- Drift and vibrato control, note by note or for the whole take.
- Timbre and breath control for notes moved more than three semitones down.
- Listening to the take from the plugin while the host is stopped, with a playback cursor that is
  moved in the ruler to go back or ahead.
- Splitting and merging notes, to fix a detection that got it wrong.
- Moving a note earlier or later, when it was sung ahead of or behind the beat.
- Transposition that keeps the duration and the formants (the timbre does not "go up" with the
  note).
- Corrected notes are played in sync with the transport, with a button to hear the original.
- The take and the corrections are saved with the host project.
- Clickable overview of the whole take, playhead, resizable window.
- Interface in English and French.

## Compatibility

Tessiture is a CLAP and VST3 plugin, so in principle it runs in any host that loads one of these
formats. **Only the CLAP build in Bitwig Studio on Linux has actually been tried**. Everything else
below follows from the formats each host accepts and still has to be checked. Reports are welcome.

**Operating systems**

- **Linux x86-64** is the only system tested. X11 or XWayland is required.
- **Windows x86-64** is built by the continuous integration, which also runs the tests and
  clap-validator there. Nobody has opened this build in a host or seen its window.
- **macOS** is supported by the framework the plugin is built on (nih-plug), but the plugin has
  never been built or run there, and would have to be signed to load without a warning.

**Hosts that should work**

| Host | Systems | Format |
|---|---|---|
| Bitwig Studio | Linux, Windows, macOS | CLAP (tested on Linux) or VST3 |
| Reaper | Linux, Windows, macOS | CLAP or VST3 |
| Ardour, Mixbus | Linux, Windows, macOS | VST3 |
| Qtractor, Zrythm | Linux | CLAP or VST3 |
| Renoise, Tracktion Waveform | Linux, Windows, macOS | VST3 |
| Studio One | Windows, macOS (Linux in beta) | VST3, CLAP in recent versions |
| Ableton Live, Cubase, Nuendo | Windows, macOS | VST3 |
| FL Studio | Windows, macOS | VST3 or CLAP |

**Hosts that cannot load it**

- **Logic Pro and GarageBand** only accept Audio Units, which Tessiture does not provide.
- **Pro Tools** only accepts AAX, which Tessiture does not provide either.

**What the plugin needs from the host**

- **The playback position.** Capture and corrected playback are aligned on it. Every usual DAW
  provides it, but it is the first thing to check in a new host.
- **The tempo**, optionally. Without it the ruler stays in seconds and notes do not snap to the
  grid.
- Nothing else. Tessiture works by capture, so it needs no special integration such as ARA.

## Installation

### From a release

Each release on the [releases page](https://github.com/r3dlight/tessiture/releases/latest) carries
an archive for Linux x86-64, built on Ubuntu 22.04, with both plugins, an installation script and
the manuals. Download it, then:

```sh
tar xzf Tessiture-*-linux-x86_64.tar.gz
cd Tessiture-*-linux-x86_64
./install.sh
```

The script copies the CLAP plugin to `~/.clap`. For a host that only supports VST3, run
`./install.sh vst3` instead, which copies the VST3 plugin to `~/.vst3`. `./install.sh uninstall`
removes both. Then rescan the plugins in the host. The plugin needs X11 or XWayland, and OpenGL.

The rest of this section is about building from source.

### Requirements

- Linux x86-64 with X11 or XWayland, and OpenGL.
- [Rust](https://rustup.rs) and Cargo. The stable toolchain is enough (checked with Rust 1.100).
- The following development packages (Debian, Ubuntu, Pop!_OS names):

```sh
sudo apt install build-essential pkg-config \
    libx11-dev libx11-xcb-dev libxcursor-dev libxcb1-dev libxcb-icccm4-dev libxcb-dri2-0-dev \
    libxkbcommon-dev libgl-dev libasound2-dev libjack-jackd2-dev
```

`libasound2-dev` and `libjack-jackd2-dev` are only needed by the standalone binary.

### Building

```sh
cargo xtask bundle tessiture --release
```

The plugins are created in `target/bundled/`: `Tessiture.clap` and `Tessiture.vst3`.

### Installing

```sh
mkdir -p ~/.clap && cp target/bundled/Tessiture.clap ~/.clap/
# or, for a host that only supports VST3:
mkdir -p ~/.vst3 && cp -r target/bundled/Tessiture.vst3 ~/.vst3/
```

Install only one of the two formats to avoid duplicates in the host's list, then rescan plugins.

## Usage

A full [user manual](docs/MANUAL.md) covers everything below in more detail. `docs/build-html.sh`
turns it into standalone HTML pages in `docs/html/` (it needs pandoc, and the look is set in
`docs/manual.css`).

1. Put Tessiture on the track you want to analyse and open its window.
2. Click **Capture**. The button turns red and the take is armed.
3. Start playback on the passage. The waveform scrolls by during the capture.
4. Stop playback or click **Stop**. The analysis starts and the notes appear.

**Clear** discards the take; **Undo** brings it back with its corrections, as long as no other take
was captured since. A new capture replaces the previous one for good, unless it lasts less than a
tenth of a second: a capture started by mistake leaves the take alone.

### Correcting

| Gesture | Effect |
|---|---|
| Click a note | Select it and hear it alone, when the transport is stopped (clicking empty space deselects and silences it) |
| Drag a note up or down | Transpose it, landing on an exact note of the scale. The note is played again at each new pitch |
| Alt + drag | Fine tuning, without snapping |
| Drag a note left or right | Move it earlier or later, up to half a second, with its start snapping to the tempo grid |
| Alt + drag left or right | Move it freely, without snapping to the grid |
| Double-click a note | Snap it to the nearest note of the scale |
| Right-click a note | Open its menu (split, merge, snap, restore the original) |
| **Correct all** | Snap every note to the nearest note of the scale, as far as the percentage next to it says |
| **Quantize** | Put the start of every note on the nearest line of the tempo grid, as far as the percentage next to it says |
| **Undo** | Revert the last change, **Clear** included |
| **Redo** | Do again the change that was just undone |
| **Original** | Listen to the take without the corrections, to compare |
| **Transpose** | Move the whole take up or down by an octave or a semitone |
| **Listen** / **Stop** | Play the take from the playback cursor while the host is stopped, or interrupt it |
| Click or drag in the time ruler | Place the playback cursor; while listening, the sound follows it |
| Double-click in the time ruler | Listen to the take from that point |

**Scale.** The two lists on the left of the second bar choose the root and the scale. The notes of
the scale are lighter in the grid, and every snap (drag, double-click, "Correct all") aims at those
notes. With "Chromatic", every note is allowed.

**Drift and vibrato.** The two sliders set how much of a note's shape is kept. At 100% it stays as
it was sung, and at 0% the slow drift (a note that gradually rises or falls) or the vibrato
disappears. They act on the selected note, or on every note when none is selected. The white curve
shows the result. Both at 0% give a perfectly straight note that sounds robotic, so go down in
steps.

**Timbre and breath.** Two more sliders, from 0% to 200%, set the sound of notes moved more than
three semitones down; they are greyed out as long as no targeted note is. The timbre says how far
the resonances of the voice go down with the note (towards 0%, a thinner voice that can sound old
and hoarse; towards 200%, darker and larger). The breath says how much breath is left between the
pulses of the voice (towards 0%, cleaner but more synthetic; towards 200%, breathier). 100% is the
default setting.

**Listening from the plugin.** While the host is stopped, **Listen** plays the take alone from the
playback cursor. A click or a drag in the time ruler moves that cursor, while listening too: that
is how to go back or jump ahead. While the host plays, the cursor follows its playhead, which a
plugin cannot move.

**Splitting and merging.** When the detection joined two notes into one, or cut one note in two, the
right-click menu fixes it. "Split here" cuts the note where you clicked. Each half keeps the note's
settings and then moves on its own. "Merge with the previous / next note" joins two notes less than
150 ms apart. The resulting note sits at the pitch the longer of the two had. Neither changes the
sound until you move something, and both can be undone like everything else.

**Timing.** Dragging a note sideways moves it earlier or later. A drag is either a transposition or
a time shift, decided by its first movement, so a note never slips in time while you tune it. A note
surrounded by silence moves whole and keeps its length. The silence around it stretches or shrinks.
Notes that touch share their boundaries, so a note inside a phrase also moves whole. One neighbour
gets longer and the other shorter, and no note can be squeezed below 40% of its length. Consonants
and breaths are not stretched. They travel with the notes, and the vowels and the silences give
instead. The outline left behind shows where the note was sung, the tooltip tells by how many
milliseconds it moved, and "Restore the original" in the right-click menu puts it back.

**Tempo grid.** Once the host has given its tempo (as soon as the plugin has processed audio), the
ruler counts bars instead of seconds and the vertical lines follow bars, beats and their
subdivisions, down to the sixteenth note when you zoom in. While you drag a note sideways, its start
lands on the nearest line, or back where it was sung if that is closer, and the line it sits on
lights up. Zoom in for a finer grid, or hold Alt to place the note freely. **Quantize** does this
for every note at once, on the grid currently displayed. With the percentage next to the button at
50%, each note only goes halfway, which tightens the timing without making it mechanical. Inside a
phrase sung in one breath, no note gains or loses more than a fifth of its length, so a short
passing note follows its neighbours instead of being crushed or drawn out. The grid assumes a
constant tempo and time signature over the take.

A moved note leaves its outline at its original place. To hear the result, play the same passage
again. Tessiture replaces the input with the corrected version where notes were moved, so the track
must stay at the position it had when it was captured. If you move the clip, capture it again.

### Getting a corrected track (bounce)

Tessiture corrects during playback. To freeze the result into an audio file, bounce the track in the
host, taking the signal **after** the devices. In Bitwig Studio that is a "Pre-Fader" or
"Post-Fader" bounce (not "Pre-FX"), or "Bounce in Place". The bounce must cover the captured
passage, at the same position. Make sure the **Original** button is off and the capture is not
armed.

### Saving

The take and the corrections are stored in the plugin state, so they are written into the host
project every time it is saved and restored when it is reopened, note boundaries included. The take
is stored as the host delivered it, in 32-bit float, mono or stereo. That is about 12 MB per minute
and per channel at 48 kHz before compression. A stereo track that carries the same signal on both
channels is stored as mono. If the project is reopened at another sample rate, the take is dropped,
because its positions would no longer match the transport.

The state also holds what the analysis read in the take: the pitch curve, the level, and the pitch
of each note. A reopened project therefore gets its notes and its corrections back exactly as they
were saved, even with a later version of the plugin that would detect the pitch differently. The
state carries a version number (`VERSION` in `src/persist.rs`); projects saved before it existed
are analysed again when they are opened, as they always were. So is a project saved by a later
version of the plugin than the one that opens it: the take, the bounds of its notes and their
corrections are kept, and saving writes the format of the version at hand.

### Navigation

| Gesture | Effect |
|---|---|
| Wheel | Scroll through pitch |
| Shift + wheel | Scroll through time |
| Ctrl + wheel | Zoom on time, around the pointer |
| Ctrl + Shift + wheel | Zoom on pitch |
| Drag | Pan the view |
| Double-click, or "Show all" | Fit the whole take |
| Click or drag in the overview | Go there |

### Keyboard

| Key | Effect |
|---|---|
| Left, Right | Select the previous or the next note, and hear it |
| Up, Down | Move the selected note to the next note of the scale |
| Alt + Up, Alt + Down | Move it by a plain semitone, off the scale if need be |
| Delete or Backspace | Put the selected note back as it was sung |
| Space | Listen to the take from the cursor, or stop |
| Ctrl + Z | Undo |
| Ctrl + Shift + Z, or Ctrl + Y | Redo |

The keyboard only reaches the plugin while its window has the focus: click in it first. Each press
of an arrow is one step for **Undo**. While the host plays, Space does nothing in the plugin, and
depending on the host a key pressed in the plugin window may not reach the host either.

Note names follow Bitwig's convention, where middle C (MIDI note 60) is **C3**.

### Language

The interface follows the system language (`LC_ALL`, `LC_MESSAGES`, `LANG` variables). It is French
if that language starts with `fr` and English otherwise. The **FR / EN** button in the top right
corner switches it, and the choice is saved with the plugin state, so with the host project.

## Current limitations

- To tell the host that a correction changed the project, the plugin moves a hidden parameter.
  Bitwig Studio then offers to save, but other hosts may not. When in doubt, save the project
  yourself.
- The pitch of a stereo take is read from the mix of its two channels, and both channels receive
  the same correction. That suits one voice recorded or processed in stereo, not two different
  sources on the left and on the right.
- The capture buffer holds five minutes and takes about 58 MB of memory per channel at 48 kHz.
- The transposition has been measured on synthetic signals and on two takes of one male voice, not
  judged by ear on many voices. On those takes, an octave below, 81 to 90 % of the frames of the
  notes are read at the wanted pitch, and the others mostly at the starts and ends of notes, where
  no pitch is read. The sound keeps a deeper dip between the pulses of the voice than a voice sung
  at that pitch (about 21 dB against 13 dB), so a full octave down still sounds processed. The
  timbre and the breath of such a passage are set by ear; their default values were chosen on a
  single voice. Such a passage takes about a tenth of its length to compute on the machine it was
  written on (8.5 s for a take of 99 s moved an octave down, analysis included). Towards an octave above, a
  few percent of the frames still come out with a trace of the original octave.
- A plugin cannot move the host's playhead. The playback cursor is therefore only moved with the
  mouse while the host is stopped, for listening from the plugin, which plays the take alone,
  without the other tracks.
- The tempo grid assumes a constant tempo and time signature. With tempo automation the lines drift
  away from the host's.
- The level display in the overview shows the take as recorded, not the shifted notes.
- One take at a time, 5 minutes at most.
- Each instance reserves the memory for the take as soon as it is loaded: about 58 MB per channel
  at 48 kHz, so about 115 MB on a stereo track.
- A take that was cleared stays in memory for **Undo** to bring it back: up to about 58 MB at 48 kHz
  for five minutes in mono, and three times as much in stereo (its two channels and their mix). It
  is freed by the next capture, by loading a project or by removing the plugin. Each split or merge
  kept in the history also holds a copy of the pitch and level curves of the take, which is small.
- All the instances of a project share one background thread for the analysis and the corrections:
  a correction asked for in one instance waits for the one being computed in another.
- The keyboard shortcuts need the plugin window to have the focus, and they have only been tried
  outside a host: whether the host keeps Space or Ctrl + Z for itself depends on the host.
- A take is one linear passage. When the transport jumps during the capture (a loop, a click in the
  timeline), the take ends there and is analysed as it is, and the top bar says so; capture again
  with the loop switched off to get more. A capture cut that way before it lasts a tenth of a second
  is ignored like any capture that short, and the top bar says that too. A move of the transport
  counts as a jump from two blocks or 20 ms on (`JUMP_SECONDS` in `src/capture.rs`), so that a host
  whose position is a little off does not end the take. This has not been tried in a host yet.
- A host that plays without telling the plugin where it is in the song gets its input back
  untouched: nothing can be captured or played back in its place without a position.
- Only Linux has been tried in a host. The Windows build is made and checked by the continuous
  integration only; macOS is not built.

## Development

### Code layout

| File | Role |
|---|---|
| `src/analysis.rs` | Pitch detection and note segmentation. Independent of the plugin, tested on its own. |
| `src/capture.rs` | Lock-free capture buffer and the state shared between threads. |
| `src/editor.rs` | Interface (egui). |
| `src/i18n.rs` | Interface texts, per language. |
| `src/grid.rs` | Tempo grid of the host: bars, beats, subdivisions, nearest line. |
| `src/shift.rs` | Transposition and time shifting of notes (TD-PSOLA), drift and vibrato, mixing with the take. |
| `src/tract.rs` | Linear prediction: resonances of the voice apart from its excitation, for large intervals downwards. |
| `src/scale.rs` | Scales and snapping a pitch to a scale. |
| `src/persist.rs` | Saving the take and the corrections in the plugin state. |
| `src/lib.rs` | The plugin: capture on the audio thread, analysis started as a background task. |
| `src/main.rs` | Standalone binary. |
| `xtask/` | nih-plug's tool that creates the CLAP and VST3 bundles. |
| `docs/` | User manuals (`MANUAL.md`, `MANUEL.fr.md`), their HTML build (`build-html.sh`, `manual.css`, `links.lua`, output in `html/`), logo (`logo.svg`, square `icon.svg`) and screenshots. |

The code is formatted with `cargo fmt` and kept free of `cargo clippy --all-targets` warnings.

Code comments, test messages and commit messages are written in English.

### How it works

- **Capture.** The audio thread writes into a preallocated buffer, with no lock and no allocation.
  When the take ends, it hands the analysis over to a background task.
- **Pitch.** The YIN algorithm (de Cheveigné and Kawahara, 2002). The difference function is
  computed by FFT, then normalised, and the period is refined by parabolic interpolation. A median
  filter removes isolated octave jumps.
- **Notes.** A note ends on a silence, when the pitch stays more than 0.75 semitone away from the
  note's mean for 40 ms, or on a marked dip in level (re-attack). Its pitch is the median of the
  curve, leaving out the attack and the end.
- **Transposition.** TD-PSOLA. The note is cut into two-period grains, taken at the same phase from
  one period to the next, then laid back closer together or further apart. The duration does not
  change and each grain keeps its shape, and with it its formants.
- **Joins.** Notes less than 100 ms apart, or with only a consonant between them, are processed in
  one go, so that the phase of the signal
  stays continuous from one to the next. Two notes transposed separately and then crossfaded would
  click. After the last note of a group, the corrected signal returns to the pitch and phase of the
  original within 60 ms, then a 10 ms fade hands back to it. As a consequence, an unmodified note
  inside a group is resynthesised too. It sounds identical but is not the same bit for bit.
- **Tied notes.** Two notes sung without a silence between them and moved by different intervals
  do not step from one interval to the other: the transposition glides over 40 ms centred on their
  boundary (`JOIN_GLIDE_SECONDS` in `src/shift.rs`), and never reaches further than a quarter of the
  way into the shorter note. The slide the voice made from one note to the next keeps its shape
  instead of being bent into a jump. Notes moved by the same interval are not affected.
- **Time shifting.** The offsets of the notes define a piecewise-linear map between the time of the
  take and the time heard (`TimeMap`). A moved note carries 50 ms before and after it, or less when
  the gap to its neighbour is too short to absorb the difference gently. The offset is absorbed
  further away, in a zone at least 80 ms long and twice the offset, where the map has a slope other
  than 1. PSOLA then takes each output grain from the place in the take the map points to, which
  stretches or shrinks the sound without changing its pitch. Where the take has no pitch
  (consonants, breaths), repeating grains at regular intervals would turn the noise into a metallic
  buzz, so those grains are read straight from the take and scattered around their source when the
  map stretches. A note that is moved without any change of pitch is laid back at the spacing its
  periods really had, so it comes out sample for sample and keeps every irregularity of the voice.
  Wherever the map is the identity for long enough, groups are separated and the original is left
  untouched.
- **Consonants.** Frames that are audible but have no pitch (consonants, breaths) are kept out of
  the stretching. Inside every stretched interval of the map, the vowels and the silences take the
  whole offset as long as that keeps them between 60% and 160% of their length. The zone that
  absorbs an offset reaches past the consonants it meets, by 250 ms at most, and two notes with only
  a consonant between them (under 300 ms) are tied, so that the notes give and the consonant travels
  as it is. Grain positions are kept in double precision, so an unvoiced passage that is not
  stretched comes out bit for bit, anywhere in the take.
- **Level and large intervals.** Grains laid closer together or further apart do not add up to the
  level of the take. The level of each retuned passage is therefore measured over a few periods and
  brought back to what it was. When a note goes down, its grains end up apart from each other. They
  are then left as windowed pulses, instead of being divided by the sum of the windows, which would
  bring back the periods of the take between them.
- **More than three semitones down.** Two-period grains laid an octave apart no longer overlap: the
  voice falls silent between two pulses and sounds like a robot. Below three semitones down, the
  take is therefore split by linear prediction (`src/tract.rs`) into the resonances of the mouth
  and throat and the signal that excites them. The prediction is smoothed over 110 Hz, so that the
  resonances do not lock onto the harmonics of the note. Only the excitation is cut into grains,
  with the marks placed on its pulses, read over a few neighbouring periods. The excitation laid
  at the new pitch then goes back through the resonances of the place it comes from, which ring on
  between the pulses as they do in a voice. The marks are then steadied against the noise of
  their reading: pulses that come a couple of samples early or late make a voice hoarse.
- **Breath of a voice taken far down.** Cut into grains with the pulses, the breath of the voice
  would stop between two of them, and a voice that falls silent between its pulses buzzes like a
  machine, most of all on held notes. What comes back in each period of the excitation (the mean
  of three periods in a row) is therefore told apart from the rest. Only the first is laid at the
  new pitch; the rest, the breath, is laid on its own in short grains taken a little before or
  after their place, so that what is left in it of the periods of the take is not heard as a
  pitch. It is laid 1.8 times louder than it was, the amount preferred by ear on a real take,
  which the Breath slider of each note multiplies by 0 to 2.
- **Timbre of a voice taken far down.** A voice that sings an octave lower comes from a longer
  throat. With the resonances left where they were, it is a small throat with slow vocal folds
  that is heard, which sounds like a hoarse old voice. Below three semitones down, the resonances
  therefore follow the pitch part of the way: an octave down, they come 25 % lower, the amount preferred by ear on a real take, which the Timbre
  slider of each note multiplies by 0 to 2. The response
  of the prediction filter is read at the moved frequencies and fitted again, once every 5 ms.
- **Drift and vibrato.** A note's curve is split into its central pitch, its drift (a 250 ms moving
  average applied twice) and its vibrato (the rest). Each part is scaled, and the transposition
  follows the resulting curve frame by frame.
- **Playback.** The audio thread replaces the input with the corrected take only within the ranges
  of the moved notes, and it never waits for a lock. A correction is computed on the background
  thread, not by the interface: until it is ready, the take is heard as it was before the change,
  and the toolbar says so when that lasts. The corrections asked for are computed one at a time,
  each with the edits as they are when its turn comes: during a gesture the steps in between are
  not all worked out, and a turn that finds nothing changed only puts the take back together from
  the groups of notes already computed.
- **Interface.** The window is drawn again while something moves (the playhead, a capture, a
  correction being computed, a gesture), when the take or its state changes, and twice a second
  otherwise, not on every frame.

The thresholds are constants at the top of `src/analysis.rs`.

### Tests

```sh
cargo test --lib
```

### Checking a recording offline

`examples/diagnose.rs` analyses a WAV file, quantizes it on a grid at the given tempo and prints,
note by note, the detected pitch, the time shift and how much the note is stretched. With a third
argument it also writes the result as a 32-bit float WAV file, with the channels of the source. A
fourth argument retunes the take instead of quantizing it: a number of semitones transposes it
whole, `snap` puts every note on the nearest semitone as "Correct all" does, and `zigzag` moves the
notes two semitones up and down in turn, to hear the joins between tied notes. It is the quickest way to see what the engine does
with a recording that sounds wrong.

```sh
cargo run --release --example diagnose -- voice.wav 110 out.wav
```

### Validation

The CLAP build passes [clap-validator](https://github.com/free-audio/clap-validator) except for the
tests named here. `state-invalid-random` feeds the plugin a megabyte of random bytes as its state.
nih-plug reads the length announced at the start of the state and tries to allocate that much
memory, so the process aborts. The fault is in the framework and only shows with a damaged project
file. The three `state-reproducibility-*` tests are left out too: since July 2026 the validator
wants a parameter rescan after a state is loaded, which nih-plug does not ask for.

```sh
clap-validator validate target/bundled/Tessiture.clap --only-failed \
  --exclude 'state-(invalid-random|reproducibility)'
```

### Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request. On Linux x86-64 it checks the
formatting and the lints, runs the tests, bundles the plugins, validates the CLAP build with
clap-validator and uploads an archive with both plugins, the installation script, the licence,
the READMEs and the HTML manuals. On Windows x86-64 it runs the tests, bundles, validates and
uploads a zip archive, which holds `install.bat`: double-clicking it copies the CLAP plugin to
`%LOCALAPPDATA%\Programs\Common\CLAP`, the folder of the current user, without administrator
rights (`install.bat vst3` for the VST3 plugin, `install.bat uninstall` to remove both). **Nobody
has run the Windows build in a host, and that script has never been run on a Windows machine.**
Pushing a tag such as `v0.1.0`, which must match the version in `Cargo.toml`, also publishes a
release with these archives and their checksums. The Linux build decides: if Windows fails, the
release goes out without its archive. macOS is not built.

```sh
git tag v0.1.0
git push origin v0.1.0
```

### Working on the interface without a host

The standalone binary reads an environment variable to start in a given state:

```sh
TESSITURE_DEMO=1     cargo run -- -b dummy   # synthetic melody, already analysed
TESSITURE_DEMO=arm   cargo run -- -b dummy   # take armed, capture running
TESSITURE_DEMO=empty cargo run -- -b dummy   # no take
TESSITURE_DEMO=edit  cargo run -- -b dummy   # moved notes, A minor scale
TESSITURE_DEMO=low   cargo run -- -b dummy   # take an octave down, transport stopped
TESSITURE_DEMO=listen cargo run -- -b dummy  # the same, being played from the plugin
TESSITURE_NO_HOVER=1 …                       # ignore the mouse pointer, for screenshots
```

Without `-b dummy`, it connects to JACK or ALSA.

### Translating

All interface texts live in `src/i18n.rs`, one `Strings` structure per language. To add a language,
add a variant in `Lang`, its code in `ALL`, `code()` and `strings()`, then a translated copy of the
structure. The compiler rejects an incomplete translation. To try a language without changing the
system's:

```sh
LC_ALL=fr_FR.UTF-8 TESSITURE_DEMO=1 cargo run -- -b dummy
```

The documentation lives in two files that must be kept in sync: `README.md` (English) and
`README.fr.md` (French).

### To do

Before a first release:

- Fill in the project URL and the contact in `src/lib.rs` (`URL`, `EMAIL`). The vendor (`r3dlight`)
  and the CLAP identifier (`org.r3dlight.tessiture`) are set. The identifier must not change any
  more, or existing projects will no longer find the plugin.
- Try the plugin in several hosts, and try the VST3 build, which nobody has loaded yet.
- Tune the detection thresholds and listen to the corrections on more voices. So far the quality has
  been measured on synthetic signals and on two takes of one male voice.

Ideas for later:

- Follow tempo and time-signature changes in the grid.
- Show the shifted notes in the level display of the overview.
- Export the corrected take as a WAV file from the plugin.
- Select several notes, and move the boundaries of a note.
- Read the pitch with a probabilistic tracker (pYIN) to hold on to breathy and low notes.
- Notice that the audio under a take changed since it was captured.

## Licence

Tessiture is distributed under the **GPL version 3 or later**. The text is in [LICENSE](LICENSE).
This choice follows from the VST3 export, because the VST3 bindings used by nih-plug are under the
GPLv3.

## Acknowledgements

- [nih-plug](https://github.com/robbert-vdh/nih-plug) by Robbert van der Helm, for the plugin
  framework and the CLAP and VST3 export.
- [egui](https://github.com/emilk/egui) and
  [egui-baseview](https://github.com/BillyDM/egui-baseview) for the interface.
- [RustFFT](https://github.com/ejmahler/RustFFT) and [realfft](https://github.com/HEnquist/realfft)
  for the Fourier transforms.
- A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency estimator for speech and music",
  *Journal of the Acoustical Society of America*, 2002.
