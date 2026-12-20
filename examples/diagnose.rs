//! Offline check of a recording: analyses a WAV file, shifts every note onto a tempo grid and
//! reports what the engine would do. Usage: diagnose <in.wav> <bpm> [out.wav] [semitones|snap|zigzag]
//!
//! With `semitones`, the whole take is transposed instead of being put on the grid, and the pitch
//! heard in the result is compared with the take's. With `snap`, every note goes to the nearest
//! semitone, as "Correct all" does; with `zigzag`, the notes go two semitones up and down in turn,
//! which makes the joins between tied notes easy to hear.
use std::{env, fs};
use tessiture::analysis::analyze_channels;
use tessiture::capture::quantize_offsets;
use tessiture::grid::Tempo;
use tessiture::shift::{self, NoteEdit};

/// The channels of a WAV file (the first two at most) and its sample rate.
fn read_wav(path: &str) -> (Vec<Vec<f32>>, f32) {
    let bytes = fs::read(path).expect("cannot read the file");
    let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]) as usize;
    let u32_at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
    let (mut format, mut channels, mut rate, mut bits) = (1, 1, 48_000, 16);
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let (id, size) = (&bytes[at..at + 4], u32_at(at + 4));
        let body = at + 8;
        if id == b"fmt " {
            format = u16_at(body);
            channels = u16_at(body + 2);
            rate = u32_at(body + 4);
            bits = u16_at(body + 14);
            if format == 0xFFFE {
                format = u16_at(body + 24);
            }
        } else if id == b"data" {
            let end = (body + size).min(bytes.len());
            let width = bits / 8;
            let mut samples = vec![Vec::new(); channels.min(2)];
            for frame in bytes[body..end].chunks_exact(width * channels) {
                for (channel, sample) in samples.iter_mut().zip(frame.chunks_exact(width)) {
                    channel.push(match (format, bits) {
                        (1, 16) => i16::from_le_bytes([sample[0], sample[1]]) as f32 / 32768.0,
                        (1, 24) => (i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8) as f32 / 8_388_608.0,
                        (1, 32) => i32::from_le_bytes(sample.try_into().unwrap()) as f32 / 2_147_483_648.0,
                        (3, 32) => f32::from_le_bytes(sample.try_into().unwrap()),
                        other => panic!("unsupported format {other:?}"),
                    });
                }
            }
            println!(
                "{path}: format {format}, {channels} ch, {rate} Hz, {bits} bits, {:.1} s",
                samples[0].len() as f32 / rate as f32
            );
            return (samples, rate as f32);
        }
        at = body + size + (size & 1);
    }
    panic!("no data chunk");
}

