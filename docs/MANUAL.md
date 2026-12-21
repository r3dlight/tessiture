<img src="logo.svg" alt="Tessiture" width="230">

# Tessiture user manual

*[Version française](MANUEL.fr.md)*

Tessiture is a pitch-correction plugin for a voice or an instrument that plays one note at a time.
It records a passage of the track, finds the notes in it and shows them in a piano roll. You then
move them with the mouse, in pitch and in time, and the track plays back corrected.

![The Tessiture interface with an analysed take](tessiture.png)

This manual covers how to use the plugin. To install it, or to build it, see the
[README](https://github.com/r3dlight/tessiture#installation).

## Contents

1. [In five minutes](#in-five-minutes)
2. [The window](#the-window)
3. [Capturing a take](#capturing-a-take)
4. [Reading the piano roll](#reading-the-piano-roll)
5. [Correcting pitch](#correcting-pitch)
6. [Drift and vibrato](#drift-and-vibrato)
7. [Moving notes in time](#moving-notes-in-time)
8. [Splitting and merging notes](#splitting-and-merging-notes)
9. [Listening, comparing, undoing](#listening-comparing-undoing)
10. [Getting a corrected track](#getting-a-corrected-track)
11. [Saving](#saving)
12. [Moving around the view](#moving-around-the-view)
13. [Gesture cheat sheet](#gesture-cheat-sheet)
14. [Tips for a natural result](#tips-for-a-natural-result)
15. [Frequently asked questions](#frequently-asked-questions)
16. [Compatible hosts and systems](#compatible-hosts-and-systems)
17. [Known limitations](#known-limitations)

## In five minutes

1. Put Tessiture on the vocal track and open its window.
2. Click **Capture**, then start playback over the passage to correct.
3. Stop playback. The notes appear, coloured by how in tune they are.
4. Choose the scale of the song in the two lists on the left, then click **Correct all**, or drag
   the notes one by one.
5. Play the same passage again to hear the corrected version.
6. Save the project. The take and the corrections are stored with it.

## The window

From top to bottom:

- **Top bar.** **Capture**, **Clear**, **Undo**, **Redo**, **Original**, **Transpose**, the state of the take (number of
  notes, length, or "Computing the correction…" while a change is still being worked out and the
  previous version is the one heard), then the zoom buttons **-** and **+**, **Show all** and the language switch
  (**FR** / **EN**).
- **Edit bar.** The scale (two lists, root and type), **Correct all** for pitch, **Quantize** for
  timing, each with its strength in percent, then the **Listen** button and the position of the
  playback cursor in the take.
- **Note bar.** The note being acted on (or "All notes") and its four sliders: **Drift**,
  **Vibrato**, **Timbre** and **Breath**.
- **Piano roll.** The keyboard on the left, the time ruler at the top with the playback cursor, the
  notes in the middle.
- **Overview.** The whole take in miniature. The frame shows the visible part.
- **Help bar.** The colour legend on the left, and on the right the pointer position or a reminder
  of the available gestures.

Resize the window by dragging the grip of three rows of dots in its bottom-right corner; the pointer turns into a double arrow there. The borders of the host's window do not resize it. The size you choose is saved with the project.

## Capturing a take

Tessiture does not read the clips of the project directly. It records what goes through the track
during playback.

1. Click **Capture**. The button turns red and the take is armed.
2. Start the host's playback over the passage you want. The waveform scrolls during the capture.
3. Stop playback, or click **Stop**. The analysis starts and the notes appear.

The take also ends by itself if the host's playhead jumps while it is being captured, at the end of
a loop for instance: a take is one passage played straight through. The top bar then says "Take
ended at a transport jump" for a few seconds. Switch the loop off, or capture again, to get a
longer one. If the jump comes before the capture has lasted a tenth of a second, nothing is kept
of it, the take you had stays, and the top bar says "Transport jump: capture too short, ignored".
This detection has not been tried in a host yet: if a capture ends for no reason, please report it.

Good to know:

- A take lasts five minutes at most.
- A new capture replaces the previous one, along with its corrections, and cannot be undone. A
  capture shorter than a tenth of a second, started by mistake, is ignored: the take stays.
- **Clear** discards the take and everything done to it. **Undo** brings it all back, as long as
  no other take was captured since. Until then the cleared take stays in memory.
- The take is tied to its position in the song. If you move or edit the clip afterwards, capture
  again.
- Put Tessiture before the track's effects (reverb, delay), because it needs the driest possible
  sound to find the notes.

## Reading the piano roll

Each note is drawn at its exact pitch, so a slightly flat note sits slightly below its line.

- **Thickness** follows the level.
- **Colour** shows the distance to the nearest exact note:
  - green: in tune (less than about 8 cents)
  - amber: slightly off (around 25 cents)
  - red: out of tune (40 cents and more)
- **The white curve** shows the pitch at every instant, as it will be heard, vibrato and slides
  included.
- **The grey outline** marks the original place of a note you have moved.
- **The tooltip**, when hovering a note, gives its name, its offset in cents, its length and the
  moves you applied to it.
- **The blue line** is the host's playhead.

Note names follow Bitwig's convention, where middle C is **C3**.

## Correcting pitch

### Choosing the scale

The two lists on the left of the edit bar set the root and the type of scale: chromatic, major,
minor, harmonic minor, major or minor pentatonic. The notes of the scale are lighter in the grid,
and every automatic correction aims at those notes. With **Chromatic**, every semitone is allowed.

### Correcting everything at once

**Correct all** snaps every note to the nearest note of the scale. It is a good starting point.
Listen afterwards and fix by hand the notes that did not land where they should.

The percentage next to the button sets how far the correction goes. At 100% each note lands exactly
on the note of the scale. At 50% it goes halfway, which leaves some of the singer's intonation and
often sounds more natural. Drag the number to change it, or double-click it to type a value. Each
click starts from where the notes are now, so clicking twice at 50% brings them three quarters of
the way.

### Correcting note by note

| Gesture | Effect |
|---|---|
| Drag a note up or down | Transpose it, landing on an exact note of the scale |
| Alt + drag | Fine tuning, without snapping |
| Double-click a note | Snap it to the nearest note of the scale |
| Right-click, **Snap to the scale** | The same, from the menu |
| Right-click, **Restore the original** | Undo everything done to this note |

### Hearing a note

While the transport is stopped, pressing the mouse button on a note plays it alone, as it sounds
with its corrections. While you drag it up or down, it is played again at each new pitch, so you
can choose by ear. At most two seconds of a long note are played. Clicking empty space silences it,
and so does starting the transport, since the note is then heard in its place in the song.

A note can be moved by one octave at most. Transposition keeps the note's length and its timbre, so
the voice does not turn "chipmunk" as it goes up.

### Transposing the whole take

The **Transpose** button of the top bar opens a menu: **+1 octave**, **−1 octave**,
**+1 semitone**, **−1 semitone**. Every note moves together, and each one keeps the correction it
already had. Each choice is undone with one click on **Undo**, and several semitones are reached by
opening the menu again.

A choice is greyed out when it would take a note too far: a note never goes further than an octave
and a semitone from its original pitch. Breaths and unpitched consonants stay as they are.

Downwards, a full octave holds its pitch but can still sound processed: the **Timbre** and
**Breath** sliders are there to adjust it by ear (see below). Upwards, an octave may leave a trace
of the original octave here and there (see the known limits).

## Drift and vibrato

A sung note is never a straight line. Tessiture separates three things in its curve: its central
pitch, its **drift** (the note slowly rising or falling) and its **vibrato** (the fast wobble). The
two sliders set how much of the last two is kept. At **100%** the note stays as it was sung, and at
**0%** the drift or the vibrato disappears.

The sliders act on the selected note (click it), or on **all notes** when none is selected (click
empty space to deselect). The white curve shows the result before you even listen.

### Timbre and breath of a note taken far down

A voice moved more than three semitones down only sounds natural if two things follow it: its
timbre and its breath. Two sliders set them, from **0%** to **200%**. At **100%** they are at the
default setting, chosen by ear on a real voice.

- **Timbre.** How far the resonances of the voice go down with the note. Towards **0%** the voice
  keeps its original, thinner timbre, and can sound like an old, hoarse voice. Towards **200%** it
  gets darker and larger.
- **Breath.** How much breath is left between the pulses of the voice. Towards **0%** the sound is
  cleaner but more synthetic, most of all on held notes. Towards **200%** the voice is breathier.

Like the other two, these sliders act on the selected note, or on all notes when none is selected.
They are greyed out as long as none of those notes is moved more than three semitones down: on the
others they would not be heard. The result is computed when you release the slider, and can take a
few seconds on a long take.

## Moving notes in time

Dragging a note **left or right** moves it earlier or later, by half a second at most.

- A drag is either a transposition or a time shift, and its first movement decides which. A note
  does not slip in time while you tune it, or change pitch while you move it.
- A note surrounded by silence moves whole and keeps its length. The silence around it stretches or
  shrinks.
- Notes that touch share their boundaries. A note inside a phrase also moves whole, and one
  neighbour gets longer while the other gets shorter.
- Consonants and breaths are not stretched. They travel with the notes, and the vowels and the
  silences give instead.
- The tooltip says "earlier by" or "later by" so many milliseconds.

### The tempo grid

As soon as the host has passed on its tempo, the ruler at the top counts **bars**, and the vertical
lines follow bars, beats and their subdivisions. While dragging, the start of the note lands on the
nearest line, or back where it was sung if that is closer. The line the note sits on lights up in
blue.

- The grid gets finer as you zoom in, down to the sixteenth note, so zoom in to place notes more
  precisely.
- Hold **Alt** to place the note freely, without snapping.
- Until the host has given its tempo, the ruler stays in seconds and there is no snapping.

### Quantizing everything at once

**Quantize** puts the start of every note on the nearest line of the grid currently displayed.
Choose the zoom first, since it sets how fine the grid is.

- The percentage next to the button sets how far the notes go. At 100% each start lands on its line.
  At 50% it goes halfway, so the timing gets tighter but stays human, which is often the better
  choice on a voice.
- A note more than half a second away from any line is left where it is.
- Inside a phrase sung in one breath, a note never gains or loses more than a fifth of its length. A
  short passing note therefore follows its neighbours instead of jumping to a line of its own, which
  would crush it or draw it out and sound robotic. Some notes of a phrase may then land near their
  line, not exactly on it. Drag them by hand if you want them closer.
- **Undo** reverts the whole operation, and each note can still be moved by hand afterwards.

## Splitting and merging notes

The detection sometimes gets it wrong. Two slurred notes are seen as one, or a held note is cut in
two. The **right-click** menu of a note fixes this.

- **Split here** cuts the note where you clicked. Each half keeps the note's settings and then moves
  on its own.
- **Merge with the previous note** / **with the next note** joins two notes less than 150 ms apart.
  The resulting note takes the pitch of the longer of the two.

Splitting or merging does not change the sound until you move something.

## Listening, comparing, undoing

- **Listening in the song.** Play the captured passage again in the host. Tessiture replaces the
  sound of the track with the corrected version, only where notes were changed. The rest passes
  through untouched. The playback cursor then follows the host's playhead.
- **Listening from the plugin.** While the host is stopped, the **Listen** button plays the take
  alone from the playback cursor, without starting anything in the host, and **Stop** interrupts
  it and leaves the cursor in place. To go back or ahead, click or drag in the time ruler at the
  top of the piano roll: the cursor goes there, and the sound follows it if it is playing. A
  double-click in the ruler plays from that point. A correction made while listening is heard as
  soon as it is computed, without losing the place. Starting the host stops this playback. A
  plugin cannot move the host's playhead: while the host plays, it leads, and the ruler moves
  nothing.
- **Original.** While this button is lit, you hear the take without the corrections. It is there for
  comparing, so remember to switch it off.
- **Undo** reverts the last change, including a split, a merge, a "Correct all" or a **Clear**.
  You can undo several times in a row: the last hundred changes are kept.
- **Redo** does again what was just undone, until you change something else.

## Getting a corrected track

Tessiture corrects during playback. To freeze the result into an audio file, bounce the track in the
host, taking the signal **after** the devices.

In Bitwig Studio, use a "Pre-Fader" or "Post-Fader" bounce (not "Pre-FX"), or "Bounce in Place".
Check three things before bouncing:

- The bounce covers the captured passage, at the same position.
- The **Original** button is off.
- The capture is not armed.

## Saving

The take and all the corrections are stored in the host's project, every time the project is saved,
and restored when it is reopened. Each instance of the plugin keeps its own take, so you can put one
on every track.

- Tessiture tells the host that the project changed after each correction, but whether the host then
  offers to save depends on the host. When in doubt, **save it yourself** after working.
- The take is kept exactly as the track delivered it, mono or stereo. It uses about 8 MB per minute
  in the project for a mono source, and up to twice that for a stereo one.
- If the project is reopened at another sample rate, the take is dropped and has to be captured
  again.

## Moving around the view

| Gesture | Effect |
|---|---|
| Wheel | Scroll in pitch |
| Shift + wheel | Scroll in time |
| Ctrl + wheel | Zoom in time, around the pointer |
| Ctrl + Shift + wheel | Zoom in pitch |
| Drag empty space | Pan the view |
| Double-click empty space, or **Show all** | Fit the whole take |
| **-** and **+** buttons | Zoom out and in on time |
| Click or drag in the overview | Go there |

## Gesture cheat sheet

| On a note | Effect |
|---|---|
| Click | Select (for the Drift, Vibrato, Timbre and Breath sliders) |
| Drag up or down | Transpose, snapping to the scale |
| Drag left or right | Move earlier or later, snapping to the tempo grid |
| Alt + drag | The same gesture, without snapping |
| Double-click | Snap to the scale |
| Right-click | Menu: split, merge, snap, restore the original |

| In the time ruler | Effect |
|---|---|
| Click or drag | Place the playback cursor; while listening, the sound follows it |
| Double-click | Listen to the take from that point |

| On the keyboard | Effect |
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

## Tips for a natural result

- **Correct little.** A green note does not need touching. Start with the red ones.
- **Keep some vibrato and drift.** Both sliders at 0% give a perfectly straight note, with a "robot"
  effect. Go down in steps (70%, 50%) and listen.
- **Prefer small intervals.** Tessiture is made to rescue a slightly wrong note, not to rewrite a
  melody. Beyond two or three semitones the sound degrades.
- **Check the segmentation before correcting.** A badly cut note corrects badly, so split or merge
  first and transpose afterwards.
- **Shift in small amounts.** A few tens of milliseconds are usually enough to put a note back in
  place.
- **Tied notes stay tied.** When two notes sung in one breath are moved by different amounts, the
  correction slides from one to the other in about 40 ms around their boundary instead of jumping,
  so the way the voice went from one note to the next is kept.
- **Compare often** with the **Original** button.

## Frequently asked questions

**I cannot hear my corrections.** Check that **Original** is off, that playback goes over the
captured passage, and that the clip has not been moved since the capture.

**No notes appear after the capture.** The capture only starts with the host's playback, and there
must be signal on the track at that point. Polyphonic material (chords, several voices) is not
recognised.

**The notes are badly cut.** Use **Split here** and **Merge** in the right-click menu.

**The ruler shows seconds, not bars.** The host has not given its tempo to the plugin yet. Start
playback for a moment.

**The grid lines do not match the host's.** The grid assumes a constant tempo and time signature
over the take and does not follow tempo automation.

**Can I use it on several tracks?** Yes. Each instance of the plugin has its own take and its own
corrections, all saved with the project.

**How do I change the language?** With the **FR** / **EN** button at the top right. The choice is
saved with the project.

## Compatible hosts and systems

Tessiture is a CLAP and VST3 plugin, so in principle it runs in any host that loads one of these
formats. **Only the CLAP build in Bitwig Studio on Linux has actually been tried**. Everything else
below follows from the formats each host accepts and still has to be checked. Reports are welcome.

**Operating systems**

- **Linux x86-64** is the only system tested. X11 or XWayland is required.
- **Windows and macOS** are supported by the framework the plugin is built on (nih-plug), and the
  code has nothing specific to Linux, but it has never been built or run there. It has to be
  compiled on each system. On macOS the plugin also has to be signed to load without a warning.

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

## Known limitations

- One note at a time, so no chords and no polyphony.
- The detection range is about 65 Hz to 1100 Hz (from the low C of a bass to a soprano's high C).
- The pitch of a stereo take is read from the mix of its two channels, and both channels receive
  the same correction. That suits one voice in stereo, not two different sources left and right.
- The overview shows the waveform of the original take, not of the shifted notes.
- Moving a note up by close to an octave can leave a trace of the original octave. Down to an
  octave below, the pitch and the level hold, but a full octave can still sound processed.
- The plugin is young, and the quality of the correction has mostly been measured on synthetic
  sounds and on one voice. Feedback on other voices is welcome.
