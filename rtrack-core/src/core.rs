//! Headless tracker core: owns song, engine, audio, MIDI, and channel state.
//! Both TUI and GUI frontends wrap this core with their own input/UI logic.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use crate::audio::AudioEngine;
use crate::constants::*;
use crate::engine::{ExportLength, TrackerEngine, TrackerEvent};
use crate::link::LinkEngine;
use crate::midi::{MidiEngine, MidiInputEngine, PortId};
use crate::sample::playback::NewNoteAction;
use crate::sample::{Sample, SampleBank};
use crate::tracker::{
    Cell, InstrumentDef, InstrumentEntry, Note, NoteValue, SampleRef, SampleRefEntry, Sheet, Song,
    SongFile, FORMAT_VERSION,
};

use crate::editor::{BankEdit, CellEdit, Edit, EditSource, StructureEdit, TracksEdit};
use crate::error::{Error, Result};
use crate::types::{
    autosave_path_for, autosave_path_for_unsaved, default_channel_configs, make_relative,
    resolve_relative, ChannelConfig, ClockMode, Instrument, InstrumentKind, LearnableParam,
    MidiCcMapping, PlaybackTiming, ScheduledPosition, AUTOSAVE_INTERVAL_SECS,
};

/// What a load produced, beyond the song itself.
///
/// A load can succeed while still having something to say -- samples that
/// could not be found, structural damage that was repaired, a file from a
/// newer version. The caller decides how much of that to show and how to
/// word it.
#[derive(Debug, Clone, Default)]
pub struct LoadReport {
    /// The file that was loaded.
    pub path: PathBuf,
    /// Structural problems `Song::repair` corrected, one description each.
    pub repairs: Vec<String>,
    /// Samples referenced by the song that could not be loaded, as
    /// (name, reason) pairs.
    pub missing_samples: Vec<(String, String)>,
    /// The file declares a format version this build does not know. The song
    /// saves only under a new name; see [`TrackerCore::needs_save_as`].
    pub from_newer_version: bool,
}

impl LoadReport {
    /// True if the load was completely clean.
    pub fn is_clean(&self) -> bool {
        self.repairs.is_empty() && self.missing_samples.is_empty() && !self.from_newer_version
    }
}

/// A note sounding because the user touched the keyboard, not because the
/// sequencer played it.
#[derive(Debug, Clone, Copy)]
pub struct PreviewNote {
    /// Track the note was played on.
    pub channel: u8,
    pub note: u8,
    /// The instrument it was routed through; a later preview through the
    /// same one joins it.
    pub instrument: Option<u8>,
    pub started: Instant,
    /// Whether the note has to be stopped explicitly.
    ///
    /// A one-shot sample ends by itself, so cutting it off after a fixed
    /// timeout would truncate it -- an amen-break slice runs to ~340ms,
    /// well past the timeout. Sustaining sources (the synth, external MIDI,
    /// looping samples) do need stopping.
    pub needs_note_off: bool,
}

/// Headless tracker core. Owns all non-UI state: song data, playback engine,
/// audio/MIDI I/O, channel configuration, instruments, and samples.
/// The sample side of the editor, captured for undo.
///
/// Holds the whole bank and instrument table rather than a diff: slicing
/// rewrites a run of slots and renames their instruments, so there is little
/// to be saved by recording which, and a snapshot cannot drift out of step
/// with what it describes.
#[derive(Clone)]
pub struct SampleSnapshot {
    bank: Arc<SampleBank>,
    instruments: Vec<Instrument>,
    /// Each track's default instrument. Loading into a slot sets it, so
    /// undoing the load without it leaves the track pointing at an empty slot.
    default_instruments: Vec<Option<u8>>,
}

impl SampleSnapshot {
    /// Instrument slots this snapshot carries. Used to budget the undo
    /// history; the bank itself is an `Arc` and copies no audio.
    pub fn instrument_count(&self) -> usize {
        self.instruments.len()
    }
}

pub struct TrackerCore {
    // -- Song & engine --
    pub song: Song,
    pub engine: TrackerEngine,

    // -- I/O --
    pub midi: MidiEngine,
    pub midi_input: MidiInputEngine,
    pub link: LinkEngine,
    pub audio: Option<AudioEngine>,
    pub sample_bank: Arc<SampleBank>,

    // -- Playback --
    pub playing: bool,
    pub recording: bool,
    pub timing: PlaybackTiming,
    pub clock_mode: ClockMode,

    // -- Channel / instrument config --
    pub channels: Vec<ChannelConfig>,
    pub instruments: Vec<Instrument>,
    pub send_bus_params: Vec<crate::audio::effects::SendBusParams>,
    pub solo_channel: Option<usize>,

    // -- File state --
    pub file_path: Option<PathBuf>,
    pub dirty: bool,

    // -- MIDI learn --
    pub midi_cc_mappings: Vec<MidiCcMapping>,
    pub midi_learn_pending: Option<(usize, LearnableParam)>,

    // -- Preview --
    /// Previews still sounding or tracked, oldest first. Notes previewed
    /// through one instrument on one track stack, so a chord can be heard.
    pub preview_notes: Vec<PreviewNote>,

    /// Tracks whose CC 7 playback has moved; `stop` puts them back.
    volume_sent: [bool; MAX_CHANNELS],

    /// The auto-save file this session last wrote, if any.
    ///
    /// Remembered rather than derived: a song saved for the first time gets
    /// its `file_path` set by the caller *before* `save` runs, so by then the
    /// path the recovery copy was written to -- in the temp directory -- can
    /// no longer be worked out from the song's state.
    autosave_written: Option<PathBuf>,

    /// The song was loaded from a file a newer rtrack wrote. Saving over that
    /// file would drop what this version could not read, so `save` refuses
    /// until [`Self::save_as`] gives the song a new file.
    loaded_from_newer: bool,

    /// Audio frame the tick currently being dispatched should sound at.
    /// `None` for anything triggered outside the sequencer (note preview,
    /// live MIDI input), which is applied as soon as the audio thread
    /// sees it.
    scheduled_frame: Option<u64>,

    // -- External MIDI --
    /// The port and MIDI channel each track's last external note went out
    /// on, when an instrument sent it elsewhere than the session port on the
    /// track's channel. Note-offs, bends and CCs follow the note there.
    external_out: [Option<(PortId, u8)>; 16],
    /// Named ports whose absence `notice` has reported, so each is
    /// reported once.
    missing_ports_reported: Vec<PortId>,
    /// A message for the frontend to show, taken with [`TrackerCore::take_notice`].
    notice: Option<String>,
    /// Whether `notice` has reported the `External` fallback since the last
    /// port selection, so it is shown once rather than on every note.
    external_fallback_reported: bool,

    // -- Undo --
    pub history: crate::editor::EditHistory,
    /// A before-snapshot awaiting the end of the edit that asked for it.
    pending_edit: Option<PendingEdit>,
}

/// The state before an edit that is still in progress. See
/// [`TrackerCore::begin_edit`].
///
/// Editing code snapshots before it mutates, but the history stores
/// before/after pairs. The pair is completed once, at the end of the input
/// event, so one keypress is one undo step however many calls it makes.
///
/// `samples` is present only for edits that touched the sample bank, so
/// ordinary pattern edits stay as cheap as they were.
struct PendingEdit {
    song: Song,
    samples: Option<SampleSnapshot>,
}

impl TrackerCore {
    /// Create a new headless tracker core with default state (4 channels, 64 rows).
    pub fn new() -> Self {
        Self::with_song_size(4, 64)
    }

    /// Create a new headless tracker core with the given number of channels and rows per pattern.
    pub fn with_song_size(channels: usize, rows: usize) -> Self {
        let mut midi = MidiEngine::new();
        midi.open_at_startup();

        let mut midi_input = MidiInputEngine::new();
        let _ = midi_input.create_virtual_port();

        let song = Song::new(channels, rows);
        let link = LinkEngine::new(song.bpm as f64);
        let engine = TrackerEngine::new(&song, true);

        Self {
            song,
            engine,
            midi,
            midi_input,
            link,
            audio: None,
            sample_bank: Arc::new(SampleBank::new()),
            playing: false,
            recording: false,
            timing: PlaybackTiming::new(),
            clock_mode: ClockMode::Internal,
            channels: default_channel_configs(channels),
            instruments: (0..MAX_INSTRUMENTS).map(Instrument::for_slot).collect(),
            send_bus_params: (0..crate::audio::effects::MAX_SEND_BUSES)
                .map(|_| crate::audio::effects::SendBusParams::default())
                .collect(),
            solo_channel: None,
            file_path: None,
            dirty: false,
            midi_cc_mappings: Vec::new(),
            midi_learn_pending: None,
            preview_notes: Vec::new(),
            volume_sent: [false; MAX_CHANNELS],
            autosave_written: None,
            loaded_from_newer: false,
            scheduled_frame: None,
            external_out: [None; 16],
            missing_ports_reported: Vec::new(),
            notice: None,
            external_fallback_reported: false,
            history: crate::editor::EditHistory::new(),
            pending_edit: None,
        }
    }
}

impl Default for TrackerCore {
    fn default() -> Self {
        Self::new()
    }
}

/// Builder for `TrackerCore` that allows skipping hardware initialization
/// (MIDI ports, Ableton Link) for offline, test, or headless use.
pub struct TrackerCoreBuilder {
    channels: usize,
    rows: usize,
    headless: bool,
    midi: Option<MidiEngine>,
    midi_input: Option<MidiInputEngine>,
    link: Option<LinkEngine>,
}

impl TrackerCoreBuilder {
    pub fn new() -> Self {
        Self {
            channels: 4,
            rows: 64,
            headless: false,
            midi: None,
            midi_input: None,
            link: None,
        }
    }

    /// Set the number of channels and rows per pattern.
    pub fn song_size(mut self, channels: usize, rows: usize) -> Self {
        self.channels = channels;
        self.rows = rows;
        self
    }

    /// Skip all hardware initialization (MIDI ports, Ableton Link).
    /// Creates disconnected engines using their Default impls.
    pub fn headless(mut self) -> Self {
        self.headless = true;
        self
    }

    /// Inject a pre-configured MIDI output engine.
    pub fn midi(mut self, midi: MidiEngine) -> Self {
        self.midi = Some(midi);
        self
    }

    /// Inject a pre-configured MIDI input engine.
    pub fn midi_input(mut self, midi_input: MidiInputEngine) -> Self {
        self.midi_input = Some(midi_input);
        self
    }

    /// Inject a pre-configured Link engine.
    pub fn link(mut self, link: LinkEngine) -> Self {
        self.link = Some(link);
        self
    }

    pub fn build(self) -> TrackerCore {
        let song = Song::new(self.channels, self.rows);

        let midi = self.midi.unwrap_or_else(|| {
            if self.headless {
                MidiEngine::default()
            } else {
                let mut m = MidiEngine::new();
                m.open_at_startup();
                m
            }
        });

        let midi_input = self.midi_input.unwrap_or_else(|| {
            if self.headless {
                MidiInputEngine::default()
            } else {
                let mut m = MidiInputEngine::new();
                let _ = m.create_virtual_port();
                m
            }
        });

        let link = self.link.unwrap_or_else(|| {
            if self.headless {
                // LinkEngine has no Default -- still construct it, but it won't
                // connect to peers unless enable() is called.
                LinkEngine::new(song.bpm as f64)
            } else {
                LinkEngine::new(song.bpm as f64)
            }
        });

        let engine = TrackerEngine::new(&song, true);

        TrackerCore {
            song,
            engine,
            midi,
            midi_input,
            link,
            audio: None,
            sample_bank: Arc::new(SampleBank::new()),
            playing: false,
            recording: false,
            timing: PlaybackTiming::new(),
            clock_mode: ClockMode::Internal,
            channels: default_channel_configs(self.channels),
            instruments: (0..MAX_INSTRUMENTS).map(Instrument::for_slot).collect(),
            send_bus_params: (0..crate::audio::effects::MAX_SEND_BUSES)
                .map(|_| crate::audio::effects::SendBusParams::default())
                .collect(),
            solo_channel: None,
            file_path: None,
            dirty: false,
            midi_cc_mappings: Vec::new(),
            midi_learn_pending: None,
            preview_notes: Vec::new(),
            volume_sent: [false; MAX_CHANNELS],
            autosave_written: None,
            loaded_from_newer: false,
            scheduled_frame: None,
            external_out: [None; 16],
            missing_ports_reported: Vec::new(),
            notice: None,
            external_fallback_reported: false,
            history: crate::editor::EditHistory::new(),
            pending_edit: None,
        }
    }
}

impl Default for TrackerCoreBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl TrackerCore {
    // -----------------------------------------------------------------------
    // Accessors
    // -----------------------------------------------------------------------

    /// Returns true if playback is currently running.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Returns true if a MIDI output port is connected.
    pub fn midi_connected(&self) -> bool {
        self.midi.is_connected()
    }

    /// Returns the display name of the connected MIDI port, or "--" if disconnected.
    pub fn midi_port_display_name(&self) -> &str {
        self.midi.port_name.as_deref().unwrap_or("--")
    }

