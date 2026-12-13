//! Standard MIDI file (.mid) export and import.
//!
//! Implements SMF format 1 reading and writing without external MIDI crates.
//! All multi-byte integers are big-endian per the MIDI file specification.

use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::constants::*;
use crate::engine::{ExportClock, ExportLength, TrackerEngine, TrackerEvent};
use crate::tracker::{Cell, Fx, FxCmd, Note, NoteValue, Pattern, Song, TempoPoint};
use crate::types::{ChannelConfig, Instrument};

/// Events collected during MIDI import
#[derive(Debug, Clone)]
#[allow(dead_code)]
enum ImportEvent {
    NoteOn {
        tick: u32,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        tick: u32,
        note: u8,
    },
    CC {
        tick: u32,
        controller: u8,
        value: u8,
    },
    ProgramChange {
        tick: u32,
        program: u8,
    },
}

// ---------------------------------------------------------------------------
// Constants (MIDI-file-specific; shared ones come from crate::constants)
// ---------------------------------------------------------------------------

const TICKS_PER_BEAT: u16 = 480;

// ---------------------------------------------------------------------------
// Variable-length quantity helpers
// ---------------------------------------------------------------------------

/// Encode a value as a MIDI variable-length quantity and append to `buf`.
fn write_variable_length(buf: &mut Vec<u8>, mut value: u32) {
    // Build bytes in reverse order, then push in correct order.
    let mut tmp = [0u8; 4];
    let mut count = 0usize;
    loop {
        tmp[count] = (value & 0x7F) as u8;
        count += 1;
        value >>= 7;
        if value == 0 {
            break;
        }
    }
    // Write most-significant first; all but the last byte have bit 7 set.
    for i in (0..count).rev() {
        let byte = if i == 0 {
            tmp[i] // last byte: bit 7 clear
        } else {
            tmp[i] | 0x80
        };
        buf.push(byte);
    }
}

/// Read a MIDI variable-length quantity starting at `data[*pos]`.
/// Advances `*pos` past the bytes consumed.
fn read_variable_length(data: &[u8], pos: &mut usize) -> Result<u32> {
    let mut value: u32 = 0;
    for _ in 0..4 {
        if *pos >= data.len() {
            bail!("Unexpected end of data while reading variable-length quantity");
        }
        let byte = data[*pos];
        *pos += 1;
        value = (value << 7) | (byte & 0x7F) as u32;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    bail!("Variable-length quantity exceeds 4 bytes");
}

// ---------------------------------------------------------------------------
// Chunk writing helpers
// ---------------------------------------------------------------------------

fn write_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
}