/// Writes the channels as 32-bit floats, so that nothing is lost on the way out.
fn write_wav(path: &str, channels: &[Vec<f32>], rate: f32) {
    let mut out = Vec::new();
    let count = channels.len() as u32;
    let data = channels[0].len() as u32 * count * 4;
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(3u16.to_le_bytes());
    out.extend((count as u16).to_le_bytes());
    out.extend((rate as u32).to_le_bytes());
    out.extend((rate as u32 * count * 4).to_le_bytes());
    out.extend((count as u16 * 4).to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for index in 0..channels[0].len() {
        for channel in channels {
            out.extend(channel[index].to_le_bytes());
        }
    }
    fs::write(path, out).expect("cannot write the file");
}

/// How deep the level dips between two pulses of the voice, in dB: the level over one millisecond
/// is followed through each 30 ms frame, and the gap between its highest and lowest points is
/// taken; the result is the median over the loud frames. A sung vowel rings from one pulse to the
/// next and stays within a few dB; separate bursts, which sound like a robot, dip much deeper.
fn ripple_db(signal: &[f32], rate: f32) -> f32 {
    let (window, step, frame) = (
        (rate * 0.001) as usize,
        (rate * 0.00025) as usize,
        (rate * 0.03) as usize,
    );
    let level = |from: usize| -> f32 {
        let sum: f32 = signal[from..from + window].iter().map(|sample| sample * sample).sum();
        (sum / window as f32).sqrt()
    };
    let frames: Vec<(f32, f32)> = (0..signal.len().saturating_sub(frame + window))
        .step_by(frame)
        .map(|start| {
            let levels: Vec<f32> = (start..start + frame).step_by(step.max(1)).map(level).collect();
            let (high, low) = levels.iter().fold((0.0f32, f32::MAX), |(high, low), &level| {
                (high.max(level), low.min(level))
            });
            (high, 20.0 * (high / low.max(1.0e-9)).log10())
        })
        .collect();
    let loudest = frames.iter().fold(0.0f32, |loudest, &(high, _)| loudest.max(high));
    let mut ripples: Vec<f32> = frames
        .iter()
        .filter(|&&(high, _)| high > 0.2 * loudest)
        .map(|&(_, ripple)| ripple)
        .collect();
    ripples.sort_by(f32::total_cmp);
    ripples.get(ripples.len() / 2).copied().unwrap_or(0.0)
}

/// How hoarse a voice is, over the frames of its notes: `pitch` gives the pitch of each frame in
/// hertz (zero where there is none). Returns the median and the worst tenth of how much one period
/// looks like the next (1 for a perfectly steady voice), then the median change of length
/// (jitter) and of level (shimmer) from one period to the next, in percent.
fn hoarseness(signal: &[f32], rate: f32, hop: usize, pitch: &[f32]) -> (f32, f32, f32, f32) {
    let (mut alike, mut jitter, mut shimmer) = (Vec::new(), Vec::new(), Vec::new());
    for (frame, &hz) in pitch.iter().enumerate() {
        if hz.is_nan() || hz <= 0.0 {
            continue;
        }
        let period = rate / hz;
        let start = frame * hop;
        if start + (3.4 * period) as usize + 2 >= signal.len() {
            continue;
        }
        // The lag at which the stretch starting at `from` is most like the one after it.
        let best = |from: usize| -> (f32, f32) {
            let length = period as usize;
            let (low, high) = ((0.9 * period) as usize, (1.1 * period) as usize + 1);
            let mut found = (f32::MIN, period);
            for lag in low..=high {
                let (mut dot, mut a, mut b) = (0.0f32, 0.0f32, 0.0f32);
                for i in 0..length {
                    let (x, y) = (signal[from + i], signal[from + lag + i]);
                    dot += x * y;
                    a += x * x;
                    b += y * y;
                }
                let score = dot / (a * b).sqrt().max(1.0e-12);
                if score > found.0 {
                    found = (score, lag as f32);
                }
            }
            found
        };
        let (first, lag) = best(start);
        let (_, next) = best(start + lag as usize);
        let energy = |from: usize| -> f32 { signal[from..from + period as usize].iter().map(|x| x * x).sum() };
        let (a, b) = (energy(start).sqrt(), energy(start + lag as usize).sqrt());
        alike.push(first);
        jitter.push(100.0 * (next - lag).abs() / period);
        shimmer.push(100.0 * (a - b).abs() / (0.5 * (a + b)).max(1.0e-12));
    }
    let at = |values: &mut Vec<f32>, share: f32| -> f32 {
        values.sort_by(f32::total_cmp);
        values
            .get((values.len() as f32 * share) as usize)
            .copied()
            .unwrap_or(f32::NAN)
    };
    (
        at(&mut alike, 0.5),
        at(&mut alike, 0.1),
        at(&mut jitter, 0.5),
        at(&mut shimmer, 0.5),
    )
}

/// The channels mixed into one.
fn mono(channels: &[Vec<f32>]) -> Vec<f32> {
    (0..channels[0].len())
        .map(|i| channels.iter().map(|channel| channel[i]).sum::<f32>() / channels.len() as f32)
        .collect()
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let (channels, rate) = read_wav(&args[1]);
    println!(
        "level dip between pulses in the take: {:.1} dB",
        ripple_db(&mono(&channels), rate)
    );
    let bpm: f64 = args[2].parse().unwrap();
    let analysis = analyze_channels(channels, rate, 0);
    println!("{} take", if analysis.stereo.is_some() { "stereo" } else { "mono" });
    let hz = |midi: f32| 440.0 * 2.0f32.powf((midi - 69.0) / 12.0);

    let voiced = analysis.pitch.iter().filter(|p| !p.is_nan()).count();
    println!(
        "{} notes, {} frames, {} voiced",
        analysis.notes.len(),
        analysis.pitch.len(),
        voiced
    );
    let mut holes = 0;
    let mut jumps = 0;
    let mut frames = 0;
    for note in &analysis.notes {
        let curve = &analysis.pitch[note.start..note.end];
        frames += curve.len();
        holes += curve.iter().filter(|p| p.is_nan()).count();
        jumps += curve.windows(2).filter(|w| (w[1] - w[0]).abs() > 5.0).count();
    }
    println!("inside notes: {frames} frames, {holes} unvoiced, {jumps} jumps of more than 5 semitones");
    let mut pitches: Vec<f32> = analysis.notes.iter().map(|n| n.pitch).collect();
    pitches.sort_by(f32::total_cmp);
    if !pitches.is_empty() {
        println!(
            "note pitches: {:.0} Hz .. {:.0} Hz, median {:.0} Hz",
            hz(pitches[0]),
            hz(pitches[pitches.len() - 1]),
            hz(pitches[pitches.len() / 2])
        );
    }
    // Voiced frames that belong to no note, and unvoiced runs shorter than 30 ms between voiced frames.
    let mut in_note = vec![false; analysis.pitch.len()];
    for note in &analysis.notes {
        in_note[note.start..note.end].fill(true);
    }
    let stray = (0..analysis.pitch.len())
        .filter(|&i| !in_note[i] && !analysis.pitch[i].is_nan())
        .count();
    println!("voiced frames outside notes: {stray}");

    let grid = Tempo {
        bpm,
        anchor: 0.0,
        bar: 4.0,
    };
    let step = 0.25;
    let offsets = quantize_offsets(&analysis, &vec![0.0; analysis.notes.len()], grid, step, 1.0);
    let mode = args.get(4).map(String::as_str);
    let transpose: Option<f32> = mode
        .filter(|mode| !matches!(*mode, "snap" | "zigzag"))
        .map(|semitones| semitones.parse().expect("semitones must be a number, snap or zigzag"));
    let retuned = |shift: &dyn Fn(usize, f32) -> f32| -> Vec<NoteEdit> {
        analysis
            .notes
            .iter()
            .enumerate()
            .map(|(index, note)| NoteEdit {
                shift: shift(index, note.pitch),
                ..NoteEdit::NONE
            })
            .collect()
    };
    let edits: Vec<NoteEdit> = match (mode, transpose) {
        (_, Some(shift)) => retuned(&|_, _| shift),
        (Some("snap"), _) => retuned(&|_, pitch| pitch.round() - pitch),
        (Some("zigzag"), _) => retuned(&|index, _| if index % 2 == 0 { 2.0 } else { -2.0 }),
        _ => offsets
            .iter()
            .map(|&time| NoteEdit { time, ..NoteEdit::NONE })
            .collect(),
    };
    let plan = shift::plan(&analysis, &edits);
    println!("{} groups", plan.groups.len());
    for (index, note) in analysis.notes.iter().enumerate() {
        let (from, to) = shift::note_span(&analysis, note);
        let length = (to - from) as f64;
        let heard = plan.map.forward(to as f64) - plan.map.forward(from as f64);
        let gap = analysis
            .notes
            .get(index + 1)
            .map(|next| analysis.frame_time(next.start) - analysis.frame_time(note.end));
        let inside = &analysis.pitch[note.start..note.end];
        println!(
            "note {index:3}: {:6.2} s, {:4.0} ms, {:5.1} Hz, shift {:+5.2}, move {:+4.0} ms, stretch {:.2}, unvoiced {:2}, gap after {:?} ms",
            analysis.frame_time(note.start),
            length / rate as f64 * 1000.0,
            hz(note.pitch),
            edits[index].shift,
            edits[index].time * 1000.0,
            heard / length,
            inside.iter().filter(|p| p.is_nan()).count(),
            gap.map(|g| (g * 1000.0).round()),
        );
    }
    if let Some(path) = args.get(3) {
        let segments: Vec<shift::Segment> = plan
            .groups
            .iter()
            .map(|g| shift::render_group(&analysis, g, &edits, &plan.map))
            .collect();
        let (wet, ranges) = shift::mix(&analysis, &segments.iter().collect::<Vec<_>>());
        let mut out: Vec<Vec<f32>> = analysis.channels().into_iter().map(<[f32]>::to_vec).collect();
        for (from, to) in ranges {
            for (out, wet) in out.iter_mut().zip(&wet) {
                out[from..to].copy_from_slice(&wet[from..to]);
            }
        }
        write_wav(path, &out, rate);
        println!("written {path}");
        if let Some(shift) = transpose {
            println!(
                "level dip between pulses in the result: {:.1} dB",
                ripple_db(&mono(&out), rate)
            );
            // How steady the voice is from one period to the next, before and after.
            let mut wanted = vec![0.0f32; analysis.pitch.len()];
            let mut sung = vec![0.0f32; analysis.pitch.len()];
            for note in &analysis.notes {
                for frame in note.start..note.end {
                    if !analysis.pitch[frame].is_nan() {
                        sung[frame] = hz(analysis.pitch[frame]);
                        wanted[frame] = hz(analysis.pitch[frame] + shift);
                    }
                }
            }
            for (name, signal, pitch) in [
                (
                    "take",
                    mono(&analysis.channels().into_iter().map(<[f32]>::to_vec).collect::<Vec<_>>()),
                    &sung,
                ),
                ("result", mono(&out), &wanted),
            ] {
                let (alike, worst, jitter, shimmer) = hoarseness(&signal, rate, analysis.hop, pitch);
                println!(
                    "steadiness of the {name}: one period is like the next at {alike:.3} (worst tenth {worst:.3}), jitter {jitter:.2} %, shimmer {shimmer:.1} %"
                );
            }
            // What the analysis hears in the result, against what it heard in the take.
            let heard = analyze_channels(out, rate, 0);
            let median = |notes: &[tessiture::analysis::Note]| {
                let mut pitches: Vec<f32> = notes.iter().map(|note| note.pitch).collect();
                pitches.sort_by(f32::total_cmp);
                pitches.get(pitches.len() / 2).copied().unwrap_or(f32::NAN)
            };
            // Frame by frame inside the notes: where the pitch landed.
            let (mut there, mut stayed, mut elsewhere, mut lost) = (0, 0, 0, 0);
            for note in &analysis.notes {
                let frames = note.start..note.end;
                for (frame, &was) in frames.clone().zip(&analysis.pitch[frames]) {
                    let is = heard.pitch.get(frame).copied().unwrap_or(f32::NAN);
                    if was.is_nan() {
                        continue;
                    }
                    match is - was {
                        moved if moved.is_nan() => lost += 1,
                        moved if (moved - shift).abs() < 1.0 => there += 1,
                        moved if moved.abs() < 1.0 => stayed += 1,
                        _ => elsewhere += 1,
                    }
                }
            }
            let total = (there + stayed + elsewhere + lost).max(1) as f32 / 100.0;
            println!(
                "frames of the notes: {:.1} % at the wanted pitch, {:.1} % still at the pitch of the take, {:.1} % elsewhere, {:.1} % without a pitch",
                there as f32 / total,
                stayed as f32 / total,
                elsewhere as f32 / total,
                lost as f32 / total
            );
            println!(
                "transposed by {shift:+} semitones: {} notes heard for {} in the take, median pitch moved by {:+.2} semitones",
                heard.notes.len(),
                analysis.notes.len(),
                median(&heard.notes) - median(&analysis.notes)
            );
        }
    }
}