    /// Returns true if the audio engine is initialized.
    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// Returns true if a SoundFont (.sf2) is loaded in the audio engine.
    pub fn has_sf2(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.has_sf2())
    }

    /// Counts of audio commands dropped or applied ahead of their frame, and
    /// of callbacks too large for the render buffers, since playback last
    /// started. `None` when there is no audio engine. All three are silent
    /// under load by necessity, so this is the only way to tell a scheduling
    /// problem from a timing illusion.
    pub fn audio_stats(&self) -> Option<crate::audio::AudioStats> {
        self.audio.as_ref().map(|a| a.stats())
    }

    /// Start [`Self::audio_stats`] from zero: counts from an earlier run say
    /// nothing about this one.
    fn reset_audio_stats(&self) {
        if let Some(ref audio) = self.audio {
            audio.reset_stats();
        }
    }

    /// Returns true if per-channel audio effects are enabled.
    pub fn audio_effects_enabled(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.effects_enabled())
    }

    /// Toggle per-channel audio effects on/off. Returns the new state.
    #[allow(dead_code)]
    pub fn toggle_audio_effects(&mut self) -> bool {
        self.audio.as_mut().is_some_and(|a| a.toggle_effects())
    }

    /// Map a tracker channel index to its MIDI channel (0-15).
    pub fn midi_channel_for(&self, tracker_channel: usize) -> u8 {
        let ch = self
            .channels
            .get(tracker_channel)
            .map(|c| c.midi_channel)
            .unwrap_or(tracker_channel as u8);
        ch & 0x0F
    }

    /// Returns true if the channel should produce sound (respects mute and solo state).
    /// Set the track count: the song's patterns (see [`Song::set_channels`])
    /// and the track configs. A solo on a removed track is cleared, since it
    /// would mute every track left. Returns the count set.
    ///
    /// Records its own undo step, holding the configs as well as the song, so
    /// undo brings back a removed track's name and effects. Consecutive calls
    /// fold into one step, so dragging the count is one undo.
    pub fn set_channel_count(&mut self, channels: usize) -> usize {
        // Whatever the current event had pending is a step of its own.
        self.commit_edit();
        let (song, tracks) = (self.song.clone(), self.channels.clone());
        let channels = self.song.set_channels(channels);
        self.sync_channel_configs();
        if song.channels != channels {
            self.history.push_from(
                EditSource::new("song.channels", 0),
                Edit::Group(vec![
                    Edit::Structure(Box::new(StructureEdit {
                        before: song,
                        after: self.song.clone(),
                    })),
                    Edit::Tracks(Box::new(TracksEdit {
                        before: tracks,
                        after: self.channels.clone(),
                    })),
                ]),
            );
            self.dirty = true;
        }
        channels
    }

    /// Give every track in the song a config, and only those. Undo restores
    /// the song but not the configs, which live outside it, so an undone
    /// channel reduction left tracks with none.
    fn sync_channel_configs(&mut self) {
        let channels = self.song.channels;
        while self.channels.len() < channels {
            let idx = self.channels.len();
            self.channels.push(ChannelConfig::new(idx as u8));
        }
        self.channels.truncate(channels);
        if self.solo_channel.is_some_and(|ch| ch >= channels) {
            self.solo_channel = None;
        }
    }

    pub fn is_channel_audible(&self, channel: usize) -> bool {
        if let Some(solo) = self.solo_channel {
            return channel == solo;
        }
        self.channels.get(channel).is_none_or(|c| !c.muted)
    }

    /// Push every channel's effects parameters to the audio engine. Used
    /// after loading a song, when all channel state changes at once.
    pub fn push_all_channel_effects(&mut self) {
        if let Some(ref mut audio) = self.audio {
            for (ch, cfg) in self.channels.iter().enumerate() {
                if ch >= crate::audio::channel_effects::MAX_EFFECT_CHANNELS {
                    break;
                }
                audio.set_channel_effects(ch as u8, &cfg.effects_params);
            }
        }
        self.push_all_channel_pans();
    }

    /// Push every send bus's parameters to the audio engine.
    pub fn push_all_send_bus_params(&mut self) {
        if let Some(ref mut audio) = self.audio {
            for (bus, params) in self.send_bus_params.iter().enumerate() {
                audio.set_send_bus_params(bus as u8, params);
            }
        }
    }

    /// Compute the pitch bend value per semitone for a channel, based on its active instrument's
    /// pitch bend range setting.
    pub fn channel_pitch_bend_per_semitone(&self, ch: usize) -> f64 {
        let range = self
            .engine
            .channel_states
            .get(ch)
            .and_then(|cs| cs.active_instrument)
            .and_then(|idx| self.instruments.get(idx as usize))
            .and_then(|inst| inst.pitch_bend_range)
            .unwrap_or(DEFAULT_PITCH_BEND_RANGE);
        (PITCH_BEND_CENTER as f64) / range
    }

    /// Returns true if the instrument at the given index has a sample loaded.
    #[allow(dead_code)]
    pub fn instrument_has_sample(&self, inst: usize) -> bool {
        self.instruments
            .get(inst)
            .and_then(Instrument::sample_index)
            .and_then(|idx| self.sample_bank.get(idx))
            .is_some()
    }

    // -----------------------------------------------------------------------
    // Playback
    // -----------------------------------------------------------------------

    /// Enable or disable Ableton Link synchronization.
    pub fn toggle_link(&mut self) {
        if self.link.is_enabled() {
            self.link.disable();
        } else {
            self.link.enable();
        }
    }

    /// Return every channel's voices to their instruments' filter and drive
    /// and to the track's pan, as a reset engine assumes, so previews and
    /// the next play start clean.
    fn reset_channel_timbre(&mut self) {
        if let Some(ref mut audio) = self.audio {
            for ch in 0..MAX_CHANNELS as u8 {
                audio.channel_timbre(None, ch, crate::types::Timbre::default());
            }
        }
        self.push_all_channel_pans();
    }

    /// Set track `ch`'s pan, -1 left to 1 right, and apply it now.
    pub fn set_channel_pan(&mut self, ch: usize, pan: f32) {
        let Some(cfg) = self.channels.get_mut(ch) else {
            return;
        };
        cfg.pan = pan.clamp(-1.0, 1.0);
        let pan = cfg.pan;
        if let Some(ref mut audio) = self.audio {
            audio.channel_pan(None, ch as u8, pan);
        }
        self.sync_engine_channel_info();
        self.dirty = true;
    }

    /// Push every track's pan to the audio engine.
    fn push_all_channel_pans(&mut self) {
        if let Some(ref mut audio) = self.audio {
            for (ch, cfg) in self.channels.iter().enumerate().take(16) {
                audio.channel_pan(None, ch as u8, cfg.pan);
            }
        }
    }

    /// Toggle playback: start from the given position if stopped, or stop if playing.
    pub fn toggle_playback(&mut self, start_order: usize, start_row: usize) {
        if self.playing {
            self.stop();
        } else {
            self.play(start_order, start_row);
        }
    }

    /// Start playback from the given order and row position.
    pub fn play(&mut self, start_order: usize, start_row: usize) {
        self.reset_audio_stats();
        self.playing = true;
        self.engine.reset(&self.song, start_order, start_row);
        self.reset_channel_timbre();
        // A device plugged in since its instrument last played.
        self.midi.retry_named_ports();
        self.sync_engine_channel_info();
        self.timing.reset();
        self.timing.last_tick = Some(Instant::now());
        // Anchor the scheduler to the device clock so the first tick sounds
        // at the next callback rather than being treated as overdue.
        if let Some(ref audio) = self.audio {
            let now_frame = audio.frame_clock();
            self.timing.next_tick_frame = now_frame;
            self.timing.last_clock_frame = now_frame;
        }
        if self.link.is_enabled() {
            self.timing.last_link_beat = self.link.beat_at_time_now();
            self.link.request_play();
        }
        let _ = self.midi.send_start();
    }

    /// Stop playback, reset pitch bends, and send all-notes-off.
    pub fn stop(&mut self) {
        self.playing = false;
        self.timing.last_tick = None;
        // Anything already queued ahead of the audio clock must not sound
        // after the transport has stopped.
        self.timing.scheduled_positions.clear();
        self.scheduled_frame = None;
        for ch in 0..self.engine.channel_states.len() {
            self.send_pitch_bend(ch as u8, PITCH_BEND_CENTER);
        }
        for ch in 0..MAX_CHANNELS {
            if std::mem::take(&mut self.volume_sent[ch]) {
                self.send_cc(ch as u8, 7, MIDI_DEFAULT_CHANNEL_VOLUME);
            }
        }
        self.reset_channel_timbre();
        self.send_all_notes_off();
        let _ = self.midi.send_stop();

        if self.link.is_enabled() {
            self.link.request_stop();
        }
    }

    /// Poll Ableton Link for tempo changes and apply them to the song.
    pub fn sync_link(&mut self) {
        if !self.link.is_enabled() {
            return;
        }

        if let Some(new_tempo) = self.link.poll_tempo_change() {
            let new_bpm = new_tempo.round() as u16;
            if new_bpm != self.song.bpm && (32..=300).contains(&new_bpm) {
                self.song.bpm = new_bpm;
                self.engine.bpm = new_tempo;
            }
        }
    }

    /// Tempo and speed as heard: the engine's while playing, which `TPO`
    /// and `SPD` change, otherwise the song's.
    pub fn live_tempo(&self) -> (f64, u8) {
        if self.playing {
            (self.engine.bpm, self.engine.speed)
        } else {
            (self.song.bpm as f64, self.song.speed)
        }
    }

    /// Push current channel mute/solo/volume state into the engine.
    pub fn sync_engine_channel_info(&mut self) {
        let infos: Vec<crate::engine::ChannelInfo> = self
            .channels
            .iter()
            .enumerate()
            .map(|(i, ch)| crate::engine::ChannelInfo {
                audible: self.is_channel_audible(i),
                volume_scale: ch.volume,
                default_instrument: ch.default_instrument,
                pan: ch.pan,
            })
            .collect();
        self.engine.set_channel_info(infos);
        self.engine
            .set_instrument_mods(self.instruments.iter().map(|i| i.mods).collect());
    }

    /// Drive the playback tick accumulator. Returns true if at least one tick was processed.
    pub fn tick_playback(&mut self) -> bool {
        if !self.playing {
            return false;
        }

        if self.clock_mode == ClockMode::ExternalMidi {
            return false;
        }

        // Link beat-timeline mode
        if self.link.is_enabled() {
            return self.tick_playback_link();
        }

        // Audio-clock mode: schedule ticks against the device's frame counter
        // and stamp each event with the frame it should sound at. Playback
        // timing then depends on the audio device, not on how often the UI
        // thread happens to call this.
        if self.audio.is_some() {
            return self.tick_playback_audio_clock();
        }

        // Wall-clock fallback: no audio device, so there is no frame counter
        // to schedule against. Used for MIDI-only playback and headless runs.
        self.tick_playback_wall_clock()
    }

    /// Frames between two ticks at the given tick length and sample rate.
    ///
    /// Always at least one frame: a zero advance would spin the scheduler
    /// loop forever at absurd tempos.
    pub fn frames_per_tick(seconds_per_tick: f64, sample_rate: f64) -> u64 {
        (seconds_per_tick * sample_rate).round().max(1.0) as u64
    }

    /// Drive playback from the audio device's frame clock.
    fn tick_playback_audio_clock(&mut self) -> bool {
        let (now_frame, sample_rate) = match self.audio {
            Some(ref audio) => (audio.frame_clock(), audio.sample_rate()),
            None => return false,
        };
        if sample_rate <= 0.0 {
            return false;
        }

        // Elapsed time since the last call, measured in frames actually
        // consumed by the device.
        let elapsed_frames = now_frame.saturating_sub(self.timing.last_clock_frame);
        self.timing.last_clock_frame = now_frame;
        let elapsed = elapsed_frames as f64 / sample_rate;
        self.timing.playback_elapsed += elapsed;
        self.emit_midi_clock(elapsed);

        // Never schedule into the past: if the device ran on while we were
        // stalled, catch up to now rather than firing a burst of late events.
        if self.timing.next_tick_frame < now_frame {
            self.timing.next_tick_frame = now_frame;
        }

        let horizon = now_frame + (SCHEDULER_LOOKAHEAD_SECS * sample_rate) as u64;
        let mut ticked = false;
        while self.timing.next_tick_frame <= horizon {
            let frame = self.timing.next_tick_frame;
            self.scheduled_frame = Some(frame);
            let is_row_start = self.engine.tick == 0;
            self.process_tick();
            self.scheduled_frame = None;

            if is_row_start {
                // `sounding_*` names the row just triggered; `order`/`row`
                // have already moved on to the next one.
                self.record_scheduled_position(
                    frame,
                    self.engine.sounding_order,
                    self.engine.sounding_row,
                );
            }

            // Read the tick length after processing: a speed or tempo effect
            // on this tick applies from here on.
            let spt = self.engine.seconds_per_tick(&self.song);
            let advance = Self::frames_per_tick(spt, sample_rate);
            self.timing.next_tick_frame = frame + advance;
            ticked = true;
        }

        self.expire_scheduled_positions(now_frame);
        ticked
    }

    /// Drive playback from wall-clock deltas. Used when no audio device is
    /// available, where there is nothing to be sample-accurate against.
    fn tick_playback_wall_clock(&mut self) -> bool {
        let mut ticked = false;
        let now = Instant::now();
        if let Some(last) = self.timing.last_tick {
            let elapsed = now.duration_since(last).as_secs_f64();
            self.timing.tick_accumulator += elapsed;
            self.timing.playback_elapsed += elapsed;
            self.emit_midi_clock(elapsed);

            // Recompute the tick length each iteration: a speed or tempo
            // change mid-loop must take effect on the following tick.
            while self.timing.tick_accumulator >= self.engine.seconds_per_tick(&self.song) {
                self.timing.tick_accumulator -= self.engine.seconds_per_tick(&self.song);
                self.process_tick();
                ticked = true;
            }
        }
        self.timing.last_tick = Some(now);
        ticked
    }

    /// Drive playback from the Ableton Link beat timeline.
    fn tick_playback_link(&mut self) -> bool {
        let mut ticked = false;
        let beat = self.link.beat_at_time_now();
        let link_ticks = beat * MIDI_CLOCKS_PER_BEAT;
        let last_ticks = self.timing.last_link_beat * MIDI_CLOCKS_PER_BEAT;
        let delta_ticks = link_ticks - last_ticks;
        if delta_ticks > 0.0 {
            let spt = self.engine.seconds_per_tick(&self.song);
            let ticks_per_second = 1.0 / spt;
            let tracker_ticks =
                delta_ticks / (self.engine.bpm * MIDI_CLOCKS_PER_BEAT / 60.0) * ticks_per_second;
            self.timing.tick_accumulator += tracker_ticks * spt;
            self.timing.playback_elapsed +=
                delta_ticks / (self.engine.bpm * MIDI_CLOCKS_PER_BEAT / 60.0);
        }
        self.timing.last_link_beat = beat;

        while self.timing.tick_accumulator >= self.engine.seconds_per_tick(&self.song) {
            self.timing.tick_accumulator -= self.engine.seconds_per_tick(&self.song);
            self.process_tick();
            ticked = true;
        }
        ticked
    }

    /// Emit outgoing MIDI clock pulses for a span of elapsed seconds.
    fn emit_midi_clock(&mut self, elapsed: f64) {
        if !self.midi.clock_enabled {
            return;
        }
        self.timing.clock_tick_accumulator += elapsed;
        let clock_interval = 60.0 / (self.engine.bpm * MIDI_CLOCKS_PER_BEAT);
        if clock_interval <= 0.0 {
            return;
        }
        while self.timing.clock_tick_accumulator >= clock_interval {
            self.timing.clock_tick_accumulator -= clock_interval;
            let _ = self.midi.send_clock();
        }
    }

    /// Remember where the song will be when `frame` becomes audible.
    fn record_scheduled_position(&mut self, frame: u64, order: usize, row: usize) {
        self.timing
            .scheduled_positions
            .push_back(ScheduledPosition { frame, order, row });
        while self.timing.scheduled_positions.len() > MAX_SCHEDULED_POSITIONS {
            self.timing.scheduled_positions.pop_front();
        }
    }

    /// Drop positions the listener has already passed, keeping the most
    /// recent one so `playback_position` always has an answer.
    fn expire_scheduled_positions(&mut self, now_frame: u64) {
        while self.timing.scheduled_positions.len() > 1
            && self.timing.scheduled_positions[1].frame <= now_frame
        {
            self.timing.scheduled_positions.pop_front();
        }
    }

    /// The song position the listener is currently hearing.
    ///
    /// With lookahead scheduling the engine runs ahead of the audio output,
    /// so `engine.order` / `engine.row` describe notes that have been queued
    /// but are not audible yet. UI that follows playback should use this.
    pub fn playback_position(&self) -> (usize, usize) {
        if let Some(ref audio) = self.audio {
            let now_frame = audio.frame_clock();
            let audible = self
                .timing
                .scheduled_positions
                .iter()
                .rev()
                .find(|p| p.frame <= now_frame);
            if let Some(p) = audible {
                return (p.order, p.row);
            }
            if let Some(p) = self.timing.scheduled_positions.front() {
                // Nothing audible yet: report the first queued position
                // rather than a row that has not been reached.
                return (p.order, p.row);
            }
        }
        (self.engine.sounding_order, self.engine.sounding_row)
    }

    /// Process a single sub-tick: drive engine and dispatch events.
    pub fn process_tick(&mut self) {
        self.engine.process_tick(&self.song);
        let events = self.engine.drain_events();
        self.dispatch_engine_events(events);
    }

    /// Translate engine events to MIDI/audio output.
    pub fn dispatch_engine_events(&mut self, events: Vec<TrackerEvent>) {
        for event in events {
            match event {
                TrackerEvent::NoteOn {
                    channel,
                    midi_note,
                    velocity,
                    instrument,
                    sample_offset,
                    chord,
                } => {
                    self.route_note_on(
                        channel as u8,
                        midi_note,
                        velocity,
                        instrument,
                        sample_offset,
                        chord,
                        false,
                    );
                }
                TrackerEvent::NoteOff { channel } => {
                    self.send_channel_note_off(channel as u8);
                }
                TrackerEvent::PitchBend {
                    channel,
                    semitone_offset,
                } => {
                    let pb_per_semi = self.channel_pitch_bend_per_semitone(channel);
                    let bend = (semitone_offset * pb_per_semi) as i32;
                    let value =
                        (PITCH_BEND_CENTER as i32 + bend).clamp(0, PITCH_BEND_MAX as i32) as u16;
                    self.send_pitch_bend(channel as u8, value);
                    // The bend reaches the SF2 and MIDI out; the built-in
                    // synth and samples take the offset itself, as render
                    // applies it.
                    let at = self.scheduled_frame;
                    if let Some(ref mut audio) = self.audio {
                        audio.channel_pitch(at, channel as u8, semitone_offset as f32);
                    }
                }
                TrackerEvent::VolumeReset { channel } => {
                    self.send_cc(channel as u8, 7, MIDI_DEFAULT_CHANNEL_VOLUME);
                    if let Some(sent) = self.volume_sent.get_mut(channel) {
                        *sent = false;
                    }
                }
                TrackerEvent::VolumeChange { channel, volume } => {
                    if let Some(sent) = self.volume_sent.get_mut(channel) {
                        *sent = true;
                    }
                    self.send_cc(channel as u8, 7, volume);
                    let at = self.scheduled_frame;
                    if let Some(ref mut audio) = self.audio {
                        audio.channel_volume(at, channel as u8, volume);
                    }
                }
                TrackerEvent::MidiCC {
                    channel,
                    controller,
                    value,
                } => {
                    self.send_cc(channel as u8, controller, value);
                }
                // Built-in voices only: neither a SoundFont nor MIDI out has
                // a filter this can address (`docs/dev/g6-modulation.md`).
                TrackerEvent::Timbre { channel, timbre } => {
                    let at = self.scheduled_frame;
                    if let Some(ref mut audio) = self.audio {
                        audio.channel_timbre(at, channel as u8, timbre);
                    }
                }
                TrackerEvent::Pan { channel, pan } => {
                    let pan = ChannelConfig::pan_of(pan);
                    self.send_cc(channel as u8, 10, ChannelConfig::pan_cc(pan));
                    let at = self.scheduled_frame;
                    if let Some(ref mut audio) = self.audio {
                        audio.channel_pan(at, channel as u8, pan);
                    }
                }
                TrackerEvent::ProgramChange { channel, program } => {
                    self.send_program_change(channel as u8, program);
                }
                // The engine holds the playing tempo. Writing it into the
                // song would make the next play start from it, and the next
                // save store it, without the song being marked changed.
                TrackerEvent::SpeedChanged { .. } => {}
                TrackerEvent::TempoChanged { bpm } => {
                    if self.link.is_enabled() {
                        self.link.set_tempo(bpm);
                    }
                }
                TrackerEvent::RowAdvanced { .. } | TrackerEvent::GenerationAdvanced { .. } => {}
            }
        }
    }

    // -- External MIDI clock sync --

    /// Switch between internal and external MIDI clock mode.
    pub fn toggle_clock_mode(&mut self) {
        self.clock_mode = match self.clock_mode {
            ClockMode::Internal => ClockMode::ExternalMidi,
            ClockMode::ExternalMidi => ClockMode::Internal,
        };
    }

    /// Process an incoming external MIDI clock pulse (advances playback when in external mode).
    ///
    /// An engine tick is one MIDI clock: 24 per beat, the rate clock output
    /// sends at. So each pulse is one tick.
    pub fn handle_external_clock(&mut self) {
        if self.clock_mode != ClockMode::ExternalMidi || !self.playing {
            return;
        }
        self.process_tick();
        let spt = self.engine.seconds_per_tick(&self.song);
        self.timing.playback_elapsed += spt;
    }

    /// Handle an external MIDI Start message (reset and begin playback).
    pub fn handle_external_start(&mut self) {
        if self.clock_mode != ClockMode::ExternalMidi {
            return;
        }
        self.reset_audio_stats();
        self.playing = true;
        self.engine.reset(&self.song, 0, 0);
        self.reset_channel_timbre();
        self.sync_engine_channel_info();
        self.timing.playback_elapsed = 0.0;
    }

    /// Handle an external MIDI Stop message (halt playback and silence notes).
    pub fn handle_external_stop(&mut self) {
        if self.clock_mode != ClockMode::ExternalMidi {
            return;
        }
        self.playing = false;
        for ch in 0..self.engine.channel_states.len() {
            self.send_pitch_bend(ch as u8, PITCH_BEND_CENTER);
        }
        self.send_all_notes_off();
    }

    /// Handle an external MIDI Continue message (resume playback from current position).
    pub fn handle_external_continue(&mut self) {
        if self.clock_mode != ClockMode::ExternalMidi {
            return;
        }
        self.playing = true;
    }

    // -----------------------------------------------------------------------
    // Sound output helpers (dispatch to MIDI + optional audio engine)
    // -----------------------------------------------------------------------

    /// Open the MIDI output port listed as `name` and remember it as the
    /// user's choice. `External` instruments send only to a chosen port.
    pub fn select_midi_port(&mut self, name: &str) -> Result<()> {
        self.midi
            .connect_by_name(name)
            .map_err(|source| Error::MidiPort {
                name: name.to_string(),
                source,
            })?;
        self.midi.user_selected = true;
        crate::config::save_midi_out_port(name);
        self.external_fallback_reported = false;
        Ok(())
    }

    /// A message for the frontend to show once, if there is one.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    /// The port and MIDI channel a track's MIDI messages go to: where its
    /// last external note went, else the session port on its channel.
    fn midi_out(&self, track: u8) -> (PortId, u8) {
        self.external_out
            .get(track as usize)
            .copied()
            .flatten()
            .unwrap_or_else(|| (PortId::Session, self.midi_channel_for(track as usize)))
    }

    /// Open the ports instruments name, so the first note to each does not
    /// wait for it.
    fn open_instrument_ports(&mut self) {
        for inst in &self.instruments {
            if let InstrumentKind::Midi {
                output: crate::types::MidiOutput::External { port: Some(name) },
                ..
            } = &inst.kind
            {
                self.midi.named_port(name);
            }
        }
    }

    /// Where an `External` instrument's note goes: the session port, or the
    /// port it names. `None` when that port is absent, after saying so once.
    fn external_port(&mut self, name: Option<&str>) -> Option<PortId> {
        let Some(name) = name else {
            if self.midi.user_selected {
                return Some(PortId::Session);
            }
            if !self.external_fallback_reported {
                self.external_fallback_reported = true;
                self.notice = Some(
                    "No MIDI output port selected: external instruments play built in".to_string(),
                );
            }
            return None;
        };
        let id = self.midi.named_port(name);
        if self.midi.is_present(id) {
            return Some(id);
        }
        if !self.missing_ports_reported.contains(&id) {
            self.missing_ports_reported.push(id);
            self.notice = Some(format!(
                "MIDI port '{name}' is not present: its instruments play built in"
            ));
        }
        None
    }

    /// Send an `External` instrument's note to `port`: its program first if
    /// the channel has another, then the note.
    fn send_external_note(
        &mut self,
        track: u8,
        port: PortId,
        out: Option<u8>,
        program: u8,
        note: u8,
        velocity: u8,
    ) {
        let base = self.midi_channel_for(track as usize);
        let out = out.unwrap_or(base) & 0x0F;
        if let Some(slot) = self.external_out.get_mut(track as usize) {
            *slot = (port != PortId::Session || out != base).then_some((port, out));
        }
        let _ = self.midi.program_if_changed(port, out, program);
        let _ = self.midi.note_on_to(port, out, note, velocity);
    }

    /// Send a note-on to a track's current voice: the SF2 on its MIDI
    /// channel if one is loaded, else the built-in synth with the track's
    /// program.
    pub fn send_note_on(&mut self, track: u8, note: u8, velocity: u8) {
        let at = self.scheduled_frame;
        let sf2_ch = self.midi_channel_for(track as usize);
        if let Some(ref mut audio) = self.audio {
            let channel = if audio.has_sf2() { sf2_ch } else { track };
            match at {
                Some(frame) => audio.note_on_at(frame, channel, note, velocity),
                None => audio.note_on(channel, note, velocity),
            }
        }
    }

    /// Send a note-on to wherever the instrument plays: see
    /// [`crate::routing::route`].
    pub fn send_note_on_with_instrument(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        instrument: Option<u8>,
    ) {
        self.route_note_on(channel, note, velocity, instrument, 0, [None; 4], false);
    }

    /// [`Self::send_note_on_with_instrument`], starting a sample
    /// `sample_offset`/256 of the way into its played span (`OFS`), with
    /// `chord`'s notes beside it (`CHD`).
    #[allow(clippy::too_many_arguments)]
    fn route_note_on(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        instrument: Option<u8>,
        sample_offset: u8,
        chord: crate::types::Chord,
        stack: bool,
    ) {
        use crate::audio::AddedVoice;
        use crate::routing::{route, Route};
        // A stacked note is added beside the track's notes, as a chord's
        // are, instead of replacing them.
        let extras = stack
            .then_some(note)
            .into_iter()
            .chain(chord.into_iter().flatten());

        // Where this track's last external note went.
        let prev_out = self.midi_out(channel);
        // Sequencer-driven notes carry the frame they should sound at;
        // anything else (preview, live MIDI) sounds immediately.
        let at = self.scheduled_frame;

        // The port is resolved before `route` borrows the instrument table.
        let inst = self.instruments.get(instrument.unwrap_or(0) as usize);
        let port_name = match route(inst, instrument.is_some(), &self.sample_bank) {
            Route::External { port, .. } => Some(port.map(str::to_string)),
            _ => None,
        };
        let port = port_name.map(|name| self.external_port(name.as_deref()));
        let inst = self.instruments.get(instrument.unwrap_or(0) as usize);
        let routed = route(inst, instrument.is_some(), &self.sample_bank);
        let next_out = match (&routed, port) {
            (Route::External { channel: out, .. }, Some(Some(port))) => Some((
                port,
                out.unwrap_or(self.midi_channel_for(channel as usize)) & 0x0F,
            )),
            _ => None,
        };
        // A track plays one note: its last external note stops when the next
        // one plays anywhere else.
        if next_out != Some(prev_out) {
            let _ = self.midi.channel_note_off_to(prev_out.0, prev_out.1);
        }
        if next_out.is_none() {
            if let Some(slot) = self.external_out.get_mut(channel as usize) {
                *slot = None;
            }
        }

        let params = match routed {
            Route::Sample(sid, fx) => {
                if let Some(ref mut audio) = self.audio {
                    match at {
                        _ if stack => {}
                        // A note from a pattern row takes the channel over,
                        // the way a tracker channel has always worked.
                        Some(frame) => audio.sample_note_on_at(
                            frame,
                            sid,
                            note,
                            velocity,
                            channel,
                            NewNoteAction::Cut,
                            sample_offset,
                            fx,
                        ),
                        // Previews and live MIDI are not pattern rows, so
                        // they stack and a chord stays a chord.
                        None => audio.sample_note_on(
                            sid,
                            note,
                            velocity,
                            channel,
                            NewNoteAction::Continue,
                            sample_offset,
                            fx,
                        ),
                    }
                    // Chord notes join the note rather than cutting it.
                    for n in extras {
                        let action = NewNoteAction::Continue;
                        match at {
                            Some(frame) => audio.sample_note_on_at(
                                frame,
                                sid,
                                n,
                                velocity,
                                channel,
                                action,
                                sample_offset,
                                fx,
                            ),
                            None => audio.sample_note_on(
                                sid,
                                n,
                                velocity,
                                channel,
                                action,
                                sample_offset,
                                fx,
                            ),
                        }
                    }
                }
                return;
            }
            Route::Synth(params) => params.clone(),
            Route::Preset(program) => {
                let sf2_ch = self.midi_channel_for(channel as usize);
                if let Some(audio) = self.audio.as_mut().filter(|a| a.has_sf2()) {
                    if !stack {
                        audio.sf2_program_note_on(at, sf2_ch, program, note, velocity);
                    }
                    for n in extras {
                        audio.add_note(at, sf2_ch, n, velocity, AddedVoice::Sf2);
                    }
                    return;
                }
                crate::audio::synth::SynthParams::from_patch(program)
            }
            Route::ChannelVoice => {
                if !stack {
                    self.send_note_on(channel, note, velocity);
                }
                let sf2_ch = self.midi_channel_for(channel as usize);
                if let Some(ref mut audio) = self.audio {
                    // As `send_note_on` picks it.
                    let ch = if audio.has_sf2() { sf2_ch } else { channel };
                    for n in extras {
                        audio.add_note(at, ch, n, velocity, AddedVoice::Channel);
                    }
                }
                return;
            }
            Route::External {
                program,
                channel: out,
                ..
            } => {
                // `port` is `Some(None)` when its port is absent, which
                // `external_port` has reported.
                if let Some(Some(port)) = port {
                    if !stack {
                        self.send_external_note(channel, port, out, program, note, velocity);
                    }
                    let (port, out) = self.midi_out(channel);
                    for n in extras {
                        let _ = self.midi.add_note_to(port, out, n, velocity);
                    }
                    return;
                }
                let sf2_ch = self.midi_channel_for(channel as usize);
                if let Some(audio) = self.audio.as_mut().filter(|a| a.has_sf2()) {
                    if !stack {
                        audio.sf2_program_note_on(at, sf2_ch, program, note, velocity);
                    }
                    for n in extras {
                        audio.add_note(at, sf2_ch, n, velocity, AddedVoice::Sf2);
                    }
                    return;
                }
                crate::audio::synth::SynthParams::from_patch(program)
            }
            Route::Silent => return,
        };
        if let Some(ref mut audio) = self.audio {
            match at {
                _ if stack => {}
                Some(frame) => {
                    audio.note_on_with_params_at(frame, channel, note, velocity, &params)
                }
                None => audio.note_on_with_params(channel, note, velocity, &params),
            }
            for n in extras {
                let voice = AddedVoice::Synth(Box::new(params.clone()));
                audio.add_note(at, channel, n, velocity, voice);
            }
        }
    }

    /// Stop a track's notes: built-in synth and samples by track, SF2 and
    /// MIDI out by its MIDI channel.
    pub fn send_channel_note_off(&mut self, track: u8) {
        let at = self.scheduled_frame;
        let (port, out) = self.midi_out(track);
        let _ = self.midi.channel_note_off_to(port, out);
        let sf2_ch = self.midi_channel_for(track as usize);
        if let Some(ref mut audio) = self.audio {
            match at {
                Some(frame) => {
                    audio.note_off_all_channel_at(frame, track, sf2_ch);
                    audio.sample_note_off_channel_at(frame, track);
                }
                None => {
                    audio.note_off_all_channel(track, sf2_ch);
                    audio.sample_note_off_channel(track);
                }
            }
        }
    }

    /// Stop one note on a track.
    pub fn send_note_off(&mut self, track: u8, note: u8) {
        let (port, out) = self.midi_out(track);
        let _ = self.midi.note_off_to(port, out, note);
        let sf2_ch = self.midi_channel_for(track as usize);
        if let Some(ref mut audio) = self.audio {
            audio.note_off(track, sf2_ch, note);
            audio.sample_note_off(track, note);
        }
    }

    /// Play a short preview note (auto-expires after a timeout).
    pub fn preview_note(&mut self, channel: u8, note: u8, velocity: u8) {
        self.preview_note_with_instrument(channel, note, velocity, None);
    }

    /// Play a short preview note routed through a specific instrument.
    pub fn preview_note_with_instrument(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        instrument: Option<u8>,
    ) {
        // The same note again restarts it.
        if let Some(i) = self
            .preview_notes
            .iter()
            .position(|p| p.channel == channel && p.note == note)
        {
            if self.preview_notes.remove(i).needs_note_off {
                self.send_note_off(channel, note);
            }
        }
        // Previews through another instrument on this track end; the rest
        // are joined.
        let stack = self
            .preview_notes
            .iter()
            .any(|p| p.channel == channel && p.instrument == instrument);
        if !stack && self.preview_notes.iter().any(|p| p.channel == channel) {
            self.preview_notes.retain(|p| p.channel != channel);
            self.send_channel_note_off(channel);
        }
        if self.preview_notes.len() >= MAX_PREVIEW_NOTES {
            let oldest = self.preview_notes.remove(0);
            if oldest.needs_note_off {
                self.send_note_off(oldest.channel, oldest.note);
            }
        }
        let needs_note_off = !self.instrument_is_one_shot_sample(instrument);
        if stack || instrument.is_some() {
            self.route_note_on(channel, note, velocity, instrument, 0, [None; 4], stack);
        } else {
            self.send_note_on(channel, note, velocity);
        }
        self.preview_notes.push(PreviewNote {
            channel,
            note,
            instrument,
            started: Instant::now(),
            needs_note_off,
        });
    }

    /// Silence each preview note whose timeout has elapsed.
    pub fn expire_preview_note(&mut self) {
        let timeout = std::time::Duration::from_millis(PREVIEW_NOTE_TIMEOUT_MS);
        // A one-shot ends on its own; its record is dropped once the voice
        // has long since ended.
        let one_shot = std::time::Duration::from_millis(PREVIEW_ONE_SHOT_MAX_MS);
        let mut i = 0;
        while i < self.preview_notes.len() {
            let preview = self.preview_notes[i];
            let limit = if preview.needs_note_off {
                timeout
            } else {
                one_shot
            };
            if preview.started.elapsed() > limit {
                self.preview_notes.remove(i);
                if preview.needs_note_off {
                    self.send_note_off(preview.channel, preview.note);
                }
            } else {
                i += 1;
            }
        }
        // Both frontends call this every UI frame, which makes it the natural
        // place to free whatever the audio thread has handed back.
        if let Some(ref mut audio) = self.audio {
            audio.reclaim_garbage();
        }
    }

    /// Send all-notes-off to MIDI and the audio engine (panic/silence).
    pub fn send_all_notes_off(&mut self) {
        let _ = self.midi.all_notes_off();
        if let Some(ref mut audio) = self.audio {
            audio.note_off_all();
            audio.sample_note_off_all();
        }
    }

    /// Send a track's Control Change to MIDI out and the SF2, on its MIDI
    /// channel.
    pub fn send_cc(&mut self, track: u8, controller: u8, value: u8) {
        let (port, out) = self.midi_out(track);
        let _ = self.midi.send_cc_to(port, out, controller, value);
        let sf2_ch = self.midi_channel_for(track as usize);
        let at = self.scheduled_frame;
        if let Some(ref mut audio) = self.audio {
            audio.send_cc(at, sf2_ch, controller, value);
        }
    }

    /// Send a track's Program Change to MIDI out and the SF2 on its MIDI
    /// channel, and to its built-in voice.
    pub fn send_program_change(&mut self, track: u8, program: u8) {
        let (port, out) = self.midi_out(track);
        let _ = self.midi.program_change_to(port, out, program);
        let sf2_ch = self.midi_channel_for(track as usize);
        let at = self.scheduled_frame;
        if let Some(ref mut audio) = self.audio {
            audio.program_change(at, track, sf2_ch, program);
        }
    }

    /// Send a track's Pitch Bend to MIDI out and the SF2, on its MIDI
    /// channel. The built-in synth and samples take the semitone offset
    /// instead, through `AudioEngine::channel_pitch`.
    pub fn send_pitch_bend(&mut self, track: u8, value: u16) {
        let (port, out) = self.midi_out(track);
        let _ = self.midi.pitch_bend_to(port, out, value);
        let sf2_ch = self.midi_channel_for(track as usize);
        let at = self.scheduled_frame;
        if let Some(ref mut audio) = self.audio {
            audio.pitch_bend(at, sf2_ch, value);
        }
    }

    // -----------------------------------------------------------------------
    // Note recording (used by frontends for step/punch-in recording)
    // -----------------------------------------------------------------------

    /// Record a note into the pattern at the given position (punch-in recording).
    /// Auto-fills instrument from the channel's default, if it has one.
    /// Returns true if the note was recorded.
    /// The instrument a note entered at this cell should sound with.
    ///
    /// Tracker instrument columns are sticky: a note with a blank instrument
    /// plays whatever the column last named. rtrack's engine does not infer
    /// that at playback time, so note entry resolves it and writes it into
    /// the cell, which keeps what you hear while editing identical to what
    /// you hear on playback.
    ///
    /// Resolution order:
    /// 1. The track's default instrument -- this is the "currently selected
    ///    instrument" behaviour.
    /// 2. Whatever the cell already names, so re-entering a note over an
    ///    existing one keeps its sound.
    /// 3. The nearest instrument above it in the same channel column.
    ///
    /// Step 3 is what makes a sliced sample usable: the slices are separate
    /// instruments, the track is often a plain Midi-typed one, and without it
    /// every newly entered note fell through to the built-in synth.
    pub fn resolve_edit_instrument(
        &self,
        sheet: impl Into<Sheet>,
        row: usize,
        channel: usize,
    ) -> Option<u8> {
        let order = sheet.into();
        if let Some(inst) = self.track_default_instrument(channel) {
            return Some(inst);
        }
        if let Some(inst) = self.song.cell_at(order, row, channel).instrument {
            return Some(inst);
        }
        (0..row)
            .rev()
            .find_map(|r| self.song.cell_at(order, r, channel).instrument)
    }

    /// True if this instrument plays a sample that ends by itself.
    fn instrument_is_one_shot_sample(&self, instrument: Option<u8>) -> bool {
        let Some(idx) = instrument else {
            return false;
        };
        let Some(sample_index) = self
            .instruments
            .get(idx as usize)
            .and_then(Instrument::sample_index)
        else {
            return false;
        };
        match self.sample_bank.get(sample_index) {
            Some(sample) => !sample.loop_enabled,
            None => false,
        }
    }

    /// The track's default instrument, if it has one.
    fn track_default_instrument(&self, channel: usize) -> Option<u8> {
        self.channels.get(channel)?.default_instrument
    }

    /// A five-character label for a track header, from the kind of its
    /// default instrument: `[SMP]`, `[SYN]`, `[MID]`, `[EXT]`, or `[---]`.
    pub fn track_label(&self, channel: usize) -> &'static str {
        let inst = self
            .track_default_instrument(channel)
            .and_then(|i| self.instruments.get(i as usize));
        match inst.map(|i| &i.kind) {
            None => "[---]",
            Some(InstrumentKind::Sample { .. }) => "[SMP]",
            Some(InstrumentKind::Synth(_)) => "[SYN]",
            Some(InstrumentKind::Midi { output, .. }) if output.is_builtin() => "[MID]",
            Some(InstrumentKind::Midi { .. }) => "[EXT]",
        }
    }

    /// Preview a note as it will sound at a particular cell.
    ///
    /// Use this rather than [`TrackerCore::preview_note`] for anything driven
    /// by the edit cursor: it routes through the same instrument the note
    /// will use on playback, so a sample track previews its sample instead of
    /// falling back to the built-in synth.
    pub fn preview_note_for_cell(
        &mut self,
        sheet: impl Into<Sheet>,
        row: usize,
        channel: usize,
        note: u8,
        velocity: u8,
    ) {
        let instrument = self.resolve_edit_instrument(sheet, row, channel);
        self.preview_note_with_instrument(channel as u8, note, velocity, instrument);
    }

    pub fn record_note_at(
        &mut self,
        sheet: impl Into<Sheet>,
        row: usize,
        channel: usize,
        note: u8,
        velocity: u8,
    ) -> bool {
        let note_index = note % SEMITONES_PER_OCTAVE;
        let octave = note / SEMITONES_PER_OCTAVE;
        let note_val = match NoteValue::from_index(note_index) {
            Some(v) => v,
            None => return false,
        };
        let order = sheet.into();
        if self.song.address(order, row, channel).is_none() {
            return false;
        }
        let tracker_note = Note::On {
            value: note_val,
            octave,
        };
        // Resolve the instrument the same way manual note entry does, so a
        // recorded note sounds like the ones around it.
        let auto_inst = self.resolve_edit_instrument(order, row, channel);
        let mut cell = *self.song.cell_at(order, row, channel);
        cell.note = Some(tracker_note);
        cell.volume = Some(velocity);
        if let Some(inst) = auto_inst {
            cell.instrument = Some(inst);
        }
        self.song.set_cell(order, row, channel, cell);
        self.dirty = true;
        true
    }

    /// Record a note-off at the given position (punch-in recording).
    pub fn record_note_off_at(&mut self, sheet: impl Into<Sheet>, row: usize, channel: usize) {
        let order = sheet.into();
        if self.song.address(order, row, channel).is_none() {
            return;
        }
        let mut cell = *self.song.cell_at(order, row, channel);
        cell.note = Some(Note::Off);
        self.song.set_cell(order, row, channel, cell);
        self.dirty = true;
    }

    /// Handle incoming MIDI CC: apply learned mappings or forward as thru.
    /// Returns Some(message) if a MIDI learn binding was made.
    pub fn handle_midi_cc(&mut self, controller: u8, value: u8, thru_track: u8) -> Option<String> {
        // MIDI learn: if waiting for a CC, bind it
        if let Some((ch, param)) = self.midi_learn_pending.take() {
            self.midi_cc_mappings
                .retain(|m| m.cc != controller && !(m.channel == ch && m.param == param));
            self.midi_cc_mappings.push(MidiCcMapping {
                cc: controller,
                channel: ch,
                param,
            });
            return Some(format!(
                "Mapped CC{} -> {} (ch {})",
                controller,
                param.name(),
                ch + 1
            ));
        }

        // Apply any learned CC mappings
        let mut applied = false;
        for mapping in &self.midi_cc_mappings {
            if mapping.cc == controller {
                let ch = mapping.channel;
                if ch < self.channels.len() {
                    mapping
                        .param
                        .apply(&mut self.channels[ch].effects_params, value);
                    if let Some(ref mut audio) = self.audio {
                        audio.set_channel_effects(ch as u8, &self.channels[ch].effects_params);
                    }
                    applied = true;
                }
            }
        }

        if !applied {
            self.send_cc(thru_track, controller, value);
        }
        None
    }

    // -----------------------------------------------------------------------
    // Channel management
    // -----------------------------------------------------------------------

    /// Toggle mute on a channel. Returns a status message.
    /// Toggle mute on a channel, clearing any solo.
    ///
    /// Returns the channel's new muted state, or `None` if the index is out
    /// of range. Wording for the status bar is the frontend's business.
    pub fn toggle_channel_mute(&mut self, channel: usize) -> Option<bool> {
        let ch_cfg = self.channels.get_mut(channel)?;
        self.solo_channel = None;
        ch_cfg.muted = !ch_cfg.muted;
        let muted = ch_cfg.muted;
        if muted {
            self.send_channel_note_off(channel as u8);
        }
        Some(muted)
    }

    /// Toggle solo on a channel. Returns the soloed channel, or `None` if
    /// solo was turned off.
    pub fn toggle_solo(&mut self, channel: usize) -> Option<usize> {
        if self.solo_channel == Some(channel) {
            self.solo_channel = None;
            return None;
        }
        self.solo_channel = Some(channel);
        for ch in 0..self.channels.len() {
            if ch != channel {
                self.send_channel_note_off(ch as u8);
            }
        }
        Some(channel)
    }

    /// Toggle outgoing MIDI clock transmission. Returns whether it is now on.
    pub fn toggle_midi_clock(&mut self) -> bool {
        self.midi.clock_enabled = !self.midi.clock_enabled;
        self.midi.clock_enabled
    }

    /// Map aftertouch pressure to filter cutoff and push to audio engine.
    pub fn apply_aftertouch_to_filter(&mut self, ch: usize, pressure: u8) {
        if ch >= self.channels.len() {
            return;
        }
        let params = &mut self.channels[ch].effects_params;
        if !params.filter_enabled {
            return;
        }
        let t = pressure as f32 / 127.0;
        params.filter_cutoff = 20.0 * (1000.0_f32).powf(t);
        if let Some(ref mut audio) = self.audio {
            audio.set_channel_effects(ch as u8, params);
        }
    }

    // -----------------------------------------------------------------------
    // Sample loading
    // -----------------------------------------------------------------------

    /// Install `bank` as the live bank, on the audio thread too.
    fn set_sample_bank(&mut self, bank: SampleBank) {
        self.sample_bank = Arc::new(bank);
        if let Some(ref mut audio) = self.audio {
            audio.set_sample_bank(Arc::clone(&self.sample_bank));
        }
    }

    /// Load a sample file into a bank slot, as one undo step.
    /// Returns Ok(name) or Err(message).
    pub fn load_sample(&mut self, slot: usize, path: &std::path::Path) -> Result<String> {
        let mut bank = (*self.sample_bank).clone();
        match bank.load(slot, path) {
            Ok(()) => {
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("sample")
                    .to_string();
                self.record_sample_edit(|core| {
                    if slot < core.instruments.len() {
                        core.instruments[slot].play_sample(slot);
                        if core.instruments[slot].name.is_empty() {
                            core.instruments[slot].name = name.clone();
                        }
                    }
                    core.set_sample_bank(bank);
                });
                Ok(name)
            }
            Err(e) => Err(Error::Sample { slot, source: e }),
        }
    }

    /// Load a sample into the slot instrument `idx` plays, or slot `idx` if
    /// it plays none, as one undo step. Returns the slot.
    pub fn load_instrument_sample(&mut self, idx: usize, path: &std::path::Path) -> Result<usize> {
        let slot = self.instruments[idx].sample_index().unwrap_or(idx);
        let mut bank = (*self.sample_bank).clone();
        bank.load(slot, path)
            .map_err(|e| Error::Sample { slot, source: e })?;
        self.record_sample_edit(|core| {
            core.instruments[idx].play_sample(slot);
            core.set_sample_bank(bank);
        });
        Ok(slot)
    }

    /// Load samples from a directory named `<slot>-<name>.wav`, as one undo
    /// step that includes any tempo the directory sets.
    /// Returns how many slots were filled.
    pub fn load_sample_directory(&mut self, dir: &std::path::Path) -> Result<usize> {
        let mut bank = (*self.sample_bank).clone();
        match bank.load_directory(dir) {
            Ok(meta) => Ok(self.record_sample_edit(|core| {
                let mut loaded = 0;
                for (i, sample) in bank.samples.iter().enumerate() {
                    if let Some(s) = sample {
                        loaded += 1;
                        if i < core.instruments.len() {
                            core.instruments[i].play_sample(i);
                            if core.instruments[i].name.is_empty() {
                                core.instruments[i].name = s.name.clone();
                            }
                        }
                    }
                }
                core.set_sample_bank(bank);
                if let Some(bpm) = meta.bpm {
                    core.song.bpm = bpm;
                    if core.link.is_enabled() {
                        core.link.set_tempo(bpm as f64);
                    }
                }
                loaded
            })),
            Err(e) => Err(Error::file(dir, e)),
        }
    }

    /// Load a sample into a slot, also making it that track's default
    /// instrument if the track does not have one yet. One undo step.
    pub fn load_sample_into_slot(&mut self, slot: usize, path: &std::path::Path) -> Result<()> {
        let mut bank = (*self.sample_bank).clone();
        match bank.load(slot, path) {
            Ok(()) => {
                self.record_sample_edit(|core| {
                    if slot < core.instruments.len() {
                        core.instruments[slot].play_sample(slot);
                        if core.instruments[slot].name.is_empty() {
                            core.instruments[slot].name = path
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("sample")
                                .to_string();
                        }
                    }
                    if let Some(ch) = core.channels.get_mut(slot) {
                        if ch.default_instrument.is_none() {
                            ch.default_instrument = Some(slot as u8);
                        }
                    }
                    core.set_sample_bank(bank);
                });
                Ok(())
            }
            Err(e) => Err(Error::Sample { slot, source: e }),
        }
    }

    /// The sample bank, instrument table and track default instruments as
    /// they stand, for undo.
    ///
    /// Slicing rewrites consecutive slots, so an editor needs to be able to
    /// put back what was there. Cheap despite the size: slots are
    /// `Arc<Sample>`, so no audio is copied.
    pub fn snapshot_samples(&self) -> SampleSnapshot {
        SampleSnapshot {
            bank: Arc::clone(&self.sample_bank),
            instruments: self.instruments.clone(),
            default_instruments: self.channels.iter().map(|c| c.default_instrument).collect(),
        }
    }

    /// Put back a snapshot taken by [`TrackerCore::snapshot_samples`].
    pub fn restore_samples(&mut self, snapshot: SampleSnapshot) {
        self.sample_bank = snapshot.bank;
        self.instruments = snapshot.instruments;
        for (ch, inst) in self.channels.iter_mut().zip(snapshot.default_instruments) {
            ch.default_instrument = inst;
        }
        self.sync_engine_channel_info();
        if let Some(ref mut audio) = self.audio {
            audio.set_sample_bank(Arc::clone(&self.sample_bank));
        }
        self.dirty = true;
    }

    // -----------------------------------------------------------------------
    // Undo
    // -----------------------------------------------------------------------

    /// Take a snapshot before an edit, if one is not already pending.
    ///
    /// Called before mutating. The matching [`TrackerCore::commit_edit`]
    /// turns it into a step, so several calls within one input event
    /// collapse into the single step that event deserves.
    pub fn begin_edit(&mut self) {
        if self.pending_edit.is_none() {
            self.pending_edit = Some(PendingEdit {
                song: self.song.clone(),
                samples: None,
            });
            // The edit has begun, so the branch that was undone is already
            // unreachable, even though its step is not finished yet.
            self.history.clear_redo();
        }
        self.dirty = true;
    }

    /// As [`TrackerCore::begin_edit`], for an edit that also changes the
    /// sample bank, so undo can put the overwritten slots back.
    pub fn begin_edit_with_samples(&mut self) {
        self.begin_edit();
        if self
            .pending_edit
            .as_ref()
            .is_some_and(|p| p.samples.is_none())
        {
            let snapshot = self.snapshot_samples();
            if let Some(pending) = self.pending_edit.as_mut() {
                pending.samples = Some(snapshot);
            }
        }
    }

    /// Run `f` as one undoable sample edit, joining the pending edit if there
    /// is one and committing it as its own step otherwise.
    fn record_sample_edit<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let own = self.pending_edit.is_none();
        self.begin_edit_with_samples();
        let result = f(self);
        if own {
            self.commit_edit();
        }
        result
    }

    /// Record a song change a frontend made against `before`, as its own
    /// step. With a `source`, consecutive changes from that control fold into
    /// one step, so a drag or a held key is one undo.
    pub fn record_song_edit(&mut self, source: Option<EditSource>, before: Song) {
        let edit = Edit::Structure(Box::new(StructureEdit {
            before,
            after: self.song.clone(),
        }));
        self.record_gesture(source, edit);
    }

    /// [`Self::record_song_edit`] for a change to the sample bank or the
    /// instrument table, against a [`Self::snapshot_samples`] taken before it.
    pub fn record_bank_edit(&mut self, source: Option<EditSource>, before: SampleSnapshot) {
        let after = self.snapshot_samples();
        self.record_gesture(source, Edit::Bank(Box::new(BankEdit { before, after })));
    }

    fn record_gesture(&mut self, source: Option<EditSource>, edit: Edit) {
        // Whatever the current event had pending is a step of its own.
        self.commit_edit();
        match source {
            Some(source) => self.history.push_from(source, edit),
            None => self.history.push_edit(edit),
        }
        self.dirty = true;
    }

    /// Abandon the pending snapshot: the edit it was taken for did not happen.
    pub fn cancel_edit(&mut self) {
        self.pending_edit = None;
    }

    /// Turn the pending snapshot into a history step, if there is one.
    pub fn commit_edit(&mut self) {
        let Some(pending) = self.pending_edit.take() else {
            return;
        };
        let structure = Edit::Structure(Box::new(StructureEdit {
            before: pending.song,
            after: self.song.clone(),
        }));
        match pending.samples {
            // Both changed together, so they have to come back together:
            // slicing rewrites the bank and renames instruments.
            Some(before) => {
                let after = self.snapshot_samples();
                self.history.push_edit(Edit::Group(vec![
                    structure,
                    Edit::Bank(Box::new(BankEdit { before, after })),
                ]));
            }
            None => self.history.push_edit(structure),
        }
    }

    /// Undo one step. Returns whether there was one.
    ///
    /// A pending edit is committed first: it is the edit being undone.
    /// The restored song may be smaller than the one on screen, so the
    /// caller must bring its cursor back inside it.
    pub fn undo(&mut self) -> bool {
        self.commit_edit();
        let Some(edit) = self.history.undo() else {
            return false;
        };
        self.apply_edit_backward(edit);
        self.sync_channel_configs();
        self.dirty = true;
        true
    }

    /// Redo one step. Returns whether there was one. As for
    /// [`TrackerCore::undo`], the caller must clamp its cursor.
    pub fn redo(&mut self) -> bool {
        self.commit_edit();
        let Some(edit) = self.history.redo() else {
            return false;
        };
        self.apply_edit_forward(edit);
        self.sync_channel_configs();
        self.dirty = true;
        true
    }

    /// Put back the "before" side of one step.
    fn apply_edit_backward(&mut self, edit: Edit) {
        match edit {
            // In reverse: one step can write the same stored cell twice, and
            // its first old value is the one to restore.
            Edit::Cells(edits) => {
                for e in edits.iter().rev() {
                    self.write_recorded_cell(e, e.old_cell);
                }
            }
            Edit::Bank(bank) => self.restore_samples(bank.before),
            Edit::Structure(s) => self.song = s.before,
            Edit::Tracks(t) => self.restore_tracks(t.before),
            // Undone in reverse, so the parts come apart the way they were
            // put together.
            Edit::Group(parts) => {
                for part in parts.into_iter().rev() {
                    self.apply_edit_backward(part);
                }
            }
        }
    }

    /// Re-apply the "after" side of one step.
    fn apply_edit_forward(&mut self, edit: Edit) {
        match edit {
            Edit::Cells(edits) => {
                for e in &edits {
                    self.write_recorded_cell(e, e.new_cell);
                }
            }
            Edit::Bank(bank) => self.restore_samples(bank.after),
            Edit::Structure(s) => self.song = s.after,
            Edit::Tracks(t) => self.restore_tracks(t.after),
            Edit::Group(parts) => {
                for part in parts {
                    self.apply_edit_forward(part);
                }
            }
        }
    }

    /// Put back recorded track configs, and their effects in the audio engine.
    fn restore_tracks(&mut self, tracks: Vec<ChannelConfig>) {
        self.channels = tracks;
        self.push_all_channel_effects();
    }

    /// Write a cell recorded in the history. An entry that no longer
    /// resolves -- a song can be loaded while the stacks still hold edits --
    /// is skipped, not indexed.
    fn write_recorded_cell(&mut self, e: &CellEdit, cell: Cell) {
        if let Some(slot) = self.song.cell_mut(e.at) {
            *slot = cell;
        }
    }

    /// Slots in `slot..end` holding something this slicing did not produce.
    ///
    /// Re-slicing its own output is the operation working, not destruction:
    /// a kit re-cut from 8 pieces to 16 has to be free to replace the 8. Only
    /// material from elsewhere -- another sample, a synth patch, a name
    /// somebody typed -- is worth stopping for.
    pub fn unrelated_slots(&self, slot: usize, end: usize) -> Vec<usize> {
        let source = self
            .sample_bank
            .get(slot)
            .and_then(|s| s.source_path.clone());

        (slot..end.min(MAX_INSTRUMENTS))
            .filter(|&i| {
                if i == slot {
                    return false; // the sample being sliced
                }
                if let Some(sample) = self.sample_bank.get(i) {
                    // Another slice of the same file is our own output.
                    return sample.source_path != source || source.is_none();
                }
                match self.instruments.get(i) {
                    // A sample instrument whose slot is empty holds nothing.
                    Some(inst) => {
                        !inst.name.is_empty()
                            || !(inst.is_default(i)
                                || matches!(inst.kind, InstrumentKind::Sample { .. }))
                    }
                    None => false,
                }
            })
            .collect()
    }

    /// Slice a slot into `count` pieces (or at detected transients).
    ///
    /// `range` decides what gets divided: [`crate::sample::SliceRange::Source`] re-derives
    /// from the whole sample, so running this again at a different count
    /// replaces the previous slicing rather than eating into it, while
    /// [`crate::sample::SliceRange::Span`] subdivides the slot's own span.
    ///
    /// Slices land in consecutive slots from `slot`, overwriting what is
    /// there. `overwrite` decides whether that is allowed to happen to
    /// instruments this slicing did not itself produce; with
    /// [`crate::sample::SliceOverwrite::Refuse`] such a request fails with
    /// [`Error::SlotsOccupied`] and nothing is written. With `Source`, slices
    /// of the same file directly after the new ones are cleared.
    pub fn slice_sample(
        &mut self,
        slot: usize,
        count: usize,
        sensitivity: f32,
        use_transients: bool,
        range: crate::sample::SliceRange,
        overwrite: crate::sample::SliceOverwrite,
    ) -> Result<usize> {
        let Some(sample) = self.sample_bank.get(slot) else {
            return Err(Error::NoSampleInSlot { slot });
        };

        let slices = crate::sample::plan_slices(sample, count, sensitivity, use_transients, range);

        if slices.is_empty() {
            return Err(Error::SampleTooShort { slot });
        }

        let slice_count = slices.len();
        let end_slot = slot + slice_count;
        if end_slot > MAX_INSTRUMENTS {
            return Err(Error::NotEnoughSlots {
                needed: slice_count,
                from_slot: slot,
            });
        }

        if overwrite == crate::sample::SliceOverwrite::Refuse {
            let occupied = self.unrelated_slots(slot, end_slot);
            if let Some(&first) = occupied.first() {
                return Err(Error::SlotsOccupied {
                    first,
                    count: occupied.len(),
                });
            }
        }

        // Collect names before consuming slices
        let slice_names: Vec<String> = slices.iter().map(|s| s.name.clone()).collect();

        let source = sample.source_path.clone();
        let mut bank = (*self.sample_bank).clone();
        for (i, s) in slices.into_iter().enumerate() {
            bank.samples[slot + i] = Some(Arc::new(s));
        }

        // `Source` replaces the whole previous division. With fewer pieces,
        // the old slices past the end would stay and overlap the new ones.
        // `Span` replaces only what it writes, so it clears nothing.
        let mut cleared = Vec::new();
        if range == crate::sample::SliceRange::Source && source.is_some() {
            for i in end_slot..MAX_INSTRUMENTS {
                let Some(old) = bank.get(i) else { break };
                if !crate::sample::is_slice_of(old, &source) {
                    break;
                }
                cleared.push((i, old.name.clone()));
                bank.samples[i] = None;
            }
        }
        self.sample_bank = Arc::new(bank);
        if let Some(ref mut audio) = self.audio {
            audio.set_sample_bank(Arc::clone(&self.sample_bank));
        }

        for (i, name) in slice_names.iter().enumerate() {
            let inst_slot = slot + i;
            if inst_slot < self.instruments.len() {
                self.instruments[inst_slot].play_sample(inst_slot);
                // Name every slot slicing writes into, rather than only the
                // empty ones. Slicing replaces the audio in these slots, so
                // a name describing what used to be there is wrong -- the
                // first slot in particular kept the whole sample's name and
                // ended up as "amen" sitting alongside "amen_S01".
                self.instruments[inst_slot].name = name.clone();
            }
        }
        for (i, name) in cleared {
            if let Some(inst) = self.instruments.get_mut(i) {
                inst.kind = InstrumentKind::default_for(i);
                // A name the user typed over the slice name is theirs to keep.
                if inst.name == name {
                    inst.name.clear();
                }
            }
        }

        Ok(slice_count)
    }

    // -----------------------------------------------------------------------
    // Export
    // -----------------------------------------------------------------------

    /// The SoundFont the audio engine plays, for offline render to match.
    pub fn sound_font(&self) -> Option<&Arc<rustysynth::SoundFont>> {
        self.audio.as_ref().and_then(AudioEngine::sound_font)
    }

    /// Return the audio engine's sample rate, or 44100 if no audio engine is running.
    pub fn export_sample_rate(&self) -> u32 {
        self.audio
            .as_ref()
            .map(|a| a.sample_rate() as u32)
            .unwrap_or(44100)
    }

    /// Export the song to a WAV file at the given path.
    #[allow(dead_code)]
    pub fn export_wav(&self, path: &std::path::Path, length: ExportLength) -> Result<()> {
        crate::sample::export::render_to_wav(
            path,
            &self.song,
            &self.sample_bank,
            &self.instruments,
            self.sound_font(),
            &self.channels,
            &self.send_bus_params,
            self.export_sample_rate(),
            length,
        )
        .map_err(|source| Error::Export { source })
    }

    /// Export the song to a WAV file alongside the song file (or in the current directory).
    pub fn export_wav_to_default(&self, length: ExportLength) -> Result<PathBuf> {
        let path = self
            .file_path
            .as_ref()
            .map(|p| p.with_extension("wav"))
            .unwrap_or_else(|| {
                let name = self.song.title.replace(' ', "_").to_lowercase();
                PathBuf::from(format!("{}.wav", name))
            });
        let sample_rate = self.export_sample_rate();
        crate::sample::export::render_to_wav(
            &path,
            &self.song,
            &self.sample_bank,
            &self.instruments,
            self.sound_font(),
            &self.channels,
            &self.send_bus_params,
            sample_rate,
            length,
        )
        .map(|()| path)
        .map_err(|source| Error::Export { source })
    }

    /// Export the song to a FLAC file alongside the song file (or in the current directory).
    pub fn export_flac_to_default(&self, length: ExportLength) -> Result<PathBuf> {
        let path = self
            .file_path
            .as_ref()
            .map(|p| p.with_extension("flac"))
            .unwrap_or_else(|| {
                let name = self.song.title.replace(' ', "_").to_lowercase();
                PathBuf::from(format!("{}.flac", name))
            });
        let sample_rate = self.export_sample_rate();
        crate::sample::export::render_to_flac(
            &path,
            &self.song,
            &self.sample_bank,
            &self.instruments,
            self.sound_font(),
            &self.channels,
            &self.send_bus_params,
            sample_rate,
            length,
        )
        .map(|()| path)
        .map_err(|source| Error::Export { source })
    }

    /// Export the song to a standard MIDI file alongside the song file.
    pub fn export_midi_to_default(&self, length: ExportLength) -> Result<PathBuf> {
        let path = self
            .file_path
            .as_ref()
            .map(|p| p.with_extension("mid"))
            .unwrap_or_else(|| {
                let name = self.song.title.replace(' ', "_").to_lowercase();
                PathBuf::from(format!("{}.mid", name))
            });
        crate::midi_file::export_midi_with_channels(
            &self.song,
            &self.channels,
            &self.instruments,
            &path,
            length,
        )
        .map_err(|e| Error::file(&path, e))?;
        Ok(path)
    }

    // -----------------------------------------------------------------------
    // File I/O
    // -----------------------------------------------------------------------

    /// Build a SongFile with instrument definitions and sample references.
    pub fn build_song_file(&self, save_path: &std::path::Path) -> SongFile {
        let save_dir = save_path.parent().unwrap_or(std::path::Path::new("."));

        let instruments: Vec<InstrumentEntry> = self
            .instruments
            .iter()
            .enumerate()
            .filter(|(slot, inst)| !inst.is_default(*slot))
            .map(|(slot, inst)| InstrumentEntry {
                slot,
                def: InstrumentDef::from_instrument(inst),
            })
            .collect();

        let sample_refs: Vec<SampleRefEntry> = self
            .sample_bank
            .samples
            .iter()
            .enumerate()
            .filter_map(|(slot, opt)| {
                opt.as_ref().map(|sample| {
                    let rel_path = sample
                        .source_path
                        .as_ref()
                        .map(|p| {
                            let abs = std::path::Path::new(p);
                            make_relative(save_dir, abs)
                        })
                        .unwrap_or_default();

                    SampleRefEntry {
                        slot,
                        sample_ref: SampleRef {
                            name: sample.name.clone(),
                            path: rel_path,
                            base_note: sample.base_note,
                            trim_start: sample.trim_start,
                            trim_end: sample.trim_end,
                            loop_enabled: sample.loop_enabled,
                            loop_mode: sample.loop_mode,
                            loop_start: sample.loop_start,
                            loop_end: sample.loop_end,
                            sliced_from: sample.sliced_from,
                        },
                    }
                })
            })
            .collect();

        SongFile {
            // Mod slots, envelopes and loop modes live outside the song.
            version: if self.instruments.iter().any(|i| {
                i.mods.iter().any(Option::is_some)
                    || matches!(&i.kind, InstrumentKind::Sample { fx, .. } if fx.env.is_some())
            }) || self
                .sample_bank
                .samples
                .iter()
                .flatten()
                .any(|s| !s.loop_mode.is_forward())
            {
                FORMAT_VERSION
            } else {
                self.song.format_version()
            },
            song: self.song.clone(),
            instruments,
            sample_refs,
            channels_config: self.channels.clone(),
            send_buses: self.send_bus_params.clone(),
            midi_cc_mappings: self.midi_cc_mappings.clone(),
        }
    }

    /// Save the song to its file, returning the path written.
    ///
    /// A song that has never been saved has no path, and is refused with
    /// [`Error::NoFilePath`] rather than written to `./<title>.rtrk`, where it
    /// would overwrite any file of that name. Use [`Self::save_as`].
    pub fn save(&mut self) -> Result<PathBuf> {
        let Some(path) = self.file_path.clone() else {
            return Err(Error::NoFilePath);
        };
        if self.loaded_from_newer {
            return Err(Error::file(
                &path,
                anyhow::anyhow!("written by a newer rtrack; save under a new name to keep it"),
            ));
        }
        // Taken before `file_path` moves: a song that had never been saved
        // has its recovery copy in the temp directory, and naming it after
        // the new path would leave that one behind for good.
        let song_file = self.build_song_file(&path);
        song_file.save(&path).map_err(|e| Error::file(&path, e))?;
        self.file_path = Some(path.clone());
        self.dirty = false;
        self.remove_autosave();
        Ok(path)
    }

    /// Save the song to `path` and make that its file. A failed save leaves
    /// the previous path in place.
    pub fn save_as(&mut self, path: PathBuf) -> Result<PathBuf> {
        let previous = self.file_path.replace(path);
        let from_newer = self.loaded_from_newer;
        // Only a different file escapes the newer-version guard. Compared
        // canonically, so `song.rtrk` and its absolute path are one file.
        let canonical =
            |p: &Option<PathBuf>| p.as_ref().map(|p| p.canonicalize().unwrap_or(p.clone()));
        if canonical(&self.file_path) != canonical(&previous) {
            self.loaded_from_newer = false;
        }
        let result = self.save();
        if result.is_err() {
            self.file_path = previous;
            self.loaded_from_newer = from_newer;
        }
        result
    }

    /// Whether [`Self::save`] needs a new file: the song has none, or it was
    /// loaded from a newer version's file.
    pub fn needs_save_as(&self) -> bool {
        self.file_path.is_none() || self.loaded_from_newer
    }

    /// Auto-save to a temporary file if the song is dirty and enough time has
    /// elapsed. Doing nothing is success; only a failed write is an error.
    pub fn auto_save(&mut self, last_autosave: &mut Instant) -> Result<()> {
        if !self.dirty {
            return Ok(());
        }
        if last_autosave.elapsed().as_secs() < AUTOSAVE_INTERVAL_SECS {
            return Ok(());
        }
        *last_autosave = Instant::now();
        let autosave = self.autosave_path();
        // Sample paths are stored relative to the song, so the file the
        // recovery copy describes itself against is the song's own path where
        // there is one -- not the temp directory it may be sitting in.
        let relative_to = self
            .file_path
            .clone()
            .unwrap_or_else(|| PathBuf::from("untitled.rtrk"));
        let song_file = self.build_song_file(&relative_to);
        song_file
            .save(&autosave)
            .map_err(|e| Error::file(&autosave, e))?;
        self.autosave_written = Some(autosave);
        Ok(())
    }

    /// Where this song's auto-save copy lives.
    ///
    /// Beside the song once it has been saved, so a recovery file sits next to
    /// what it recovers. Before then there is no directory to sit beside, and
    /// the answer is a temp path rather than the working directory -- see
    /// [`autosave_path_for_unsaved`].
    pub fn autosave_path(&self) -> PathBuf {
        match &self.file_path {
            Some(p) => autosave_path_for(p),
            None => autosave_path_for_unsaved(&self.song.title),
        }
    }

    /// Remove the auto-save file.
    pub fn cleanup_autosave(&mut self) {
        self.remove_autosave();
    }

    /// Delete the recovery copy: the one this session wrote, wherever it went,
    /// and the one the current song path implies.
    ///
    /// Both, because they can differ. A song saved for the first time wrote
    /// its recovery copy to the temp directory and now lives somewhere else,
    /// and a song opened from disk may have a stale copy beside it left by a
    /// session that did not exit cleanly.
    fn remove_autosave(&mut self) {
        if let Some(written) = self.autosave_written.take() {
            let _ = std::fs::remove_file(written);
        }
        let _ = std::fs::remove_file(self.autosave_path());
    }

    /// Load a song file. Restores core state (song, instruments, samples).
    /// Clears the undo history; the caller resets its cursor.
    pub fn load_file(&mut self, path: &std::path::Path) -> Result<LoadReport> {
        match SongFile::load_with_notes(path) {
            Ok((song_file, dropped)) => {
                self.history.clear();
                self.pending_edit = None;
                let from_newer = song_file.is_from_newer_version();
                let mut song = song_file.song;
                let mut repairs = dropped;
                repairs.extend(song.repair());
                self.solo_channel = None;
                self.song = song;

                // Restore mixer state. Files written before channel state was
                // persisted carry no entries, so fall back to defaults and
                // pad any channels the file did not describe.
                self.channels = default_channel_configs(self.song.channels);
                for (i, mut cfg) in song_file.channels_config.into_iter().enumerate() {
                    if i < self.channels.len() {
                        cfg.drop_legacy_type();
                        self.channels[i] = cfg;
                    }
                }
                for (i, bus) in song_file.send_buses.into_iter().enumerate() {
                    if i < self.send_bus_params.len() {
                        self.send_bus_params[i] = bus;
                    }
                }
                self.midi_cc_mappings = song_file.midi_cc_mappings;
                self.push_all_channel_effects();
                self.push_all_send_bus_params();

                // Restore instruments
                self.instruments = (0..MAX_INSTRUMENTS).map(Instrument::for_slot).collect();
                for entry in &song_file.instruments {
                    if entry.slot < self.instruments.len() {
                        let (inst, notes) = entry.def.to_instrument(entry.slot);
                        self.instruments[entry.slot] = inst;
                        repairs.extend(notes);
                    }
                }
                self.open_instrument_ports();

                // Reload samples from file references
                let load_dir = path.parent().unwrap_or(std::path::Path::new("."));
                let mut bank = SampleBank::new();
                let mut sample_errors: Vec<(String, String)> = Vec::new();
                // Slices of one source are stored as one path repeated with
                // different spans, so decoding per entry would read the file
                // once per slice and leave each slot holding its own copy of
                // the audio -- the memory the shared buffer exists to avoid.
                // Each distinct path is decoded once and the buffer shared.
                let mut decoded: std::collections::HashMap<std::path::PathBuf, Arc<Sample>> =
                    std::collections::HashMap::new();
                for entry in &song_file.sample_refs {
                    if entry.slot >= bank.samples.len() {
                        continue;
                    }
                    // A path the song cannot legitimately name is reported
                    // like a missing file rather than resolved to something
                    // else: loading the wrong sample silently is worse than
                    // loading none.
                    let sample_path = match resolve_relative(load_dir, &entry.sample_ref.path) {
                        Ok(p) => p,
                        Err(e) => {
                            sample_errors.push((entry.sample_ref.name.clone(), e.to_string()));
                            continue;
                        }
                    };
                    let source = match decoded.get(&sample_path) {
                        Some(s) => Ok(Arc::clone(s)),
                        None => {
                            let mut scratch = SampleBank::new();
                            scratch.load(0, &sample_path).map(|()| {
                                let loaded = scratch.samples[0].take().expect("load filled slot 0");
                                decoded.insert(sample_path.clone(), Arc::clone(&loaded));
                                loaded
                            })
                        }
                    };
                    match source {
                        Ok(source) => {
                            let mut sample = (*source).clone();
                            sample.name = entry.sample_ref.name.clone();
                            sample.base_note = entry.sample_ref.base_note;
                            // The file on disk may have been replaced since
                            // the song was saved. A span past the end of a
                            // shorter file would play nothing at all, with
                            // no indication why, so clamp it to the audio
                            // that is actually there.
                            let frames = sample.data.len();
                            sample.trim_start = entry.sample_ref.trim_start.min(frames);
                            sample.trim_end = entry.sample_ref.trim_end.min(frames);
                            sample.loop_enabled = entry.sample_ref.loop_enabled;
                            sample.loop_mode = entry.sample_ref.loop_mode;
                            sample.loop_start = entry.sample_ref.loop_start.min(frames);
                            sample.loop_end = entry.sample_ref.loop_end.min(frames);
                            // Clamped like the span; an empty one is dropped.
                            sample.sliced_from = entry.sample_ref.sliced_from.and_then(|(s, e)| {
                                let (s, e) = (s.min(frames), e.min(frames));
                                (s < e).then_some((s, e))
                            });
                            // Files before the field: slicing then always cut
                            // the whole file, and named its slices `_Snn`.
                            let named_as_slice =
                                crate::sample::strip_slice_suffix(&sample.name) != sample.name;
                            if entry.sample_ref.sliced_from.is_none() && named_as_slice {
                                sample.sliced_from = Some((0, frames));
                            }
                            if entry.sample_ref.sliced_from.is_some()
                                && sample.sliced_from.is_none()
                            {
                                repairs.push(format!(
                                    "sample {:02X}: its sliced range lies outside the audio, dropped",
                                    entry.slot
                                ));
                            }
                            bank.samples[entry.slot] = Some(Arc::new(sample));
                        }
                        Err(e) => {
                            sample_errors.push((entry.sample_ref.name.clone(), e.to_string()));
                        }
                    }
                }
                self.sample_bank = Arc::new(bank);
                if let Some(ref mut audio) = self.audio {
                    audio.set_sample_bank(Arc::clone(&self.sample_bank));
                }

                self.file_path = Some(path.to_path_buf());
                self.loaded_from_newer = from_newer;
                self.dirty = false;
                Ok(LoadReport {
                    path: path.to_path_buf(),
                    repairs,
                    missing_samples: sample_errors,
                    from_newer_version: from_newer,
                })
            }
            Err(e) => Err(Error::file(path, e)),
        }
    }

    /// Import a MIDI file, replacing the current song.
    ///
    /// The returned [`LoadReport`] carries anything the import had to change
    /// to fit the file into a song rtrack can edit -- a length past the
    /// pattern ceiling, most of all -- under `repairs`, the same field a
    /// `.rtrk` load uses for the same purpose.
    pub fn import_midi_file(&mut self, path: &std::path::Path) -> Result<LoadReport> {
        match crate::midi_file::import_midi_with_report(path) {
            Ok((song, repairs)) => {
                self.channels = default_channel_configs(song.channels);
                self.solo_channel = None;
                self.song = song;
                // The import is a new, unsaved song. Keeping the previous
                // path would let the next save overwrite that file with it.
                self.file_path = None;
                self.loaded_from_newer = false;
                self.dirty = true;
                Ok(LoadReport {
                    path: path.to_path_buf(),
                    repairs,
                    ..LoadReport::default()
                })
            }
            Err(e) => Err(Error::file(path, e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_track_count_resizes_configs_and_drops_a_removed_solo() {
        let mut core = TrackerCoreBuilder::new()
            .song_size(4, 16)
            .headless()
            .build();
        core.channels[3].name = "gone".into();
        core.solo_channel = Some(3);

        assert_eq!(core.set_channel_count(2), 2);
        assert_eq!(core.channels.len(), 2);
        assert_eq!(
            core.solo_channel, None,
            "a solo on a removed track mutes the rest"
        );
        assert!(core.is_channel_audible(0));

        core.solo_channel = Some(1);
        core.set_channel_count(4);
        assert_eq!(core.channels.len(), 4);
        assert_eq!(core.channels[3].name, "", "a re-added track starts fresh");
        assert_eq!(core.solo_channel, Some(1), "a solo on a kept track stays");
        assert_eq!(core.song.patterns[0].channels, 4);
    }

    /// Undo brings removed tracks back with their configs, and a run of
    /// count changes (a dragged value) undoes as one step.
    #[test]
    fn undoing_a_channel_reduction_restores_the_tracks_configs() {
        let mut core = TrackerCoreBuilder::new()
            .song_size(4, 16)
            .headless()
            .build();
        core.channels[3].name = "bass".into();
        core.channels[3].muted = true;
        let depth = core.history.undo_depth();

        core.set_channel_count(3);
        core.set_channel_count(2);
        assert_eq!(core.history.undo_depth(), depth + 1, "one step for the run");

        assert!(core.undo());
        assert_eq!(core.song.channels, 4);
        assert_eq!(core.channels.len(), 4);
        assert_eq!(core.channels[3].name, "bass");
        assert!(core.channels[3].muted);

        assert!(core.redo());
        assert_eq!((core.song.channels, core.channels.len()), (2, 2));

        // Undo that predates config recording still leaves a config per track.
        core.song.set_channels(4);
        core.sync_channel_configs();
        assert_eq!(core.channels.len(), 4);
    }

    #[test]
    fn test_builder_headless() {
        let core = TrackerCoreBuilder::new()
            .song_size(2, 32)
            .headless()
            .build();
        assert_eq!(core.song.patterns[0].rows, 32);
        assert_eq!(core.channels.len(), 2);
        assert!(!core.midi.is_connected());
        assert!(!core.playing);
    }

    #[test]
    fn test_builder_default_matches_new() {
        let from_new = TrackerCore::new();
        let from_builder = TrackerCoreBuilder::new().build();
        assert_eq!(
            from_new.song.patterns.len(),
            from_builder.song.patterns.len()
        );
        assert_eq!(from_new.channels.len(), from_builder.channels.len());
        assert_eq!(from_new.instruments.len(), from_builder.instruments.len());
    }

    #[test]
    fn test_builder_custom_song_size() {
        let core = TrackerCoreBuilder::new()
            .song_size(8, 128)
            .headless()
            .build();
        assert_eq!(core.song.patterns[0].rows, 128);
        assert_eq!(core.channels.len(), 8);
    }

    #[test]
    fn test_builder_injected_midi() {
        let midi = MidiEngine::default();
        let core = TrackerCoreBuilder::new().headless().midi(midi).build();
        assert!(!core.midi.is_connected());
    }

    // -- Scheduler --

    #[test]
    fn frames_per_tick_matches_the_tick_rate() {
        // 120 BPM, 24 ticks per beat -> 48 ticks/sec -> 1000 frames at 48kHz.
        let spt = 1.0 / 48.0;
        assert_eq!(TrackerCore::frames_per_tick(spt, 48_000.0), 1000);
        assert_eq!(TrackerCore::frames_per_tick(spt, 44_100.0), 919); // 918.75 rounded
    }

    /// A SoundFont CC, program change or bend sent during a tick lands on
    /// that tick's frame, as its notes do, rather than up to the lookahead
    /// early. Sent live, it applies now (frame 0).
    #[test]
    fn soundfont_messages_are_scheduled_with_the_tick() {
        use crate::audio::{AudioCommand, AudioEngine};
        let mut core = TrackerCoreBuilder::new().headless().build();
        let (engine, mut queue) = AudioEngine::detached(48_000.0);
        core.audio = Some(engine);
        let mut sent = |core: &mut TrackerCore| {
            core.send_cc(0, 7, 100);
            core.send_program_change(0, 19);
            core.send_pitch_bend(0, 9000);
            let mut frames = Vec::new();
            while let Ok(c) = queue.pop() {
                assert!(matches!(
                    c.cmd,
                    AudioCommand::SendCC { .. }
                        | AudioCommand::ProgramChange { .. }
                        | AudioCommand::PitchBend { .. }
                ));
                frames.push(c.frame);
            }
            frames
        };

        core.scheduled_frame = Some(4_800);
        assert_eq!(sent(&mut core), [4_800; 3]);
        core.scheduled_frame = None;
        assert_eq!(sent(&mut core), [0; 3]);
    }

    /// Starting playback zeroes the audio counters, so the indicator speaks
    /// for the current run, not for every run since the stream opened.
    #[test]
    fn play_starts_the_audio_counters_from_zero() {
        use crate::audio::AudioEngine;
        let mut core = TrackerCoreBuilder::new().headless().build();
        let (engine, mut queue) = AudioEngine::detached(48_000.0);
        core.audio = Some(engine);
        // Fill the queue past capacity, as a stalled audio thread would.
        for _ in 0..300 {
            core.send_cc(0, 7, 100);
        }
        assert!(core.audio_stats().unwrap().commands_dropped > 0);

        // The audio thread catches up; the next run starts clean.
        while queue.pop().is_ok() {}
        core.play(0, 0);
        assert!(core.audio_stats().unwrap().all_clear());

        // A run that drops commands still reports them.
        for _ in 0..300 {
            core.send_cc(0, 7, 100);
        }
        assert!(core.audio_stats().unwrap().commands_dropped > 0);
    }

    #[test]
    fn frames_per_tick_never_returns_zero() {
        // An absurd tempo must not produce a zero advance, which would spin
        // the scheduler loop forever.
        assert_eq!(TrackerCore::frames_per_tick(0.0, 48_000.0), 1);
        assert_eq!(TrackerCore::frames_per_tick(1e-9, 48_000.0), 1);
    }

    #[test]
    fn ticks_accumulate_to_the_right_rate_over_a_bar() {
        // Four beats at 120 BPM is two seconds; at 24 ticks per beat that is
        // 96 ticks, and the frame advances must sum to two seconds of audio.
        let spt = 1.0 / 48.0;
        let sr = 48_000.0;
        let total: u64 = (0..96).map(|_| TrackerCore::frames_per_tick(spt, sr)).sum();
        assert_eq!(total, 96_000, "96 ticks at 48kHz should span 2 seconds");
    }

    #[test]
    fn playback_position_falls_back_to_the_engine_without_audio() {
        // A headless core has no frame clock, so nothing is scheduled ahead
        // and the engine position is the audible position.
        let mut core = TrackerCoreBuilder::new()
            .song_size(2, 16)
            .headless()
            .build();
        core.engine.sounding_order = 0;
        core.engine.sounding_row = 7;
        assert_eq!(core.playback_position(), (0, 7));
    }

    #[test]
    fn wall_clock_playback_still_advances_without_an_audio_device() {
        // MIDI-only and headless runs keep the original timing path.
        let mut core = TrackerCoreBuilder::new()
            .song_size(1, 16)
            .headless()
            .build();
        core.play(0, 0);
        assert!(core.is_playing());
        // Two calls: the first only records a baseline timestamp.
        core.tick_playback();
        std::thread::sleep(std::time::Duration::from_millis(30));
        core.tick_playback();
        assert!(
            core.timing.playback_elapsed > 0.0,
            "wall-clock path did not advance"
        );
    }

    #[test]
    fn stopping_discards_positions_queued_ahead_of_the_clock() {
        let mut core = TrackerCoreBuilder::new()
            .song_size(1, 16)
            .headless()
            .build();
        core.timing
            .scheduled_positions
            .push_back(ScheduledPosition {
                frame: 1000,
                order: 0,
                row: 3,
            });
        core.play(0, 0);
        core.stop();
        assert!(
            core.timing.scheduled_positions.is_empty(),
            "queued positions must not outlive the transport"
        );
    }

    #[test]
    fn scheduled_positions_are_capped() {
        let mut core = TrackerCoreBuilder::new()
            .song_size(1, 16)
            .headless()
            .build();
        for i in 0..(MAX_SCHEDULED_POSITIONS + 50) {
            core.record_scheduled_position(i as u64, 0, i);
        }
        assert_eq!(
            core.timing.scheduled_positions.len(),
            MAX_SCHEDULED_POSITIONS
        );
        // The newest entries are the ones kept.
        assert_eq!(
            core.timing.scheduled_positions.back().map(|p| p.row),
            Some(MAX_SCHEDULED_POSITIONS + 49)
        );
    }

    #[test]
    fn expiring_positions_keeps_the_most_recent_audible_one() {
        let mut core = TrackerCoreBuilder::new()
            .song_size(1, 16)
            .headless()
            .build();
        for (frame, row) in [(0u64, 0usize), (100, 1), (200, 2), (300, 3)] {
            core.record_scheduled_position(frame, 0, row);
        }
        // The listener is at frame 250: rows 0 and 1 are history, row 2 is
        // what is being heard, row 3 is still queued.
        core.expire_scheduled_positions(250);
        assert_eq!(
            core.timing.scheduled_positions.front().map(|p| p.row),
            Some(2)
        );
        assert_eq!(core.timing.scheduled_positions.len(), 2);
    }

    // -- Auto-save location --

    /// An unsaved song's recovery copy used to land in whatever directory
    /// rtrack was launched from, as a hidden `.untitled.rtrk.autosave`.
    #[test]
    fn an_unsaved_song_does_not_autosave_into_the_working_directory() {
        let core = TrackerCoreBuilder::new().headless().build();
        let path = core.autosave_path();

        assert!(path.is_absolute(), "{}", path.display());
        assert!(
            path.starts_with(std::env::temp_dir()),
            "{} is not under the temp directory",
            path.display()
        );
    }

    #[test]
    fn a_saved_song_autosaves_beside_itself() {
        let dir = tempfile::tempdir().expect("temp dir");
        let song = dir.path().join("tune.rtrk");
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.file_path = Some(song.clone());

        let autosave = core.autosave_path();
        assert_eq!(autosave.parent(), Some(dir.path()));
        assert_eq!(
            autosave.file_name().and_then(|n| n.to_str()),
            Some(".tune.rtrk.autosave")
        );
    }

    /// Saving a song that had never been saved has to clear the recovery copy
    /// it left in the temp directory, not just the one beside its new home.
    #[test]
    fn saving_an_unsaved_song_removes_the_recovery_copy_it_left_in_temp() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.song.title = "Autosave Orphan Check".to_string();
        core.dirty = true;

        // Force an auto-save by backdating the timer.
        let mut last = Instant::now()
            .checked_sub(std::time::Duration::from_secs(AUTOSAVE_INTERVAL_SECS + 1))
            .expect("a time before now");
        core.auto_save(&mut last).expect("auto-save");

        let orphan = core.autosave_path();
        assert!(
            orphan.exists(),
            "auto-save wrote nothing to {}",
            orphan.display()
        );

        core.file_path = Some(dir.path().join("tune.rtrk"));
        core.save().expect("save");

        assert!(
            !orphan.exists(),
            "{} was left behind after the song was saved",
            orphan.display()
        );
    }

    // -- Instrument resolution when editing --

    fn sample_core() -> TrackerCore {
        let mut core = TrackerCoreBuilder::new()
            .song_size(2, 16)
            .headless()
            .build();
        // Eight slices of one sample, as `slice_sample` produces.
        for (slot, inst) in core.instruments.iter_mut().take(8).enumerate() {
            inst.kind = InstrumentKind::sample(slot);
        }
        core
    }

    fn note_cell(instrument: Option<u8>) -> crate::tracker::Cell {
        crate::tracker::Cell {
            note: Some(Note::On {
                value: NoteValue::C,
                octave: 5,
            }),
            instrument,
            ..crate::tracker::Cell::default()
        }
    }

    #[test]
    fn editing_inherits_the_instrument_from_the_column_above() {
        // The case that made sliced samples unusable: the track is Midi-typed
        // (which is what every song saved before channel state was persisted
        // loads as), so there is no track default, and an empty cell resolved
        // to nothing and fell through to the built-in synth.
        let mut core = sample_core();
        core.song.set_cell(0, 0, 0, note_cell(Some(3)));
        assert_eq!(core.resolve_edit_instrument(0, 4, 0), Some(3));
    }

    #[test]
    fn the_nearest_instrument_above_wins() {
        let mut core = sample_core();
        core.song.set_cell(0, 0, 0, note_cell(Some(1)));
        core.song.set_cell(0, 4, 0, note_cell(Some(6)));
        assert_eq!(core.resolve_edit_instrument(0, 8, 0), Some(6));
        assert_eq!(core.resolve_edit_instrument(0, 2, 0), Some(1));
    }

    #[test]
    fn a_cells_own_instrument_is_kept_when_re_entering_a_note() {
        let mut core = sample_core();
        core.song.set_cell(0, 0, 0, note_cell(Some(1)));
        core.song.set_cell(0, 4, 0, note_cell(Some(6)));
        // Editing the note at row 4 must not silently retune it to row 0's.
        assert_eq!(core.resolve_edit_instrument(0, 4, 0), Some(6));
    }

    #[test]
    fn the_track_default_takes_priority_where_one_is_set() {
        let mut core = sample_core();
        core.channels[0].default_instrument = Some(2);
        core.song.set_cell(0, 0, 0, note_cell(Some(7)));
        assert_eq!(
            core.resolve_edit_instrument(0, 4, 0),
            Some(2),
            "an explicitly selected instrument is what the user is placing"
        );
    }

    #[test]
    fn resolution_is_per_channel() {
        let mut core = sample_core();
        core.song.set_cell(0, 0, 0, note_cell(Some(3)));
        assert_eq!(core.resolve_edit_instrument(0, 4, 0), Some(3));
        assert_eq!(
            core.resolve_edit_instrument(0, 4, 1),
            None,
            "channel 1 has nothing above it"
        );
    }

    #[test]
    fn resolution_does_not_reach_across_order_positions() {
        let mut core = sample_core();
        core.song.order = vec![0, 1];
        core.song.sync_order_repeats();
        core.song.patterns.push(crate::tracker::Pattern::new(16, 2));
        core.song.set_cell(0, 0, 0, note_cell(Some(3)));
        assert_eq!(
            core.resolve_edit_instrument(1, 4, 0),
            None,
            "a later pattern should not inherit from an earlier one"
        );
    }

    #[test]
    fn an_empty_column_resolves_to_nothing() {
        let core = sample_core();
        assert_eq!(core.resolve_edit_instrument(0, 8, 0), None);
    }

    #[test]
    fn out_of_range_coordinates_resolve_to_nothing() {
        let core = sample_core();
        assert_eq!(core.resolve_edit_instrument(99, 0, 0), None);
        assert_eq!(core.resolve_edit_instrument(0, 0, 99), None);
    }

    #[test]
    fn recorded_notes_inherit_the_instrument_from_the_column_above() {
        // MIDI step and punch-in recording route through the same resolution.
        let mut core = sample_core();
        core.song.set_cell(0, 0, 0, note_cell(Some(3)));
        assert!(core.record_note_at(0, 4, 0, 60, 100));
        assert_eq!(core.song.cell_at(0, 4, 0).instrument, Some(3));
    }

    #[test]
    fn recorded_notes_still_honour_a_track_default() {
        let mut core = sample_core();
        core.channels[0].default_instrument = Some(5);
        assert!(core.record_note_at(0, 0, 0, 60, 100));
        assert_eq!(core.song.cell_at(0, 0, 0).instrument, Some(5));
    }

    #[test]
    fn only_an_external_instrument_sends_notes_to_midi() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.instruments[1].kind =
            InstrumentKind::Synth(crate::audio::synth::SynthParams::from_patch(1));
        core.instruments[2].kind = InstrumentKind::sample(9);
        core.instruments[3].kind = external(None);

        for inst in [None, Some(0), Some(1), Some(2)] {
            core.send_note_on_with_instrument(0, 60, 100, inst);
        }
        assert_eq!(sent(&core, 0x90), 0, "built-in sounds also went to MIDI");

        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        assert_eq!(sent(&core, 0x90), 1);
    }

    fn external(channel: Option<u8>) -> InstrumentKind {
        InstrumentKind::Midi {
            program: 0x22,
            channel,
            output: crate::types::MidiOutput::External { port: None },
        }
    }

    /// Messages sent with this status nibble, on any channel.
    fn sent(core: &TrackerCore, status: u8) -> usize {
        core.midi
            .sent()
            .iter()
            .filter(|m| m[0] & 0xF0 == status)
            .count()
    }

    #[test]
    fn external_falls_back_to_built_in_without_a_selected_port() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.instruments[3].kind = external(None);
        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        core.send_note_on_with_instrument(0, 62, 100, Some(3));
        assert_eq!(sent(&core, 0x90), 0);
        assert!(
            core.take_notice().is_some(),
            "the fallback was not reported"
        );
        assert!(
            core.take_notice().is_none(),
            "the fallback is reported once"
        );
    }

    #[test]
    fn external_sends_its_program_once_then_on_change() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.instruments[3].kind = external(None);
        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        core.send_note_on_with_instrument(0, 62, 100, Some(3));
        assert_eq!(sent(&core, 0xC0), 1);
        assert!(core.midi.sent().contains(&vec![0xC0, 0x22]));
    }

    #[test]
    fn an_overridden_channel_gets_the_note_off_and_bends() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.instruments[3].kind = external(Some(9));
        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        assert!(core.midi.sent().contains(&vec![0x99, 60, 100]));

        core.send_pitch_bend(0, 0x2100);
        assert!(
            core.midi.sent().iter().any(|m| m[0] == 0xE9),
            "bend went elsewhere"
        );

        core.send_channel_note_off(0);
        assert!(core.midi.sent().contains(&vec![0x89, 60, 0]));
    }

    #[test]
    fn a_recorded_gesture_folds_by_source_after_the_pending_edit() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        let bpm = core.song.bpm;
        let depth = core.history.undo_depth();
        // A pending edit is a step of its own, not the gesture's "before".
        core.begin_edit();
        core.song.title = "edited".into();
        for step in 1..=3 {
            let before = core.song.clone();
            core.song.bpm = bpm + step;
            core.record_song_edit(Some(EditSource::new("song.bpm", 0)), before);
        }
        assert_eq!(core.history.undo_depth(), depth + 2);
        assert!(core.dirty);
        assert!(core.undo());
        assert_eq!((core.song.bpm, core.song.title.as_str()), (bpm, "edited"));
        assert!(core.undo());
        assert_ne!(core.song.title, "edited");
    }

    fn external_on(port: &str) -> InstrumentKind {
        InstrumentKind::Midi {
            program: 0x22,
            channel: None,
            output: crate::types::MidiOutput::External {
                port: Some(port.to_string()),
            },
        }
    }

    #[test]
    fn an_instrument_naming_a_port_plays_there_and_its_track_follows() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.midi.add_test_port("Synth B");
        core.instruments[3].kind = external_on("Synth B");
        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        core.send_pitch_bend(0, 0x2100);
        core.send_cc(0, 74, 9);
        core.send_channel_note_off(0);
        assert_eq!(
            core.midi.sent_to("Synth B"),
            [
                vec![0xC0, 0x22],
                vec![0x90, 60, 100],
                vec![0xE0, 0x00, 0x42],
                vec![0xB0, 74, 9],
                vec![0x80, 60, 0],
            ]
        );
        assert!(
            core.midi.sent().is_empty(),
            "nothing reached the session port"
        );

        // Its program is already on the port's channel.
        core.send_note_on_with_instrument(0, 62, 100, Some(3));
        assert_eq!(
            core.midi
                .sent_to("Synth B")
                .iter()
                .filter(|m| m[0] == 0xC0)
                .count(),
            1
        );
    }

    #[test]
    fn a_tracks_next_note_elsewhere_stops_its_note_on_a_named_port() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.midi.add_test_port("Synth B");
        core.instruments[3].kind = external_on("Synth B");
        core.instruments[4].kind = external(None);
        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        core.send_note_on_with_instrument(0, 64, 100, Some(4));
        assert!(core.midi.sent_to("Synth B").contains(&vec![0x80, 60, 0]));
        assert!(core.midi.sent().contains(&vec![0x90, 64, 100]));
    }

    #[test]
    fn an_absent_named_port_plays_built_in_and_says_so_once() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.instruments[3].kind = external_on("Gone 99:0");
        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        assert!(core.take_notice().is_some_and(|n| n.contains("Gone 99:0")));
        core.send_note_on_with_instrument(0, 62, 100, Some(3));
        assert_eq!(core.take_notice(), None);
        assert!(core.midi.sent().is_empty());
        assert!(core.midi.sent_to("Gone 99:0").is_empty());
    }

    #[test]
    fn an_external_chord_sends_every_note_and_stops_them_together() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.instruments[3].kind = external(None);
        core.route_note_on(
            0,
            60,
            100,
            Some(3),
            0,
            [Some(64), Some(67), None, None],
            false,
        );
        core.send_channel_note_off(0);
        let notes = |status: u8| -> Vec<u8> {
            core.midi
                .sent()
                .iter()
                .filter(|m| m[0] == status)
                .map(|m| m[1])
                .collect()
        };
        assert_eq!(notes(0x90), [60, 64, 67]);
        assert_eq!(notes(0x80), [60, 64, 67]);
    }

    #[test]
    fn clock_reaches_every_open_port() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.clock_enabled = true;
        core.midi.add_test_port("Synth B");
        let _ = core.midi.send_clock();
        assert_eq!(core.midi.sent(), [vec![0xF8]]);
        assert_eq!(core.midi.sent_to("Synth B"), [vec![0xF8]]);
    }

    #[test]
    fn a_tracks_midi_channel_addresses_midi_out() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.channels[0].midi_channel = 5;
        core.instruments[3].kind = external(None);
        // Calls take the track; MIDI goes out on its channel.
        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        assert!(core.midi.sent().contains(&vec![0x95, 60, 100]));
        core.send_channel_note_off(0);
        assert!(core.midi.sent().contains(&vec![0x85, 60, 0]));
    }

    #[test]
    fn switching_away_from_an_external_instrument_stops_its_note() {
        let mut core = TrackerCoreBuilder::new().headless().build();
        core.midi.user_selected = true;
        core.instruments[3].kind = external(Some(9));
        core.send_note_on_with_instrument(0, 60, 100, Some(3));
        core.send_note_on_with_instrument(0, 62, 100, Some(1));
        assert!(core.midi.sent().contains(&vec![0x89, 60, 0]));
    }

    #[test]
    fn undoing_a_step_that_wrote_a_cell_twice_restores_the_first_value() {
        use crate::editor::CellEdit;
        use crate::tracker::CellAddr;
        let mut core = TrackerCoreBuilder::new().headless().build();
        let at = CellAddr::Pattern {
            pattern: 0,
            row: 0,
            channel: 0,
        };
        let vol = |v| Cell {
            volume: Some(v),
            ..Cell::default()
        };
        *core.song.cell_mut(at).unwrap() = vol(3);
        core.history.push(vec![
            CellEdit {
                at,
                old_cell: Cell::default(),
                new_cell: vol(2),
            },
            CellEdit {
                at,
                old_cell: vol(2),
                new_cell: vol(3),
            },
        ]);
        assert!(core.undo());
        assert_eq!(*core.song.cell(at).unwrap(), Cell::default());
        assert!(core.redo());
        assert_eq!(*core.song.cell(at).unwrap(), vol(3));
    }

    #[test]
    fn one_external_clock_pulse_is_one_tick() {
        // 24 pulses are one beat; at speed 6 a beat is 4 rows, as it is
        // under the internal clock.
        let mut core = TrackerCoreBuilder::new()
            .song_size(1, 16)
            .headless()
            .build();
        core.toggle_clock_mode();
        core.handle_external_start();
        for _ in 0..24 {
            core.handle_external_clock();
        }
        assert_eq!(core.engine.row, 4);
        assert_eq!(core.engine.tick, 0);
    }

    #[test]
    fn tempo_effects_change_playback_but_not_the_song() {
        use crate::tracker::{Cell, Fx, FxCmd, FX_COLUMNS};
        let mut core = TrackerCoreBuilder::new().song_size(1, 4).headless().build();
        let mut fx = [None; FX_COLUMNS];
        fx[0] = Some(Fx::new(FxCmd::Ticks, 3));
        fx[1] = Some(Fx::new(FxCmd::Tempo, 200));
        core.song.set_cell(
            0,
            0,
            0,
            Cell {
                fx,
                ..Cell::default()
            },
        );
        let (bpm, speed) = (core.song.bpm, core.song.speed);

        core.play(0, 0);
        for _ in 0..4 {
            core.process_tick();
        }
        assert_eq!(core.live_tempo(), (200.0, 3));
        core.stop();

        assert_eq!((core.song.bpm, core.song.speed), (bpm, speed));
        assert!(!core.dirty);
    }
}