/// Write a MIDI track event: delta-time + event bytes.
fn write_track_event(track: &mut Vec<u8>, delta: u32, event_bytes: &[u8]) {
    write_variable_length(track, delta);
    track.extend_from_slice(event_bytes);
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

/// Compute pitch bend value from a semitone offset.
fn pitch_bend_from_offset(offset: f64) -> u16 {
    let bend = (PITCH_BEND_CENTER as f64 + offset * PITCH_BEND_PER_SEMITONE) as i32;
    bend.clamp(0, PITCH_BEND_MAX as i32) as u16
}

/// Export a `Song` to a standard MIDI file (format 1).
///
/// Layout:
/// - Track 0: tempo meta-event only.
/// - Tracks 1..=channels: one per tracker channel, containing note and CC data.
///
/// Tracker effects are converted to MIDI events via the TrackerEngine:
/// - 1xx/2xx portamento -> pitch bend
/// - 3xx tone portamento -> pitch bend
/// - 4xy vibrato -> pitch bend
/// - 5xy volume slide -> CC 7
///
/// Track N goes out on MIDI channel N mod 16; [`export_midi_with_channels`]
/// uses each track's configured channel.
pub fn export_midi(song: &Song, path: &Path) -> Result<()> {
    export_midi_with_channels(song, &[], &[], path, ExportLength::default())
}

/// [`export_midi`], with each track's `ChannelConfig` applied as render
/// applies it: its MIDI channel, mute, volume and default instrument. A
/// track without a config uses its index mod 16 and plays as configured by
/// default. `instruments` supplies mod slots; `length` sets how much is written.
pub fn export_midi_with_channels(
    song: &Song,
    channels: &[ChannelConfig],
    instruments: &[Instrument],
    path: &Path,
    length: ExportLength,
) -> Result<()> {
    let midi_channel = |ch: usize| channels.get(ch).map_or(ch as u8, |c| c.midi_channel) & 0x0F;
    let num_tracks = song.channels as u16 + 1;
    let ticks_per_subtick = TICKS_PER_BEAT as u32 / 24;

    // Run engine to collect per-channel MIDI events as (abs_tick, raw_bytes)
    let mut engine = TrackerEngine::new(song, true);
    engine.set_channel_info(crate::engine::ChannelInfo::for_export(channels));
    engine.set_instrument_mods(instruments.iter().map(|i| i.mods).collect());
    let mut channel_events: Vec<Vec<(u32, Vec<u8>)>> = vec![Vec::new(); song.channels];
    let mut tempo_events: Vec<(u32, f64)> = Vec::new();
    let mut active_notes: Vec<Vec<u8>> = vec![Vec::new(); song.channels];
    let mut abs_tick: u32 = 0;
    // The groove stretches ticks by fractions of a file tick; keeping the
    // exact position and rounding each step from it stops rounding error
    // from adding up across a song.
    let mut abs_exact: f64 = 0.0;
    let mut clock = ExportClock::new(length);

    // A track's pan, where it has one, as CC 10 before its first note.
    for (ch, cfg) in channels.iter().enumerate().take(song.channels) {
        if cfg.pan != 0.0 {
            let midi_ch = midi_channel(ch);
            channel_events[ch].push((0, vec![0xB0 | midi_ch, 10, ChannelConfig::pan_cc(cfg.pan)]));
        }
    }

    while !clock.done(&engine)? {
        clock.advance(engine.seconds_per_tick(song));
        engine.process_tick(song);
        // After tick 0 of a row the engine's sounding row is that row.
        let tick_length = ticks_per_subtick as f64 * engine.groove_factor(song);
        let events = engine.drain_events();

        for event in &events {
            match event {
                TrackerEvent::NoteOn {
                    channel,
                    midi_note,
                    velocity,
                    chord,
                    ..
                } => {
                    if *channel >= song.channels {
                        continue;
                    }
                    let midi_ch = midi_channel(*channel);
                    // Note off previous
                    for prev in std::mem::take(&mut active_notes[*channel]) {
                        channel_events[*channel].push((abs_tick, vec![0x80 | midi_ch, prev, 0x00]));
                    }
                    // Reset pitch bend
                    let center = PITCH_BEND_CENTER;
                    channel_events[*channel].push((
                        abs_tick,
                        vec![
                            0xE0 | midi_ch,
                            (center & 0x7F) as u8,
                            ((center >> 7) & 0x7F) as u8,
                        ],
                    ));
                    // Note on
                    let vel = (*velocity).min(0x7F);
                    for note in std::iter::once(*midi_note).chain(chord.iter().flatten().copied()) {
                        channel_events[*channel].push((abs_tick, vec![0x90 | midi_ch, note, vel]));
                        active_notes[*channel].push(note);
                    }
                }
                TrackerEvent::NoteOff { channel } => {
                    if *channel >= song.channels {
                        continue;
                    }
                    let midi_ch = midi_channel(*channel);
                    let notes = std::mem::take(&mut active_notes[*channel]);
                    for &prev in &notes {
                        channel_events[*channel].push((abs_tick, vec![0x80 | midi_ch, prev, 0x00]));
                    }
                    if !notes.is_empty() {
                        let center = PITCH_BEND_CENTER;
                        channel_events[*channel].push((
                            abs_tick,
                            vec![
                                0xE0 | midi_ch,
                                (center & 0x7F) as u8,
                                ((center >> 7) & 0x7F) as u8,
                            ],
                        ));
                    }
                }
                TrackerEvent::PitchBend {
                    channel,
                    semitone_offset,
                } => {
                    if *channel >= song.channels {
                        continue;
                    }
                    let midi_ch = midi_channel(*channel);
                    let value = pitch_bend_from_offset(*semitone_offset).min(PITCH_BEND_MAX);
                    channel_events[*channel].push((
                        abs_tick,
                        vec![
                            0xE0 | midi_ch,
                            (value & 0x7F) as u8,
                            ((value >> 7) & 0x7F) as u8,
                        ],
                    ));
                }
                TrackerEvent::VolumeReset { channel } => {
                    if *channel >= song.channels {
                        continue;
                    }
                    channel_events[*channel].push((
                        abs_tick,
                        vec![
                            0xB0 | midi_channel(*channel),
                            7,
                            MIDI_DEFAULT_CHANNEL_VOLUME,
                        ],
                    ));
                }
                TrackerEvent::VolumeChange { channel, volume } => {
                    if *channel >= song.channels {
                        continue;
                    }
                    let midi_ch = midi_channel(*channel);
                    channel_events[*channel]
                        .push((abs_tick, vec![0xB0 | midi_ch, 7, *volume & 0x7F]));
                }
                TrackerEvent::MidiCC {
                    channel,
                    controller,
                    value,
                } => {
                    if *channel >= song.channels {
                        continue;
                    }
                    let midi_ch = midi_channel(*channel);
                    channel_events[*channel].push((
                        abs_tick,
                        vec![0xB0 | midi_ch, *controller & 0x7F, *value & 0x7F],
                    ));
                }
                TrackerEvent::ProgramChange { channel, program } => {
                    if *channel >= song.channels {
                        continue;
                    }
                    let midi_ch = midi_channel(*channel);
                    channel_events[*channel]
                        .push((abs_tick, vec![0xC0 | midi_ch, *program & 0x7F]));
                }
                TrackerEvent::TempoChanged { bpm } => {
                    tempo_events.push((abs_tick, *bpm));
                }
                TrackerEvent::Pan { channel, pan } => {
                    if *channel >= song.channels {
                        continue;
                    }
                    let midi_ch = midi_channel(*channel);
                    let cc = ChannelConfig::pan_cc(ChannelConfig::pan_of(*pan));
                    channel_events[*channel].push((abs_tick, vec![0xB0 | midi_ch, 10, cc]));
                }
                _ => {} // RowAdvanced, SpeedChanged, GenerationAdvanced
            }
        }

        abs_exact += tick_length;
        abs_tick = abs_exact.round() as u32;
    }

    // Final note-offs
    for ch in 0..song.channels {
        let notes = std::mem::take(&mut active_notes[ch]);
        let midi_ch = midi_channel(ch);
        for &prev in &notes {
            channel_events[ch].push((abs_tick, vec![0x80 | midi_ch, prev, 0x00]));
        }
        if !notes.is_empty() {
            let center = PITCH_BEND_CENTER;
            channel_events[ch].push((
                abs_tick,
                vec![
                    0xE0 | midi_ch,
                    (center & 0x7F) as u8,
                    ((center >> 7) & 0x7F) as u8,
                ],
            ));
        }
    }

    // ---- Write MIDI file ----
    let mut file_buf: Vec<u8> = Vec::new();

    // Header chunk
    {
        let mut hdr = Vec::with_capacity(6);
        hdr.extend_from_slice(&1u16.to_be_bytes());
        hdr.extend_from_slice(&num_tracks.to_be_bytes());
        hdr.extend_from_slice(&TICKS_PER_BEAT.to_be_bytes());
        write_chunk(&mut file_buf, b"MThd", &hdr);
    }

    // Track 0: tempo (initial + any changes during playback)
    {
        let mut trk = Vec::new();
        let mut last_tick: u32 = 0;

        // Initial tempo at tick 0
        let us = bpm_to_microseconds(song.bpm as f64);
        write_track_event(
            &mut trk,
            0,
            &[
                0xFF,
                0x51,
                0x03,
                ((us >> 16) & 0xFF) as u8,
                ((us >> 8) & 0xFF) as u8,
                (us & 0xFF) as u8,
            ],
        );

        // Tempo changes from Fxx effects and tempo automation
        for &(tick, bpm) in &tempo_events {
            let delta = tick.saturating_sub(last_tick);
            let us = bpm_to_microseconds(bpm);
            write_track_event(
                &mut trk,
                delta,
                &[
                    0xFF,
                    0x51,
                    0x03,
                    ((us >> 16) & 0xFF) as u8,
                    ((us >> 8) & 0xFF) as u8,
                    (us & 0xFF) as u8,
                ],
            );
            last_tick = tick;
        }

        write_track_event(&mut trk, 0, &[0xFF, 0x2F, 0x00]);
        write_chunk(&mut file_buf, b"MTrk", &trk);
    }

    // Tracks 1..N: one per channel
    for events in channel_events.iter().take(song.channels) {
        let mut trk = Vec::new();
        let mut last_tick: u32 = 0;
        for (tick, data) in events {
            let delta = tick - last_tick;
            write_track_event(&mut trk, delta, data);
            last_tick = *tick;
        }
        write_track_event(&mut trk, 0, &[0xFF, 0x2F, 0x00]);
        write_chunk(&mut file_buf, b"MTrk", &trk);
    }

    std::fs::write(path, &file_buf)
        .with_context(|| format!("Failed to write MIDI file: {}", path.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

/// Import a standard MIDI file and convert it to a `Song`.
///
/// Reads format 0 or 1 files. For format 0, all channels found in a single
/// track are split across tracker channels. For format 1, each track beyond
/// the tempo track maps to a tracker channel.
pub fn import_midi(path: &Path) -> Result<Song> {
    import_midi_with_report(path).map(|(song, _)| song)
}

/// Import a MIDI file, along with anything the import had to change.
///
/// The second element carries the same kind of description
/// [`Song::repair`](crate::tracker::Song::repair) returns: an import that
/// succeeded but did not represent everything the file asked for. Today the
/// only entry is a song truncated at [`MAX_IMPORT_PATTERNS`]. Use this rather
/// than [`import_midi`] anywhere the result is shown to someone, so a
/// silently shortened song is not mistaken for the whole file.
pub fn import_midi_with_report(path: &Path) -> Result<(Song, Vec<String>)> {
    let mut notes: Vec<String> = Vec::new();
    let data = std::fs::read(path)
        .with_context(|| format!("Failed to read MIDI file: {}", path.display()))?;

    if data.len() < 14 {
        bail!("File is too small to be a valid MIDI file");
    }

    // ---- Parse header ----
    let mut pos: usize = 0;
    if &data[pos..pos + 4] != b"MThd" {
        bail!("Missing MThd header -- not a MIDI file");
    }
    pos += 4;
    let hdr_len = read_u32_be(&data, &mut pos)?;
    if hdr_len < 6 {
        bail!("MThd chunk too short");
    }
    let _format = read_u16_be(&data, &mut pos)?;
    let num_tracks = read_u16_be(&data, &mut pos)? as usize;
    let division = read_u16_be(&data, &mut pos)?;

    // Skip any extra header bytes
    let hdr_extra = hdr_len as usize - 6;
    if hdr_extra > 0 {
        pos += hdr_extra;
    }

    // Ticks per beat from division (we only handle metric timing, not SMPTE)
    if division & 0x8000 != 0 {
        bail!("SMPTE timing division is not supported");
    }
    let file_tpb = division as u32;

    // ---- Parse tracks ----
    let mut bpm: u16 = 120;
    // Tempo changes: (abs_tick, bpm_f64)
    let mut tempo_changes: Vec<(u32, f64)> = Vec::new();
    // Collected events per MIDI channel
    let mut channel_events: Vec<Vec<ImportEvent>> = vec![Vec::new(); 16];

    for _t in 0..num_tracks {
        if pos + 8 > data.len() {
            break;
        }
        if &data[pos..pos + 4] != b"MTrk" {
            bail!("Expected MTrk chunk at offset {}", pos);
        }
        pos += 4;
        let trk_len = read_u32_be(&data, &mut pos)? as usize;
        let trk_end = pos + trk_len;
        if trk_end > data.len() {
            bail!("Track chunk extends beyond file");
        }

        let mut abs_tick: u32 = 0;
        let mut running_status: u8 = 0;

        while pos < trk_end {
            let delta = read_variable_length(&data, &mut pos)?;
            // Saturating rather than wrapping: delta times accumulate, and a
            // file with enough large ones overflows a u32. Wrapping would
            // fold late events back to the start of the song; a plain `+=`
            // panics outright in a debug build.
            abs_tick = abs_tick.saturating_add(delta);

            if pos >= trk_end {
                break;
            }

            let mut status = data[pos];
            if status & 0x80 != 0 {
                running_status = status;
                pos += 1;
            } else {
                // Running status
                status = running_status;
            }

            let high = status & 0xF0;
            let ch = (status & 0x0F) as usize;

            match high {
                0x80 => {
                    // Note off
                    let note = read_byte(&data, &mut pos)?;
                    let _vel = read_byte(&data, &mut pos)?;
                    channel_events[ch].push(ImportEvent::NoteOff {
                        tick: abs_tick,
                        note: note & 0x7F,
                    });
                }
                0x90 => {
                    // Note on (velocity 0 = note off)
                    let note = read_byte(&data, &mut pos)?;
                    let vel = read_byte(&data, &mut pos)?;
                    if vel == 0 {
                        channel_events[ch].push(ImportEvent::NoteOff {
                            tick: abs_tick,
                            note: note & 0x7F,
                        });
                    } else {
                        channel_events[ch].push(ImportEvent::NoteOn {
                            tick: abs_tick,
                            note: note & 0x7F,
                            velocity: vel,
                        });
                    }
                }
                0xA0 => {
                    // Poly aftertouch -- skip 2 bytes
                    pos += 2;
                }
                0xB0 => {
                    // Control change
                    let controller = read_byte(&data, &mut pos)?;
                    let value = read_byte(&data, &mut pos)?;
                    channel_events[ch].push(ImportEvent::CC {
                        tick: abs_tick,
                        controller: controller & 0x7F,
                        value: value & 0x7F,
                    });
                }
                0xC0 => {
                    // Program change
                    let program = read_byte(&data, &mut pos)?;
                    channel_events[ch].push(ImportEvent::ProgramChange {
                        tick: abs_tick,
                        program: program & 0x7F,
                    });
                }
                0xD0 => {
                    // Channel aftertouch -- skip 1 byte
                    pos += 1;
                }
                0xE0 => {
                    // Pitch bend -- convert to CC-like event for import
                    let lsb = read_byte(&data, &mut pos)?;
                    let msb = read_byte(&data, &mut pos)?;
                    let bend = ((msb as u16 & 0x7F) << 7) | (lsb as u16 & 0x7F);
                    // Convert 14-bit pitch bend to 7-bit value for effect column
                    let value = (bend >> 7) as u8;
                    if bend != 0x2000 {
                        // Skip center (no bend)
                        // Use controller 128 as sentinel for pitch bend (not a valid MIDI CC)
                        channel_events[ch].push(ImportEvent::CC {
                            tick: abs_tick,
                            controller: 128,
                            value,
                        });
                    }
                }
                0xF0 => {
                    if status == 0xFF {
                        // Meta event
                        let meta_type = read_byte(&data, &mut pos)?;
                        let meta_len = read_variable_length(&data, &mut pos)? as usize;
                        if meta_type == 0x51 && meta_len == 3 && pos + 3 <= data.len() {
                            // Tempo
                            let us = ((data[pos] as u32) << 16)
                                | ((data[pos + 1] as u32) << 8)
                                | (data[pos + 2] as u32);
                            if us > 0 {
                                let bpm_f64 = 60_000_000.0 / us as f64;
                                // First tempo event sets the base BPM
                                if tempo_changes.is_empty() {
                                    bpm = bpm_f64.round().max(1.0) as u16;
                                }
                                tempo_changes.push((abs_tick, bpm_f64));
                            }
                        }
                        pos += meta_len;
                    } else if status == 0xF0 || status == 0xF7 {
                        // SysEx
                        let sysex_len = read_variable_length(&data, &mut pos)? as usize;
                        pos += sysex_len;
                    } else {
                        // Unknown system message -- try to skip gracefully
                        break;
                    }
                }
                _ => {
                    // Should not happen, but be defensive
                    break;
                }
            }
        }

        // Ensure we advance past any remaining track bytes
        pos = trk_end;
    }

    // ---- Convert events to Song ----
    // Determine which MIDI channels have data
    let active_channels: Vec<usize> = (0..16)
        .filter(|ch| !channel_events[*ch].is_empty())
        .collect();

    let num_channels = if active_channels.is_empty() {
        1
    } else {
        active_channels.len()
    };

    let speed: u8 = 6;
    let tpr = ticks_per_row_with_tpb(speed, file_tpb);

    // Find the maximum tick across all events to determine total rows needed
    let max_tick: u32 = channel_events
        .iter()
        .flat_map(|evts| {
            evts.iter().map(|e| match e {
                ImportEvent::NoteOn { tick, .. }
                | ImportEvent::NoteOff { tick, .. }
                | ImportEvent::CC { tick, .. }
                | ImportEvent::ProgramChange { tick, .. } => *tick,
            })
        })
        .max()
        .unwrap_or(0);

    let total_rows = max_tick
        .checked_div(tpr)
        .map(|rows| (rows + 1) as usize)
        .unwrap_or(1);

    let rows_per_pattern = DEFAULT_ROWS_PER_PATTERN;
    let wanted_patterns = total_rows.div_ceil(rows_per_pattern).max(1);

    // The song length asked for here comes from the largest absolute tick in
    // the file, which is delta times added up and so is bounded only by their
    // encoding -- a few dozen bytes can ask for millions of patterns, each of
    // them allocated in full below. Cap it, and say so: events past the cap
    // are dropped by the `pat_idx >= patterns.len()` guard further down, and a
    // song that quietly lost its second half is worse than one that says it
    // did.
    let num_patterns = wanted_patterns.min(MAX_IMPORT_PATTERNS);
    if num_patterns < wanted_patterns {
        notes.push(format!(
            "file spans {} patterns, truncated to the maximum of {}",
            wanted_patterns, MAX_IMPORT_PATTERNS
        ));
    }

    // Build empty patterns
    let mut patterns: Vec<Pattern> = (0..num_patterns)
        .map(|_| Pattern::new(rows_per_pattern, num_channels))
        .collect();
    let order: Vec<usize> = (0..num_patterns).collect();

    // Place events into the grid
    for (tracker_ch, &midi_ch) in active_channels.iter().enumerate() {
        for event in &channel_events[midi_ch] {
            let tick = match event {
                ImportEvent::NoteOn { tick, .. }
                | ImportEvent::NoteOff { tick, .. }
                | ImportEvent::CC { tick, .. }
                | ImportEvent::ProgramChange { tick, .. } => *tick,
            };
            let global_row = tick.checked_div(tpr).unwrap_or(0) as usize;
            let pat_idx = global_row / rows_per_pattern;
            let row_in_pat = global_row % rows_per_pattern;
            if pat_idx >= patterns.len() {
                continue;
            }
            let cell = patterns[pat_idx].get_mut(row_in_pat, tracker_ch);

            match event {
                ImportEvent::NoteOn {
                    note: midi_note,
                    velocity: vel,
                    ..
                } => {
                    let octave = midi_note / SEMITONES_PER_OCTAVE;
                    let note_idx = midi_note % SEMITONES_PER_OCTAVE;
                    if let Some(nv) = NoteValue::from_index(note_idx) {
                        cell.note = Some(Note::On { value: nv, octave });
                        if *vel != 0x7F {
                            cell.volume = Some(*vel);
                        }
                    }
                }
                ImportEvent::NoteOff { .. } => {
                    // Only place note-off if the cell does not already contain a note-on
                    if cell.note.is_none() {
                        cell.note = Some(Note::Off);
                    }
                }
                ImportEvent::CC {
                    controller, value, ..
                } => place_effect(cell, Fx::new(FxCmd::Cc(*controller), *value)),
                ImportEvent::ProgramChange { program, .. } => {
                    place_effect(cell, Fx::new(FxCmd::Program, *program))
                }
            }
        }
    }

    // Convert tempo changes to TempoPoint entries (skip tick 0 -- that's the base bpm)
    let tempo_map: Vec<TempoPoint> = tempo_changes
        .iter()
        .filter(|(tick, _)| *tick > 0 && tpr > 0)
        .map(|(tick, bpm_val)| {
            let global_row = (*tick / tpr) as usize;
            let pat_idx = global_row / rows_per_pattern;
            let row_in_pat = global_row % rows_per_pattern;
            // order index equals pattern index for imported MIDI (sequential order)
            TempoPoint {
                order: pat_idx.min(num_patterns.saturating_sub(1)),
                row: row_in_pat,
                bpm: *bpm_val,
            }
        })
        .collect();

    let mut song = Song {
        title: path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported")
            .to_string(),
        bpm,
        speed,
        patterns,
        order_repeats: vec![1; order.len()],
        order,
        channels: num_channels,
        rows_per_pattern,
        highlight_beat: 4,
        highlight_bar: 16,
        groove: Vec::new(),
        legacy_swing: None,
        tempo_map,
        scale: None,
        scale_steps: true,
        phrases: Vec::new(),
        tables: Default::default(),
    };
    notes.extend(song.repair());
    Ok((song, notes))
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Put an imported CC or program change in the cell's first free effect
/// column. A cell with no free column drops it.
fn place_effect(cell: &mut Cell, fx: Fx) {
    if let Some(slot) = cell.fx.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(fx);
    }
}

/// Compute ticks per row for export (always uses TICKS_PER_BEAT = 480).
#[cfg(test)]
fn ticks_per_row(speed: u8) -> u32 {
    speed as u32 * (TICKS_PER_BEAT as u32 / 24)
}

/// Compute ticks per row for a given file's ticks-per-beat value.
fn ticks_per_row_with_tpb(speed: u8, tpb: u32) -> u32 {
    if tpb >= 24 {
        speed as u32 * (tpb / 24)
    } else {
        // Fallback for very low tpb values
        speed as u32
    }
}

fn bpm_to_microseconds(bpm: f64) -> u32 {
    if bpm <= 0.0 {
        500_000 // fallback 120 BPM
    } else {
        (60_000_000.0 / bpm).round() as u32
    }
}

fn read_u32_be(data: &[u8], pos: &mut usize) -> Result<u32> {
    if *pos + 4 > data.len() {
        bail!("Unexpected end of data reading u32");
    }
    let val = u32::from_be_bytes([data[*pos], data[*pos + 1], data[*pos + 2], data[*pos + 3]]);
    *pos += 4;
    Ok(val)
}

fn read_u16_be(data: &[u8], pos: &mut usize) -> Result<u16> {
    if *pos + 2 > data.len() {
        bail!("Unexpected end of data reading u16");
    }
    let val = u16::from_be_bytes([data[*pos], data[*pos + 1]]);
    *pos += 2;
    Ok(val)
}

fn read_byte(data: &[u8], pos: &mut usize) -> Result<u8> {
    if *pos >= data.len() {
        bail!("Unexpected end of data reading byte");
    }
    let b = data[*pos];
    *pos += 1;
    Ok(b)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::Cell;
    use std::io::Write as _;

    #[test]
    fn test_variable_length_roundtrip() {
        let test_values: &[u32] = &[0, 1, 0x7F, 0x80, 0x3FFF, 0x4000, 0x001FFFFF, 0x0FFFFFFF];
        for &val in test_values {
            let mut buf = Vec::new();
            write_variable_length(&mut buf, val);
            let mut pos = 0usize;
            let decoded = read_variable_length(&buf, &mut pos).unwrap();
            assert_eq!(
                decoded, val,
                "Roundtrip failed for value 0x{:X}: encoded {:?}, decoded 0x{:X}",
                val, buf, decoded
            );
            assert_eq!(pos, buf.len(), "Not all bytes consumed for 0x{:X}", val);
        }
    }

    #[test]
    fn test_variable_length_known_encodings() {
        // Known encodings from the MIDI spec:
        // 0x00 -> [0x00]
        // 0x7F -> [0x7F]
        // 0x80 -> [0x81, 0x00]
        // 0x2000 -> [0xC0, 0x00]
        // 0x3FFF -> [0xFF, 0x7F]
        // 0x4000 -> [0x81, 0x80, 0x00]
        let cases: &[(u32, &[u8])] = &[
            (0x00, &[0x00]),
            (0x7F, &[0x7F]),
            (0x80, &[0x81, 0x00]),
            (0x2000, &[0xC0, 0x00]),
            (0x3FFF, &[0xFF, 0x7F]),
            (0x4000, &[0x81, 0x80, 0x00]),
        ];
        for &(val, expected) in cases {
            let mut buf = Vec::new();
            write_variable_length(&mut buf, val);
            assert_eq!(
                buf, expected,
                "Encoding mismatch for 0x{:X}: got {:?}, expected {:?}",
                val, buf, expected
            );
        }
    }

    #[test]
    fn test_export_starts_with_mthd() {
        let song = Song::new(2, 16);
        let tmp = std::env::temp_dir().join("rtrack_test_export_mthd.mid");
        export_midi(&song, &tmp).unwrap();

        let data = std::fs::read(&tmp).unwrap();
        assert!(data.len() >= 14, "File too small");
        assert_eq!(&data[0..4], b"MThd", "File must start with MThd");

        // Verify format = 1
        assert_eq!(u16::from_be_bytes([data[8], data[9]]), 1);
        // Verify division = 480
        assert_eq!(u16::from_be_bytes([data[12], data[13]]), TICKS_PER_BEAT);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_export_import_roundtrip() {
        let mut song = Song::new(2, 16);
        song.title = "TestRT".to_string();
        song.bpm = 140;
        song.speed = 6;

        // Place some notes
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: None,
                volume: Some(100),
                fx: [None, None],
            },
        );
        song.set_cell(
            0,
            4,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::E,
                    octave: 4,
                }),
                instrument: None,
                volume: None,
                fx: [None, None],
            },
        );
        song.set_cell(
            0,
            8,
            0,
            Cell {
                note: Some(Note::Off),
                instrument: None,
                volume: None,
                fx: [None, None],
            },
        );
        // Second channel
        song.set_cell(
            0,
            0,
            1,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::G,
                    octave: 3,
                }),
                instrument: None,
                volume: Some(80),
                fx: [None, None],
            },
        );

        let tmp = std::env::temp_dir().join("rtrack_test_roundtrip.mid");
        export_midi(&song, &tmp).unwrap();

        let imported = import_midi(&tmp).unwrap();

        // BPM should match (integer truncation may cause off-by-one for some values)
        assert!(
            (imported.bpm as i32 - song.bpm as i32).unsigned_abs() <= 1,
            "BPM mismatch: exported {}, imported {}",
            song.bpm,
            imported.bpm
        );

        // Check that the first channel has the C-4 at row 0
        let cell_0_0 = imported.patterns[0].get(0, 0);
        assert_eq!(
            cell_0_0.note,
            Some(Note::On {
                value: NoteValue::C,
                octave: 4
            }),
            "Expected C-4 at (0,0)"
        );

        // Check that the E-4 at row 4 survived
        let cell_4_0 = imported.patterns[0].get(4, 0);
        assert_eq!(
            cell_4_0.note,
            Some(Note::On {
                value: NoteValue::E,
                octave: 4
            }),
            "Expected E-4 at (4,0)"
        );

        // Check the second channel has G-3 at row 0
        let cell_0_1 = imported.patterns[0].get(0, 1);
        assert_eq!(
            cell_0_1.note,
            Some(Note::On {
                value: NoteValue::G,
                octave: 3
            }),
            "Expected G-3 at (0,1)"
        );

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_import_empty_file_returns_error() {
        let tmp = std::env::temp_dir().join("rtrack_test_empty.mid");
        {
            let mut f = std::fs::File::create(&tmp).unwrap();
            f.write_all(b"").unwrap();
        }
        let result = import_midi(&tmp);
        assert!(result.is_err(), "Importing an empty file should fail");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_import_invalid_header_returns_error() {
        let tmp = std::env::temp_dir().join("rtrack_test_bad_header.mid");
        std::fs::write(&tmp, b"NOT_A_MIDI_FILE_AT_ALL").unwrap();
        let result = import_midi(&tmp);
        assert!(result.is_err(), "Importing a non-MIDI file should fail");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_export_portamento_produces_pitch_bend() {
        let mut song = Song::new(1, 16);
        song.speed = 6;
        // Note C-4 with portamento up effect (1xx)
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: None,
                volume: Some(100),
                fx: [Some(Fx::new(FxCmd::PitchUp, 0x10)), None], // speed
            },
        );
        let tmp = std::env::temp_dir().join("rtrack_test_porta.mid");
        export_midi(&song, &tmp).unwrap();

        let data = std::fs::read(&tmp).unwrap();
        // Check that pitch bend events (0xE0) are present in the file
        let has_pitch_bend = data.windows(1).any(|w| w[0] & 0xF0 == 0xE0);
        assert!(
            has_pitch_bend,
            "Portamento should produce pitch bend events"
        );
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_export_volume_slide_produces_cc7() {
        let mut song = Song::new(1, 16);
        song.speed = 6;
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: None,
                volume: Some(100),
                fx: [Some(Fx::new(FxCmd::VolSlide, 0x01)), None], // slide down by 1 per tick
            },
        );
        let tmp = std::env::temp_dir().join("rtrack_test_volslide.mid");
        export_midi(&song, &tmp).unwrap();

        let data = std::fs::read(&tmp).unwrap();
        // Check for CC events (0xB0) with controller 7
        let has_cc7 = data.windows(3).any(|w| w[0] & 0xF0 == 0xB0 && w[1] == 7);
        assert!(has_cc7, "Volume slide should produce CC7 events");
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_export_vibrato_produces_pitch_bend() {
        let mut song = Song::new(1, 16);
        song.speed = 6;
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: None,
                volume: None,
                fx: [Some(Fx::new(FxCmd::Vibrato, 0x44)), None], // speed 4, depth 4
            },
        );
        let tmp = std::env::temp_dir().join("rtrack_test_vibrato.mid");
        export_midi(&song, &tmp).unwrap();

        let data = std::fs::read(&tmp).unwrap();
        let has_pitch_bend = data.windows(1).any(|w| w[0] & 0xF0 == 0xE0);
        assert!(has_pitch_bend, "Vibrato should produce pitch bend events");
        let _ = std::fs::remove_file(&tmp);
    }

    /// Absolute ticks of the note-ons in an exported file, across tracks.
    fn note_on_ticks(bytes: &[u8]) -> Vec<u32> {
        let mut out: Vec<u32> = note_ons(bytes).into_iter().map(|(t, _)| t).collect();
        out.sort_unstable();
        out
    }

    /// `(absolute tick, MIDI channel)` of each note-on, in file order.
    fn note_ons(bytes: &[u8]) -> Vec<(u32, u8)> {
        let mut out = Vec::new();
        let mut pos = 14; // past MThd
        while pos + 8 <= bytes.len() {
            let len = u32::from_be_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let end = pos + 8 + len;
            let mut p = pos + 8;
            let mut tick = 0u32;
            let mut status = 0u8;
            while p < end {
                tick += read_variable_length(bytes, &mut p).unwrap();
                if bytes[p] & 0x80 != 0 {
                    status = bytes[p];
                    p += 1;
                }
                match status {
                    0xFF => {
                        p += 1;
                        let n = read_variable_length(bytes, &mut p).unwrap() as usize;
                        p += n;
                    }
                    s if s & 0xF0 == 0xC0 || s & 0xF0 == 0xD0 => p += 1,
                    s => {
                        if s & 0xF0 == 0x90 && bytes[p + 1] > 0 {
                            out.push((tick, s & 0x0F));
                        }
                        p += 2;
                    }
                }
            }
            pos = end;
        }
        out
    }

    #[test]
    fn export_writes_every_note_of_a_chord_and_ends_them_together() {
        let mut song = Song::new(1, 4);
        let mut fx = [None; crate::tracker::FX_COLUMNS];
        fx[0] = Some(Fx::new(FxCmd::Chord, 0x47));
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Note::from_midi(60),
                fx,
                ..Cell::default()
            },
        );
        song.set_cell(
            0,
            2,
            0,
            Cell {
                note: Some(Note::Off),
                ..Cell::default()
            },
        );
        let path = std::env::temp_dir().join("rtrack_export_chord.mid");
        export_midi(&song, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(note_ons(&bytes), [(0, 0), (0, 0), (0, 0)]);
        for note in [60, 64, 67] {
            assert!(
                bytes.windows(3).any(|w| w == [0x90, note, 100]),
                "note-on {note}"
            );
            assert!(
                bytes.windows(3).any(|w| w == [0x80, note, 0]),
                "note-off {note}"
            );
        }
    }

    #[test]
    fn export_applies_track_mute_and_volume() {
        let mut song = Song::new(2, 4);
        for ch in 0..2 {
            song.set_cell(
                0,
                0,
                ch,
                Cell {
                    note: Note::from_midi(60),
                    volume: Some(100),
                    ..Cell::default()
                },
            );
        }
        let mut channels = vec![ChannelConfig::new(0), ChannelConfig::new(1)];
        channels[0].volume = 0.5;
        channels[1].muted = true;
        let path = std::env::temp_dir().join("rtrack_export_mute_volume.mid");
        export_midi_with_channels(&song, &channels, &[], &path, ExportLength::default()).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            note_ons(&bytes),
            [(0, 0)],
            "the muted track exports nothing"
        );
        // Note-on velocity: the byte after the note number of `0x90 60`.
        let at = bytes.windows(2).position(|w| w == [0x90, 60]).unwrap();
        assert_eq!(bytes[at + 2], 50, "track volume 0.5 halves velocity 100");
    }

    #[test]
    fn export_counts_arp_steps_in_scale_degrees() {
        use crate::theory::{Scale, ScaleSetting};
        let song_with = |param: u8| {
            let mut song = Song::new(1, 4);
            let mut fx = [None; crate::tracker::FX_COLUMNS];
            fx[0] = Some(Fx::new(FxCmd::Arp, param));
            song.set_cell(
                0,
                0,
                0,
                Cell {
                    note: Note::from_midi(60),
                    fx,
                    ..Cell::default()
                },
            );
            song
        };
        let bytes = |song: &Song, name: &str| {
            let path = std::env::temp_dir().join(name);
            export_midi(song, &path).unwrap();
            let out = std::fs::read(&path).unwrap();
            let _ = std::fs::remove_file(&path);
            out
        };
        let mut degrees = song_with(0x24);
        degrees.scale = Some(ScaleSetting::new(NoteValue::C, Scale::Major));
        assert_eq!(
            bytes(&degrees, "rtrack_arp_degrees.mid"),
            bytes(&song_with(0x47), "rtrack_arp_semitones.mid"),
            "ARP24 in C major is ARP47"
        );
    }

    #[test]
    fn export_sends_each_track_on_its_configured_midi_channel() {
        let mut song = Song::new(2, 4);
        for (ch, note) in [(0, 60), (1, 64)] {
            song.set_cell(
                0,
                0,
                ch,
                Cell {
                    note: Note::from_midi(note),
                    ..Cell::default()
                },
            );
        }
        let path = std::env::temp_dir().join("rtrack_export_channels.mid");
        export_midi_with_channels(
            &song,
            &[ChannelConfig::new(5), ChannelConfig::new(9)],
            &[],
            &path,
            ExportLength::default(),
        )
        .unwrap();
        let mut channels: Vec<u8> = note_ons(&std::fs::read(&path).unwrap())
            .into_iter()
            .map(|(_, c)| c)
            .collect();
        export_midi(&song, &path).unwrap();
        let mut by_index: Vec<u8> = note_ons(&std::fs::read(&path).unwrap())
            .into_iter()
            .map(|(_, c)| c)
            .collect();
        let _ = std::fs::remove_file(&path);
        channels.sort_unstable();
        by_index.sort_unstable();
        assert_eq!(channels, vec![5, 9]);
        assert_eq!(by_index, vec![0, 1]);
    }

    #[test]
    fn pan_exports_as_cc_10() {
        let mut song = Song::new(1, 1);
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Note::from_midi(60),
                fx: [Some(Fx::new(FxCmd::Pan, 0xFF)), None],
                ..Cell::default()
            },
        );
        let path = std::env::temp_dir().join("rtrack_export_pan.mid");
        let mut cfg = ChannelConfig::new(0);
        cfg.pan = -1.0;
        export_midi_with_channels(&song, &[cfg], &[], &path, ExportLength::default()).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let has = |cc: [u8; 3]| bytes.windows(3).any(|w| w == cc);
        assert!(has([0xB0, 10, 0]), "the track's own pan");
        assert!(has([0xB0, 10, 127]), "the PAN command");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn export_length_sets_the_passes_written() {
        let mut song = Song::new(1, 4);
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Note::from_midi(60),
                ..Cell::default()
            },
        );
        let path = std::env::temp_dir().join("rtrack_export_length.mid");
        let size = |length| {
            export_midi_with_channels(&song, &[], &[], &path, length).unwrap();
            std::fs::read(&path).unwrap().len()
        };
        assert!(size(ExportLength::Loops(3)) > size(ExportLength::Loops(1)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn export_places_rows_by_the_groove() {
        let mut song = Song::new(1, 4);
        song.speed = 6;
        song.groove = vec![3, 1];
        for row in 0..3 {
            song.set_cell(
                0,
                row,
                0,
                Cell {
                    note: Note::from_midi(60 + row as u8),
                    ..Cell::default()
                },
            );
        }
        let path = std::env::temp_dir().join("rtrack_export_groove.mid");
        export_midi(&song, &path).unwrap();
        let ticks = note_on_ticks(&std::fs::read(&path).unwrap());
        let _ = std::fs::remove_file(&path);

        let row = 6 * (TICKS_PER_BEAT as u32 / 24);
        // Row 0 lasts 1.5 straight rows, row 1 half of one.
        assert_eq!(ticks, vec![0, row * 3 / 2, row * 2]);
    }

    #[test]
    fn test_export_effects_larger_than_plain() {
        let mut song_plain = Song::new(1, 16);
        song_plain.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: None,
                volume: None,
                fx: [None, None],
            },
        );

        let mut song_fx = Song::new(1, 16);
        song_fx.speed = 6;
        song_fx.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: None,
                volume: Some(100),
                fx: [Some(Fx::new(FxCmd::PitchUp, 0x10)), None],
            },
        );

        let tmp_plain = std::env::temp_dir().join("rtrack_test_plain.mid");
        let tmp_fx = std::env::temp_dir().join("rtrack_test_fx.mid");
        export_midi(&song_plain, &tmp_plain).unwrap();
        export_midi(&song_fx, &tmp_fx).unwrap();

        let size_plain = std::fs::metadata(&tmp_plain).unwrap().len();
        let size_fx = std::fs::metadata(&tmp_fx).unwrap().len();
        assert!(
            size_fx > size_plain,
            "Effects export should be larger: {} vs {}",
            size_fx,
            size_plain
        );

        let _ = std::fs::remove_file(&tmp_plain);
        let _ = std::fs::remove_file(&tmp_fx);
    }

    #[test]
    fn test_bpm_to_microseconds() {
        assert_eq!(bpm_to_microseconds(120.0), 500_000);
        assert_eq!(bpm_to_microseconds(60.0), 1_000_000);
        assert_eq!(bpm_to_microseconds(0.0), 500_000); // fallback
    }

    #[test]
    fn test_ticks_per_row_calculation() {
        // speed=6, tpb=480 => 6 * (480/24) = 6 * 20 = 120
        assert_eq!(ticks_per_row(6), 120);
        // speed=3 => 3 * 20 = 60
        assert_eq!(ticks_per_row(3), 60);
    }

    #[test]
    fn test_export_tempo_changes_in_midi() {
        // Song with Fxx tempo change at row 4 (F80 = set tempo to 128 BPM)
        let mut song = Song::new(1, 16);
        song.bpm = 120;
        song.speed = 6;
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: None,
                volume: None,
                fx: [None, None],
            },
        );
        song.set_cell(
            0,
            4,
            0,
            Cell {
                note: None,
                instrument: None,
                volume: None,
                fx: [Some(Fx::new(FxCmd::Tempo, 0x80)), None], // 128 BPM (>= 0x20 = tempo)
            },
        );

        let tmp = std::env::temp_dir().join("rtrack_test_tempo_export.mid");
        export_midi(&song, &tmp).unwrap();

        // Re-import and verify the tempo change survived
        let imported = import_midi(&tmp).unwrap();
        // The initial BPM should be 120
        assert_eq!(imported.bpm, 120, "Initial BPM should be 120");
        // There should be a tempo change in the tempo_map
        assert!(
            !imported.tempo_map.is_empty(),
            "Tempo map should contain the tempo change from Fxx"
        );
        // The tempo change should be ~128 BPM
        let tempo_change = imported
            .tempo_map
            .iter()
            .find(|tp| (tp.bpm - 128.0).abs() < 2.0);
        assert!(
            tempo_change.is_some(),
            "Should find a tempo change near 128 BPM, got: {:?}",
            imported.tempo_map
        );

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_import_preserves_tempo_automation() {
        // Song with tempo automation via tempo_map
        let mut song = Song::new(1, 16);
        song.bpm = 120;
        song.speed = 6;
        song.tempo_map = vec![TempoPoint {
            order: 0,
            row: 8,
            bpm: 140.0,
        }];
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: None,
                volume: None,
                fx: [None, None],
            },
        );

        let tmp = std::env::temp_dir().join("rtrack_test_tempo_automation.mid");
        export_midi(&song, &tmp).unwrap();

        let imported = import_midi(&tmp).unwrap();
        // Should have a tempo change near 140 BPM
        let has_140 = imported
            .tempo_map
            .iter()
            .any(|tp| (tp.bpm - 140.0).abs() < 2.0);
        assert!(
            has_140,
            "Imported song should preserve ~140 BPM tempo change, got: {:?}",
            imported.tempo_map
        );

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_fractional_bpm_preserved_in_engine() {
        use crate::engine::TrackerEngine;

        let mut song = Song::new(1, 16);
        song.bpm = 120;
        song.speed = 6;
        song.tempo_map = vec![TempoPoint {
            order: 0,
            row: 0,
            bpm: 127.5,
        }];

        let mut engine = TrackerEngine::new(&song, false);
        engine.process_tick(&song);

        // The engine should preserve the fractional tempo
        assert!(
            (engine.bpm - 127.5).abs() < f64::EPSILON,
            "Engine should preserve fractional BPM 127.5, got {}",
            engine.bpm
        );
    }

    // -----------------------------------------------------------------------
    // Import bounds
    // -----------------------------------------------------------------------

    /// Build a minimal single-track SMF whose one note sits `at_tick` into
    /// the song. Delta times are the only thing that decides how long the
    /// importer thinks the file is, so this is the shortest way to ask it for
    /// an arbitrarily long one.
    fn midi_with_note_at(at_tick: u32, division: u16) -> Vec<u8> {
        let mut track = Vec::new();
        write_variable_length(&mut track, at_tick);
        track.extend_from_slice(&[0x90, 60, 100]); // note on
        write_variable_length(&mut track, 10);
        track.extend_from_slice(&[0x80, 60, 0]); // note off
        write_variable_length(&mut track, 0);
        track.extend_from_slice(&[0xFF, 0x2F, 0x00]); // end of track

        let mut out = Vec::new();
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes()); // format 0
        out.extend_from_slice(&1u16.to_be_bytes()); // one track
        out.extend_from_slice(&division.to_be_bytes());
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend_from_slice(&track);
        out
    }

    /// A file's length comes from its delta times, which a few dozen bytes can
    /// push arbitrarily far out. Every pattern between here and there was
    /// allocated in full: before the cap, the 37-byte file below produced a
    /// song of 19,987 patterns, and larger deltas scale that linearly into
    /// gigabytes.
    #[test]
    fn import_caps_a_song_that_spans_too_many_patterns() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("far.mid");
        std::fs::write(&path, midi_with_note_at(30_700_000, 96)).expect("write");

        let (song, report) = import_midi_with_report(&path).expect("import");

        assert_eq!(song.patterns.len(), MAX_IMPORT_PATTERNS);
        assert_eq!(song.order.len(), MAX_IMPORT_PATTERNS);
        assert!(
            report.iter().any(|r| r.contains("truncated")),
            "a truncated song must say so: {report:?}"
        );
    }

    /// The cap is a ceiling, not a floor: an ordinary file still gets exactly
    /// the patterns it needs, and reports nothing.
    #[test]
    fn import_leaves_an_ordinary_file_untouched() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("short.mid");
        // 96 ticks per beat, speed 6 -> 24 ticks per row; 128 rows is two
        // patterns of the default 64.
        std::fs::write(&path, midi_with_note_at(24 * 100, 96)).expect("write");

        let (song, report) = import_midi_with_report(&path).expect("import");

        assert_eq!(song.patterns.len(), 2);
        assert!(report.is_empty(), "{report:?}");
        assert_eq!(
            song.patterns[1].get(36, 0).note,
            Some(Note::On {
                value: NoteValue::C,
                octave: 5
            }),
            "the note itself must still land where it belongs"
        );
    }

    /// A low division shrinks the ticks-per-row divisor, which multiplies the
    /// row count the same deltas produce. The cap has to hold there too.
    #[test]
    fn import_caps_a_file_with_a_tiny_division() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("tiny_division.mid");
        std::fs::write(&path, midi_with_note_at(30_700_000, 1)).expect("write");

        let (song, report) = import_midi_with_report(&path).expect("import");

        assert_eq!(song.patterns.len(), MAX_IMPORT_PATTERNS);
        assert!(report.iter().any(|r| r.contains("truncated")), "{report:?}");
    }

    /// Delta times accumulate into a u32. Enough large ones overflow it,
    /// which panics a debug build outright and folds late events back to the
    /// start of the song in a release one.
    #[test]
    fn import_does_not_overflow_on_accumulated_delta_times() {
        let mut track = Vec::new();
        // Twenty maximum-sized deltas: 20 * 0x0FFFFFFF is well past u32::MAX.
        for _ in 0..20 {
            write_variable_length(&mut track, 0x0FFF_FFFF);
            track.extend_from_slice(&[0x90, 60, 100]);
            write_variable_length(&mut track, 0);
            track.extend_from_slice(&[0x80, 60, 0]);
        }
        write_variable_length(&mut track, 0);
        track.extend_from_slice(&[0xFF, 0x2F, 0x00]);

        let mut data = Vec::new();
        data.extend_from_slice(b"MThd");
        data.extend_from_slice(&6u32.to_be_bytes());
        data.extend_from_slice(&0u16.to_be_bytes());
        data.extend_from_slice(&1u16.to_be_bytes());
        data.extend_from_slice(&96u16.to_be_bytes());
        data.extend_from_slice(b"MTrk");
        data.extend_from_slice(&(track.len() as u32).to_be_bytes());
        data.extend_from_slice(&track);

        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("overflow.mid");
        std::fs::write(&path, data).expect("write");

        let (song, _) = import_midi_with_report(&path).expect("import must not panic");
        assert_eq!(song.patterns.len(), MAX_IMPORT_PATTERNS);
    }

    #[test]
    fn a_song_that_loops_with_a_backward_jump_exports_one_pass() {
        let mut song = Song::new(1, 4);
        song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                ..Cell::default()
            },
        );
        let mut fx = [None; crate::tracker::FX_COLUMNS];
        fx[0] = Some(Fx::new(FxCmd::Jump, 0));
        song.set_cell(
            0,
            3,
            0,
            Cell {
                fx,
                ..Cell::default()
            },
        );

        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("loop.mid");
        export_midi(&song, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let note_ons = bytes
            .windows(3)
            .filter(|w| w[0] == 0x90 && w[2] > 0)
            .count();
        assert_eq!(note_ons, 1);
    }
}
