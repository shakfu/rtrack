# Changelog

All notable changes to rtrack will be documented in this file.

## [Unreleased]

## [0.4.0]

Merges `dev`, with 0.3.0 as the base. Where the branches built the same thing, 0.3.0's design stays: phrases over column aliases, scale degrees over snapping, and `CUT`/`RES`/`DRV` over `InstrumentFx`. Only what 0.3.0 lacked was taken.

### Added

- **Two modulation slots per instrument,** each an AHD envelope or an LFO (sine, triangle, square, saw) timed in ticks, adding to volume, pitch, cutoff or drive. TUI: Ctrl+G in the instrument list. GUI: Modulation in the instrument editor. Live playback, render and MIDI export follow them; cutoff and drive do not reach a SoundFont or MIDI out. Saved as format version 4, which 0.3.0 opens without the slots and refuses to save over. Previews do not play them.

- **`KILxx` ends a note xx ticks after its row starts,** so a note can have a length in one cell. The count carries into later rows; a new note or note-off cancels it. A table row can carry it. A song using it is saved as format version 4.

- **Export length.** A loop count or seconds, ending on a row boundary. CLI: `--render ... --length 2` or `--length 90s`. TUI: `:wav 2`, `:flac 90s`, `:em 3`. GUI: Export length in the File menu. `render_to_wav`, `render_to_flac`, `export_midi_with_channels` and the `export_*_to_default` methods gain a parameter.

- **Field help explains the field under the cursor:** the command's form, as `VSLxy`, and a paragraph on what it does, or on the note, instrument, volume or empty effect column. TUI: `?` in Normal mode. GUI: View > Field help panel. Both read one text in `rtrack-core` (`editor::field_help`, `FxCmd::help`); a command without help text does not compile.

- **The status bar names the field under the cursor and decodes its value:** `VSL0F` reads "volume down 15 per tick, 75 per row" at the song's speed, an instrument shows its name, a note its MIDI number. A long status message is truncated before the hint instead of hiding it. `field_hints = false` in `config.toml` turns it off. `editor::field_hint` gains the song speed and the instrument table.

- **`rtrack --version` (`-V`)** prints the version.

- **TUI: `u` undoes in Normal mode.** In Insert mode it stays a note key.

- **`RETxy` retriggers the note** every `y` ticks for the rest of its row, `x * 8` velocity steps quieter each time, for rolls and stutters. The drop lasts until the next note. A table row can carry it; a retrigger restarts the instrument's mod slots, as a note does, but not its table. Format version 4.

- **`PANxx` pans a track** from the pattern or a table row: `00` left, `80` centre, `FF` right, until the next `PAN`. It reaches the built-in synth and samples, a SoundFont and MIDI out as CC 10, and render and MIDI export, which also write the track's own pan. Format version 4.

  A balance law rather than constant power: the centre is unity on both sides, so a song without `PAN` sounds as it did.

- **Sample instruments can have an ADSR envelope** (`SampleFx::env`, `AmpEnv`), in seconds, in place of the fixed 2 ms attack and 50 ms release. TUI: the Envelope, Attack, Decay, Sustain and Release fields of the sample editor. GUI: the instrument editor's Drive, Filter and Envelope panel. Saved only when set, so a song without one keeps its format version.

- **`DETxx` detunes a track** by `(xx - 80) / 128` semitones until the next `DET`, for a static offset without a one-tick slide. `RND` varies it, and a table row can carry it. Format version 4.

- **Sample loops can play in reverse or ping-pong** (`Sample::loop_mode`). Reverse plays through to the loop end, then repeats backwards. TUI: the Loop field cycles off and each mode. GUI: beside the Loop checkbox. Saved only when not forward, as format version 4. `samples.json` has no field for it.

- **`Pan` is a mod slot destination,** `amount` `PAN` steps at full, around the last `PAN` or the track's own pan. An LFO gives autopan and an envelope a sweep. Voices now glide to a new pan over about 5 ms, as they do for `CUT`, because a pan moved every tick otherwise steps audibly.

- **Pattern loop.** Playback repeats the pattern at the current order position until turned off; `JMP` restarts it and `BRK` breaks to its own row. TUI: Ctrl+T or `:loop`. GUI: Ctrl+T or Loop in the transport bar. Exports ignore it.

- **Previewed notes stack,** so a chord can be heard while entering it. Notes previewed on one track through one instrument sound together, up to 8, each ending after its own timeout; a preview through another instrument ends them. `TrackerCore::preview_note` becomes `preview_notes`. Recording a played chord into a row is still not built.

### Changed

- **GUI: the window title names the song,** as `rtrack: song.rtrk [*]`: the file name, or the song title before the first save, with `[*]` for unsaved changes. The toolbar no longer shows the title, which was unlabelled there.

- **The audio counters restart when playback starts.** The GUI's red `!N` and the TUI's `:audio` counted from when the stream opened, so a problem hours earlier read as one in the current run. `AudioEngine::reset_stats` zeroes them; reset in the engine rather than kept as a baseline in `TrackerCore`, so a replaced engine cannot start below the baseline and hide its counts.

- **A note without a volume plays at the last volume written in its track,** or 100 if none was. It used to play at whatever `VSL`, `RET` or a table had left, so a note after a fade-out was silent. A song that relied on a slide carrying into later notes plays those notes louder.

  The last written volume over the FT2 rule, a reset on every note with an instrument: songs that write a volume once and use no slide play as before.

- **Volume entry stops at `7F`.** The column showed `00`-`FF`, but playback clamps to 127, so `80`-`FF` all sounded as `7F`. Typing a pair above `7F` now gives `7F`. Stored values above it still load and play as `7F`.

### Fixed

- **GUI: a status message stayed until another replaced it,** so a load report could sit in the status bar for hours. A key press or click now dismisses it, as a key press does in the TUI.

- **SoundFont CCs, program changes and pitch bends sounded early.** They were applied when queued, not at their tick's frame, so up to the 25 ms lookahead ahead of the notes they belong to: each `VSL` step, and the volume reset before a new note, could land while the previous row was still sounding. The built-in synth and samples were already scheduled. `AudioEngine::send_cc`, `program_change` and `pitch_bend` take the frame as a new first parameter; `None` applies now.

- **A volume on a row without a note did nothing.** It was stored for the next note and never sent to the sounding one. It now sets the sounding note's volume, also on a `PSL` row, where it was dropped.

- **`VSL`, a table volume or a volume mod slot dropped the track's volume.** Their volume events carried the unscaled value, so on a track at volume 0.5 the first slide tick doubled the note's level.

- **A volume change outlasted its note on MIDI out and a SoundFont.** `VSL`, a table volume and a volume-only row go out as CC 7, which stays on the channel, so a note after a fade stayed quiet there whatever its own volume. The engine now emits `TrackerEvent::VolumeReset` before the next note, sent as CC 7 = 100, and stopping playback sends the same on tracks that moved it. Live playback, render and MIDI export follow it.

  100, the General MIDI default, over restoring the last value seen: rtrack cannot read a device's channel volume. A channel volume set by hand on the device is replaced after the first slide.

- **`--render` and `--play` carried on when the song failed to load.** The failure went to a status line no screen showed, so a missing or corrupt file wrote a silent WAV and printed `Done.`. Both now exit 1 and name the file, and write nothing. A load that drops or repairs something, such as a missing sample, prints a note and continues.

- **A mod slot's pitch missed the note it started on.** The offset was added to the bend sent before the note-on, and a new voice starts unbent, so a slot with no attack played unbent until its value next changed. `RET` lost an earlier slide the same way.

- **A song with a sample envelope saved at a format version older builds could overwrite.** The version check saw mod slots only, so 0.3.0 could save over the file and drop the envelope.

- **`PAN` on a muted track was lost,** so unmuting left the old pan until the next `PAN`.

- **A track's pan was stored and shown but never heard.** `ChannelConfig.pan` reached no mixer. It now pans the built-in synth's and samples' voices, is sent as CC 10 at the start of a MIDI export, and the GUI slider applies it as it moves. The TUI track config has no pan field; `PAN` in the pattern sets it.

- **Tables refused `CUT`, `RES` and `DRV`,** which 0.3.0 documents them as carrying. `Table::allows` omitted them, so the editor rejected them and loading dropped them from a table. The engine already played them.

- **Some edits skipped undo:** the GUI sidebar's order buttons, the GUI transport's BPM and speed, and the TUI's `[` and `]` tempo keys.

## [0.3.0]

### Added

- **Note entry on QWERTZ and AZERTY keyboards.** `piano = "qwertz"` or `"azerty"` in `config.toml` puts the note keys at the QWERTY positions, in both frontends. On AZERTY `-` is a note key, so in Insert mode on the note column it enters a note rather than lowering the octave. Rebinding the other keys is designed in `docs/dev/keybindings.md` and not built.

- **`CHD` plays a chord on one track.** `CHDxy` adds notes `x` and `y` steps above the row's note, counted as `ARP` counts them, so `CHD47` on C, or `CHD24` in C major with Steps on, plays C E G. Both effect columns together give up to five notes. The chord shares the track's pitch bend, volume and filter, and the next note or a note-off ends all of it. It plays live, in render on the built-in synth, samples and a SoundFont, on MIDI out, and in MIDI export. A song using it is saved as format version 3.

  A command rather than note columns, which would show each note in the grid but change cells, both grids, entry, paste, undo and MIDI import. The engine expands the chord, so render and MIDI export match live playback. Design: `docs/dev/g12-chords.md`.

- **A MIDI instrument can name its own output port,** so two hardware synths can play from one song. TUI: Ctrl+O in the instrument list steps through built in, the selected port and each listed port. GUI: the Output box in the instrument editor, whose edits are now undoable. A track's note-offs, bends and CCs follow its last note to that port. An absent port plays built in, is reported once, and is tried again when playback starts. Clock, start and stop go to every open port. The name is stored in the existing `port` field, so the format does not change; rtrack 0.2.0 reads the field and sends to its selected port. Design: `docs/dev/midi-ports.md`.

  A port name is stored per song rather than mapped per machine through logical outputs, which would keep songs portable at the cost of a mapping dialog; a song opened elsewhere plays its named ports built in until they are present.

- **`CUT`, `RES` and `DRV` move an instrument's filter cutoff, resonance and drive** on built-in synth and sample instruments, relative to the instrument: `80` is its own value, and `CUTxx` moves the cutoff by `(xx - 80) / 32` octaves. A table row can carry them, so a table sweeps the filter. Voices glide to each new value over about 5 ms, since the engine sets them once per tick. A value lasts on the track until the next command of its kind or a note of another instrument. Live playback and render follow them; SoundFont and MIDI output have no filter to move.

  Computed in the engine, as the other effects are, rather than in each voice: render and MIDI export then match live playback, and tempo sync costs nothing. Previews do not play them, as they do not play tables. Mod slots per instrument, the rest of G6, are designed in `docs/dev/g6-modulation.md` and not built.

- **Effects from a newer rtrack load as empty,** with a note naming them, instead of failing the whole file. A song that uses `CUT`, `RES` or `DRV` is saved as format version 3; any other song is still saved as version 2. rtrack 0.2.0 cannot open a version 3 file: it reads the whole file at once and rejects the unknown effect.

- **`ARP` and table steps follow the song's scale.** With a scale and the new Steps setting on, they count scale degrees, as link transpose and Shift+Up/Down already did: in C major `ARP24` plays C E G. Written notes are never snapped. Live playback, render and MIDI export all follow it. TUI: song settings > Steps, `degrees` or `semitones`. GUI: song settings > Steps.

  Steps is saved as `scale_steps`. It is on for new songs and off when missing, so a 0.2.0 song keeps the arpeggios it was written with. rtrack 0.2.0 ignores the field and plays semitones. There is no per-instrument opt-out: only `ARP`, table steps and link transpose move by degree, and each is written for one track or instrument. Design: `docs/dev/g10-scale-playback.md`.

- **Delete a phrase.** TUI: `:pdel` deletes the phrase on view or the cursor track's, `:pdel NN` phrase NN, and Delete in the `:phrases` list the one under the cursor. GUI: Phrases > Delete. Tracks linked to it keep its rows as their own cells, as unlink gives them, and later phrases move down one number. Undoable.

- **TUI: phrase borders.** The separator left of a linked track shows `+` on the first row of each repetition of its phrase, and is blue for aligned links and orange for running ones. A character grid cannot draw the GUI's thin boxes between rows.

- **Linking over a track's own cells says so.** Linking a track to an existing phrase hides its cells, and unlinking replaces them with the phrase rows. The status line now gives the number hidden.

- **Synth parameter edits are undoable,** in both editors. A held key or a slider drag is one step.

### Fixed

- **Slicing a trimmed sample divided the whole file.** The whole-sample divide now cuts the trim when you set one, and each slice records the span it was cut from (`Sample::sliced_from`), so changing the count re-derives from the same audio, as before. A slice from an older file, named `_Snn`, is taken as cut from the whole file, as it was. Recording the span rather than a sliced flag keeps the trim on the second pass. Design: `docs/dev/slice-provenance.md`.

- **TUI: a narrow terminal cut the header from the right,** dropping the pattern position and track first, and a long title pushed everything off. The header now drops the `rtrack` label, step, octave, clock and Link peer count in that order, then shortens the title, then drops it; tempo, transport, position and track stay.

- **TUI: text was cut off in five popups.** The phrase list lost `Enter:link`, the table editor `Esc`, the synth editor most of its key line, and the help popup, 54 columns wide, the end of many lines. The phrase list and table editor are wider, the synth editor's keys take two lines, and the help is as wide as its widest line (75 columns) where the terminal allows.

- **TUI: an empty sample slot named a flag that does not exist,** `--load-sample <slot> <file.wav>`. It now names `:load` and `--sample <slot>:<file>`.

- **A replugged MIDI device on Linux was not reopened at startup.** ALSA port names end in client and port numbers assigned when the device appears, and the saved name had to match exactly. A name that does not match exactly now matches with those numbers ignored, for the selected port and for ports instruments name.

- **MIDI export ignored track mute, volume and default instrument,** which render and live playback apply. A muted track exported its notes, and track volume did not scale velocity. `export_midi_with_channels` now applies them; `ChannelInfo::for_export` gives render and export the same per-track state.

- **Unlinking a transposed phrase link, or deleting its phrase, changed the track's notes.** The track kept the phrase rows as stored and dropped the transpose, so it played them untransposed. It now keeps them transposed, as they played.

- **MIDI export ignored each track's MIDI channel.** It sent track N on channel N mod 16, while live playback and render use `ChannelConfig::midi_channel`. `TrackerCore::export_midi_to_default` now uses the configured channels, through the new `midi_file::export_midi_with_channels`; `export_midi` keeps its signature and the old mapping.

- **Render dropped pattern `Cnn`.** A CC reached a loaded SoundFont live but not in WAV or FLAC export. Render now sends it to the SoundFont on the track's MIDI channel, as live playback does. SoundFont render is now tested, with a SoundFont built in the test.

- **GUI synth Cutoff, Resonance and Env Amt sliders used the wrong ranges.** Cutoff ran 0-1 and was labelled in Hz, but the engine reads it as a multiple of the note frequency (presets use 1.5-20). An egui slider clamps a value outside its range when drawn, so showing the panel moved a preset's cutoff to the note's fundamental or below. The ranges now come from `SynthParams::CUTOFF_RANGE`, `RESONANCE_RANGE` and `FILTER_ENV_RANGE`, which the TUI uses too. Drawing the panel no longer changes any value.

- **TUI: Save & Quit quit when the save failed,** then deleted the autosave, losing the song. `S` in the quit prompt and `:wq` now quit only after a successful save; the GUI's Save & Quit likewise closes only after one.

- **A song that had never been saved was written to `./<title>.rtrk`,** overwriting any file of that name. `TrackerCore::save` now returns `Error::NoFilePath`, and `TrackerCore::save_as` sets the path, keeping the old one if the write fails. GUI Save opens Save As. The TUI says to use `:w <path>`, which refuses to replace another file; `:w! <path>` replaces it.

- **Saving after a MIDI import overwrote the previously open song.** The import kept the old `file_path` and left `dirty` false. It now starts an unsaved song.

- **Opening a song discarded unsaved changes without asking.** TUI Ctrl+O, `:open` and `:recent`, and GUI New, Open, Recent and dropping a `.rtrk` now ask first, as quitting does.

- **A small `.rtrk` could demand gigabytes.** `Song::repair` capped each pattern's size but not the pattern count, and every pattern is allocated at its declared size. It now drops patterns past `MAX_PATTERNS` (1024) before allocating, and the editors refuse to add patterns past it.

- **Export of a looping song never finished.** A song ending in `JMP00` loops, and a non-wrapping engine only finishes at the end of the order list, so WAV, FLAC and MIDI export ran until disk or memory gave out. Exports now run the engine with wrapping on and stop after one pass, where a backward jump ends a pass as the end of the order list does, with `MAX_EXPORT_SECONDS` (one hour) as a backstop. The last row also keeps its full length; the render used to stop on its first tick.

- **TUI: non-ASCII names panicked the renderer** where a sample name or track label was cut by bytes. `strip_slice_suffix` had the same bug.

- **Playback rewrote the song's tempo and speed.** `TPO` and `SPD` were written into `song.bpm` and `song.speed`, so the next play started from them and the next save stored them without the song being marked changed. The engine now holds the playing tempo; `TrackerCore::live_tempo` reports it, and the TUI header and GUI transport show it.

- **A `DLY` note played the previous instrument,** and stored its scaled velocity as the track volume, so the next note without a volume was scaled twice. The delayed note now keeps its row's instrument (`ChannelState::delayed_instrument`) and its unscaled velocity.

- **24-bit WAV samples loaded 48 dB too quiet.** hound returns them in +/-2^23, and the conversion scaled them as full-range `i32`.

- **`FundspPad` went silent after 32 notes.** A voice that finished on its own was dropped with its fundsp graph instead of returning it to the pool, so the pool ran dry. Dropping it also freed memory on the audio thread.

- **The sub-oscillator played at the note's pitch.** It halved a phase that wraps at 1, which gives a rectified half-sine at the fundamental with a DC offset of about half its level. It now has its own phase at half the note's frequency.

- **Exports saturate the way playback does.** Live output passes through a soft clip that is linear to 0.8 and saturates smoothly above it. The WAV and FLAC writers hard-clipped at full scale instead, so a mix that sounded fine played back was clipped in the exported file.

- **External MIDI clock plays at the sender's tempo.** An engine tick is one MIDI clock (24 per beat), and clock output sends at that rate, but clock input advanced one tick every `24 / speed` pulses: at speed 6 a row took a beat instead of a quarter, so a slaved song ran four times slow. Each incoming pulse is now one tick, and `PlaybackTiming::ext_clock_count`, which counted pulses, is removed.

- **Saving a file from a newer rtrack deleted what this version could not read.** It loads with unknown fields dropped, so saving over it lost them. `TrackerCore::save` now refuses while the song came from such a file, and `TrackerCore::needs_save_as` says so. GUI Save opens Save As. In the TUI, `:w <path>` saves a copy. Save As to the same file is refused as well.

- **The track filter ran away at full resonance.** Its damping reached 0 at resonance 1.0, so it rang forever and grew without bound on input near the cutoff. `SvfCoeffs` now caps resonance at 0.95, the limit voice filters already had, and a non-finite state resets the filter.

### Changed

- **Version 0.3.0 across the workspace, including the internal `rtrack-core` pins.** A minor bump: `rtrack-core`'s public API changed. `TrackerEvent` gains `Timbre` and `NoteOn.chord`, `Route::External` gains `port`, `ChannelState` gains fields, and `Sample` and `SampleRef` gain `sliced_from`; code that matches these exhaustively or builds them with struct literals needs updating. rtrack 0.2.0 cannot open a song that uses `CUT`, `RES`, `DRV` or `CHD` (format version 3).

- **Fuzz targets for the `.rtrk`, MIDI, WAV and AIFF parsers,** in `fuzz/`, run by `make fuzz` (`FUZZ_SECS` seconds each; needs nightly and `cargo-fuzz`, so CI does not run it). Each target writes its input to a temp file and calls the loader the editor uses; the song target skips loading the samples a file names, since those could be any local file. Two minutes per target, 3.07 million runs in all, found nothing.

- **`TrackerCore::record_song_edit` and `record_bank_edit` record a frontend's gesture as an undo step,** keyed by an optional `EditSource` so a drag folds into one step. Both frontends' slider, drag and dialog edits now go through them instead of pushing to `TrackerCore::history` directly. `phrase_spans` moved from the GUI to `rtrack_core::editor` so the TUI can use it.

- **The ten hand-written examples no longer contain the obsolete `"swing"` field.**

- **`cargo audit` ignores RUSTSEC-2026-0370/0371/0372.** `zvariant`, `zbus_names` and `zvariant_derive` are unmaintained since their merge into zbus 6. They arrive through zbus 5 from `accesskit_unix` (eframe) and `ashpd` (rfd), whose latest releases still require zbus 5. Ignored rather than removed: removing them means dropping the accessibility bridge or the portal file dialog.

## [0.2.0]

### Added

- **GUI: phrase borders.** The grid draws a faint box around each repetition of a linked phrase, blue for aligned links and orange for running ones, so phrase rows no longer look like the pattern's own notes. A side cut off by the pattern's end or the view is left open. View > Phrase borders turns them off.

- **Phrase editor.** F5 shows a phrase in the grid in place of the pattern, so a phrase can be read and edited without linking it to a track. It opens on the cursor track's phrase; Ctrl+Left/Right step through phrases, Ctrl+N and Ctrl+D add and duplicate one. TUI: `:pedit [NN]`, and Enter in `:phrases` while it is open. GUI: View > Phrase Editor, an Edit button and phrase numbers in the Phrases window, and a bar above the grid for name and length.

  The grid shows a `Sheet`, a pattern or one phrase, which the cell accessors take in place of an order position, so every existing edit and undo works on a phrase unchanged. A separate editor, as tables have, would have needed its own copy of each. Design: `docs/dev/phrase-editor.md`.

- **Instrument drive and filter.** Sample instruments get drive and a low-, high- or band-pass filter; synth instruments get drive in front of their existing filter. Both run per voice, before the envelope, so an instrument sounds the same on whatever track plays it. Edit them in the TUI sample editor and synth editor, or the GUI instrument editor; sample instrument edits are undoable. Replacing an instrument's sample keeps its settings. Live playback, previews and render share one path.

  Added beside the track effects rather than moved from them: moving would change every saved song with a track filter, with no exact equivalent when an instrument plays on two differently filtered tracks, and would remove the track-wide sweep that MIDI learn and aftertouch drive. Per-voice drive also differs from track drive, which intermodulates the voices it sums. Design: `docs/dev/g5-instrument-fx.md`.

- **Tables.** A table is a sequence of 1-16 rows that runs under each note, one row every 1-16 ticks: a pitch step in semitones, a volume, and one of `ARP`, `PUP`, `PDN`, `PVB`, `VSL`, `Cnn` or `PRG` per row. It restarts with each note, loops from a chosen row or holds its last, and stops at note-off. Instrument N plays table N, as in M8; `TBLxx` plays table xx instead. A table's pitch and effect combine with the effect columns by the two-column rules, so `[0, 4, 7]` looping plays exactly as `ARP47`. TUI: `:table [NN]`, `:tname`, `:tdel`; GUI: View > Tables. `examples/tables.rtrk` shows arpeggios, `TBL` and a volume decay.

  Pitch moves by pitch bend, as `ARP` does, so one note sustains through the steps; an external MIDI synth clips steps wider than its bend range. Tables run in the engine, so they play in render and MIDI export but not on previews, which bypass it. Design and decisions: `docs/dev/g7-tables.md`.

- **Transpose a linked phrase at playback.** `:tr N` (TUI) or Phrases > Transpose (GUI) plays a track's phrase N steps away without changing it, so one riff can play under several chords; the grid keeps showing the stored notes. Steps are scale degrees when the song has a scale and semitones otherwise, the rule Shift+Up/Down already follows. There is no per-instrument opt-out for drums: a transpose belongs to one track's link, so a drum track's link stays at 0.

- **Phrases: reuse and polymeter.** A phrase is a single-track run of rows that any track of any pattern can link to; editing it changes every place it plays. An aligned link restarts the phrase with each pattern and loops it inside; a running link keeps counting rows across patterns, repeats and jumps, so phrases of different lengths drift against each other. A linked track's header shows `[Ann]` (aligned) or `[Rnn]` (running); `P` would read as a pattern number from the order list. TUI: `:phrase`, `:phrase NN`, `:run`, `:unlink`, `:phrases`; GUI: View > Phrases. `examples/polymeter.rtrk` shows 4-, 3- and 5-row phrases together.

  Links over per-track order lists, which also give both: links keep one song position, so tempo automation, `JMP`/`BRK`, MIDI export and the pattern grid work unchanged. Per-track order lists would also allow per-track launch and per-track section lengths; neither is planned. Design and decisions: `docs/dev/g1-g3-sequencing.md`.

- **External MIDI instruments.** A MIDI instrument routed to `External` sends its notes to the selected MIDI port and nothing else. It sends its program before its first note, and again only when the channel's program differs. An instrument can name its own MIDI channel; note-offs, pitch bends and CCs from its track follow the note there. Without a selected port it plays the built-in sound, and the status line says so once.

  "Selected" means chosen in the port dialog. rtrack opens its virtual port at startup on Linux and macOS, so a port is always open, and nothing reports whether anyone listens to it. Sending there unasked would make external instruments silent. The chosen port is saved to `midi_out.json` beside `config.toml` and reopened at startup; `config.toml` is the user's to edit, so rtrack does not write it. Both port dialogs now go through `TrackerCore::select_midi_port`.

- **MIDI instrument settings in both editors.** In the TUI instrument list (F7), Ctrl+O switches a MIDI instrument between built in and the selected port, Ctrl+Left/Right change its program, and Ctrl+Up/Down step its channel through the track's and 1-16. The GUI MIDI panel has the same three settings. The TUI keys are undoable.

- **Named effect commands; `.rtrk` format version 2.** The effect column shows a three-character name and a hex parameter: `PVB44` where it showed `444`. Typing the old hex digit still enters the matching command. `Fxx` is now two commands: `TIC` for ticks per row and `TPO` for tempo, picked by the parameter as before. A MIDI CC names its controller in the command (`C07 40`), so the instrument column no longer holds it. Each cell holds two effect columns, and both play. The second shows when the pattern on screen uses it, or always after `:fx2` (TUI) or View > Second effect column (GUI); a per-track count would have given tracks different widths. `=` on an effect field opens a prompt with its text, so any command, including `Cnn` with its controller, can be typed by name; hex keys still enter the old commands, so letters cannot double as name prefixes. Name table and design: `docs/dev/g4-g8-format.md`.

  Files from earlier versions load and convert. rtrack 0.1.3 opening a version 2 file warns that it is from a newer version, then drops every effect; saving it there loses them. Converting `Cxx` takes the controller from the cell's instrument column. On a `Synth` track the engine used the default instrument when that column was empty; those cells now send controller 0.

- **Instruments are typed.** Each instrument is one of a MIDI voice (built-in preset by program), a synth with its own parameters, or a sample, stored as `kind` in format version 2. An instrument with both a sample and synth parameters could exist before; the sample always won, so loading keeps the sample and reports the dropped parameters. The TUI synth editor no longer opens on a sample instrument, since that would now replace the sample. Routing and MIDI output are otherwise unchanged. Design: `docs/dev/g4-g8-format.md`.

- **GUI: drag trim, slice and loop edges on the sample waveform.** In the Samples tab, the edges of the viewed slice set can be dragged, and so can the viewed slot's loop points. An edge shared by two slices moves both, so the set stays contiguous; `SampleBank::move_boundary` holds that rule and the clamping that keeps every span at least one frame long. Tabs mark what can be grabbed: trim and slice edges at the top, loop points at the bottom. A loop start at its default sits on the trim start, and the half of the waveform pressed picks which moves. Playback follows the drag, and the whole gesture is one undo step. Alt-drag moves one slice only (`Coupling::Alone`): shortening a slice's tail then leaves a gap, rather than moving the next slice's start back into the tail. The TUI's trim and loop fields now use the same rule. Arrow keys move a shared edge on both slices, Shift with an arrow moves one, and a loop point can no longer be stored outside the span it plays in.

- **Snap loop points to zero crossings.** `z` in the TUI sample editor, and *Snap to zero* in the GUI instrument editor, move both loop points to the nearest rising zero crossing within 20 ms of each (`Sample::snap_loop_to_zero_crossings`). Both frames at the seam are then near zero on the same slope. A 440 Hz sine looped over 49.9 periods had a step at the seam 10.4 times the 99th-percentile step; after snapping, 1.4 times. The snap is one undo step. It moves value and slope into line, not the waveform shape, so a seam between unlike material can still be heard; a crossfade would remove that.

- **`9xx` sample offset.** A note with `9xx` starts its sample `xx`/256 of the way into the played span: `9 80` starts halfway through a slice. The offset is relative to the span, not ProTracker's absolute `xx * 256` frames. Slices vary in length, and at 44.1 kHz the absolute form reaches only 1.5 s. It applies to samples only, and only with a note on the same row. `TrackerEvent::NoteOn` gains a `sample_offset` field, and `AudioCommand::SampleNoteOn` an `offset`; code that builds either needs the new field. `examples/sample-offset.rtrk`, generated by `cargo xtask regen-examples`, demonstrates it.

- **Two effect commands, `7xx` and `8xx`.** `7xx` plays the row's note with probability `xx/255`; a suppressed note leaves the sounding note and the channel volume alone rather than cutting it. `8xx` re-runs the channel's last continuous effect with its parameter varied by up to `xx` either way.

  `8xx` covers only `0xy`-`5xy`, the effects read on every tick. Randomizing a position jump, pattern break or program change would scramble playback rather than colour it. It varies the parameter as written, not the last randomized one, so consecutive `8xx` rows deviate from the written value instead of random-walking away from it.

  The generator is a xorshift seeded to a fixed value at every playback start, so a song sounds the same each time and an offline render matches the editor. LSDj spells these `B` and `Z`; both letters were already taken.

- **Transpose follows the song's scale.** Shift+Up/Down moves by one scale degree when a scale is set, and by one semitone otherwise. An off-scale note is snapped before it is moved, so transposing chromatic material into a scale converges rather than preserving the offset. `Cell::transpose_note` now takes the scale, so both frontends share the behaviour.

- **Scale-constrained note entry.** A song can carry a root and scale (`Song.scale`, 26 scales in the new `rtrack_core::theory`); keyboard entry then snaps each note to the nearest pitch in it, ties resolving downward. Set it in the TUI with the `Scale` row of `:set`, typed as `C# dorian` or `off`, or with the two selectors in the GUI settings dialog.

  Snapping happens in each frontend's `try_enter_note`, via `Song::snap_entry`. Quantizing inside the data model would have rewritten notes arriving from a file, the clipboard or MIDI input, so choosing a scale never touches material already in the song. An unparseable scale name is reported and leaves the setting alone, rather than reading as "off" and silently disabling quantization.

  A scale is a 12-bit mask over semitones rotated to its root, so no music-theory dependency was added; `tonal_rs` and `rust-music-theory` were both evaluated and rejected (`docs/dev/music-theory-crates.md`).

### Fixed

- **Removing tracks removes their phrase links and solo.** Reducing the channel count dropped the removed tracks' cells but kept their links, so adding a track back brought back its old phrase. A solo on a removed track stayed set and muted every track left. Both frontends now call `TrackerCore::set_channel_count`, which resizes the patterns, links and track configs in one place; each had its own copy of the resize. Undoing a reduction restored the tracks but not their configs, which live outside the song, so the GUI pattern matrix panicked on the first track without one. The step now records the configs too (`Edit::Tracks`), so undo brings back a track's name, mute and effects; a dragged count is still one step.

- **GUI: typing in a text field no longer edits the pattern.** Grid keys were read while a name or value field had focus, so typing a phrase or song name entered notes in Insert mode, and Backspace deleted a pattern row in Normal mode.

- **GUI: a two-digit value goes into one cell.** The cursor moved down after each hex digit, so typing `70` put `7` in one row and `0` in the next. It now stays on the cell, as in the TUI.

- **GUI: inserting and deleting a pattern row are undoable.** They changed the pattern without recording an undo step.

- **A track's MIDI channel addresses only the SoundFont and MIDI out.** Live playback keyed the built-in synth's and samples' voices by the track's MIDI channel but track effects by track, so a track moved to another MIDI channel played through that channel's filter and effects, and two tracks sharing one cut each other's notes. Render keyed everything by track. Both now key the built-in synth, samples and track effects by track, and the SoundFont and MIDI out by MIDI channel, which keeps General MIDI channel 10 drums. The note, note-off, pitch-bend, CC and program-change calls on `TrackerCore` take a track index; frontends no longer convert with `midi_channel_for`.

- **With a SoundFont loaded, synth instruments stop at note-off.** A channel note-off skipped the built-in synth whenever a SoundFont was loaded, though synth instruments still play on it, so their notes rang until the next note on the track.

- **Pitch and volume effects play live on the built-in synth and samples.** The engine's pitch bends and volume changes reached only the SoundFont and MIDI out live; the built-in synth and the sample engine had the setters, used only by offline render. `ARP`, `PVB`, `PUP`, `PDN`, `PSL`, `VSL` and tables therefore changed a render but not what was heard while playing, on any synth or sample instrument. Live playback now sends the offset and the volume to both, at the event's frame.

- **Render honours track mute, track volume and the default instrument.** The renderer ran its engine without the per-track state live playback gives it, so muted tracks rendered, track volume was ignored, and a note with no instrument rendered without the track's default instrument. `render_to_wav` and `render_to_flac` take the tracks' `ChannelConfig`s in place of their effect parameters, and `TrackerCore::channel_effects_params_slice` is gone. Solo is a listening aid and is not rendered.

- **GUI: transposing notes is undoable.** Shift+Up/Down changed the cells without recording an undo step.

- **An instrument's MIDI program selects its built-in preset.** Instruments with a program set played the preset numbered by their slot instead, so slot 0 named "Organ Pad" with program 6 played Saw. The program was saved and shown but never used. Loading an older file notes each instrument whose sound changes. Seven bundled examples change: their instruments now sound as named.

- **MIDI import no longer changes the instrument of notes with a CC.** The importer wrote each CC's controller number into the instrument column, so a CC7 on a note row made that note play instrument 7. The controller is now part of the effect command. A CC or program change goes into the first free effect column instead of being dropped when the first is taken.

- **TUI: mouse clicks land on the field drawn under the pointer.** The click handler assumed each track was one column wider than drawn, so clicks drifted one column right per track. It now uses the renderer's layout constants.

- **Loading a sample is undoable.** Every load path records one step: the TUI file browser, the GUI *Load Sample...* button, and *Load Directory* in both. Loading over an occupied slot could not be taken back before. A directory load's step includes the tempo its `samples.json` sets. `SampleSnapshot` now also holds each track's default instrument: a TUI load sets it, and undo otherwise left the track pointing at the emptied slot. Loads now mark the song modified; only the GUI did before. Samples given on the TUI command line are part of the starting state, not undo steps.

- **Looping samples interpolate across the loop seam.** Near `loop_end` the interpolator read the frames after it, and just after wrapping it read the frame before `loop_start`; neither plays next. At any rate other than 1.0 this bent the waveform once per pass. Measured on a seamless 8-period loop surrounded by constant audio, the output deviated from the ideal sine by up to 0.94; it now stays under 0.001. The frame before `loop_start` is still read before the first wrap, when it is the audio that just played.

- **A SoundFont that fails to load no longer silences everything.** `AudioEngine::new` fails when the `sf2` file cannot be opened, and both frontends treated that failure as having no audio at all. A config carried over from another machine played nothing, and the reason appeared only briefly in the TUI status bar and not at all in headless `--play`. Both frontends now call `AudioEngine::new_with_sf2_fallback`, which retries without the SoundFont and reports why it was dropped. The TUI shows that report after the song loads, and `--play` prints it to stderr. `AudioEngine::new` still fails on a bad path, for callers that need the SoundFont.

- **Re-slicing a sample into fewer pieces clears the old slices past the new ones.** `slice_sample` wrote only the slots the new division used, so going from 16 slices to 8 left slots 8-15 holding the 16-way slices, overlapping the new ones and still playable. The GUI re-slices on every count change, so dragging the count down produced this. With `SliceRange::Source`, same-file slices directly after the new ones are now cleared. A slot holding the file loaded whole, or an instrument renamed by hand, is kept. `Span` clears nothing: it replaces only the slots it writes. `Source` also started from the wrong slot. The TUI used the slot being edited, which left the earlier slices of the set in place. The GUI used the lowest slot holding the same file, which wrote over that file loaded whole elsewhere. Both now start from the first slot of the contiguous slice set (`SampleBank::slice_set_start`).

- **GUI: viewing a sample in the Samples tab no longer slices it.** The slicing controls apply when a setting changes, and the settings in force on arriving at a sample counted as a change. Selecting an unsliced sample cut it into eight. Those settings are now the baseline for that slice set; changing the count, sensitivity, mode or range still applies at once. A *Slice* button applies them by hand, shown only when the set does not already hold the slices they would produce. The comparison and the preview markers use the new `rtrack_core::sample::plan_slices`, which `slice_sample` also calls. The equal-slice markers previously rounded differently from slicing, off by up to `count - 2` frames.

- **Loop markers on a slice are drawn where playback loops.** The GUI instrument editor and the TUI sample waveform drew the stored loop points. Playback clamps them into the slice, so a looped slice with the default points showed its loop at the start of the whole file.

- **TUI song settings no longer mark the song modified for tabbing through it.** `settings_apply_field` pushed an undo entry and set the dirty flag for any field it visited, so opening `:set` and closing it left an unsaved-changes marker and a spurious undo step. A field whose buffer still equals the song's value is now skipped. The value is read through one `settings_field_value` helper, which also seeds the buffer.

- **TUI song settings: typing now replaces the field's current value.** The edit buffer is seeded with that value and every character appended to it, so entering a scale over the seeded `off` produced `offc minor` unless you backspaced first. The first character typed after selecting a field clears the buffer; Backspace still edits the seeded value rather than dropping it, so correcting one digit of a BPM works as before.

### Changed

- **Version 0.2.0 across the workspace, including the internal `rtrack-core` pins.** A minor bump: 0.1.3 drops the effects of a format version 2 file, and the `TrackerCore`, render and event signatures listed below changed.

- **GUI: a new song has 4 tracks, and the window opens 900 px wide to fit them.** The GUI started and File > New made 8 tracks where the core and the TUI make 4; it now uses the core's default.

- **Groove replaces swing.** `Song.groove` is a list of relative row lengths that repeats by pattern row: `[67, 33]` is the old swing 67, and `[55, 45, 52, 48]` pushes and pulls over four rows, which swing could not express. A cycle lasts as long as the same rows played straight. Set it in song settings as text (`67 33`, `off`, or one number for swing). Older files' `swing` becomes the equivalent groove on load and is no longer written; the timing is identical to the frame, checked for every swing value at several tempos and sample rates. MIDI export now applies the groove; it ignored swing.

  Row weights over M8's ticks-per-row grooves: weights stretch tick length as swing did, so speed and `TIC` keep their meaning, each row runs the same number of effect steps, and old songs convert exactly. Tick-count grooves would replace speed, convert swing lossily, and give longer rows more effect steps. Design: `docs/dev/g9-groove.md`.

- **Cell edits are recorded by storage address.** `editor::CellEdit` holds a `tracker::CellAddr` in place of `pattern_idx`, `row` and `channel`; `Song::address`, `cell` and `cell_mut` resolve and access it. Both editors now read and write cells only through `Song`, so a later phrase link edits the phrase wherever it shows. Undo applies a step's old values in reverse, so a step that writes one stored cell twice restores its first value; `Song::addresses` lists a block's distinct cells for operations, such as transpose, that must change each once.

- **Track types are gone.** A track was `MIDI`, `Synth` or `Sample`, but the instrument decided what played, so the type only gated the default instrument, and inconsistently: note entry filled it on `Synth` and `Sample` tracks, playback on `Synth` tracks only, so a `Sample` track's empty instrument cells played the default synth. Every track now fills its default instrument, in entry and playback. The header label shows the kind of that instrument (`[SMP]`, `[SYN]`, `[MID]`, `[EXT]`, or `[---]` for none). Both track dialogs show the effects for every track; the TUI dialog's Instrument field steps through none and 00-FF, and Enter on it loads a sample into the track's slot. It no longer steps through loaded sample slots only. Older files keep their sound: a `MIDI` track's default instrument, which never applied, is dropped on load.

- **Offline render routes notes as live playback does, and plays the SoundFont.** The renderer kept its own routing rules, which differed from live: an instrument with neither a sample nor synth parameters rendered the default voice instead of its preset, and a missing sample rendered a preset instead of nothing. It now calls `rtrack_core::routing::route`. An `External` instrument renders as its preset, since a render has no MIDI port. With a SoundFont loaded, built-in MIDI instruments play it both live and in render; they played the preset synth before. `rtrack --render` uses `--sf2` or the configured SoundFont. `render_to_wav` and `render_to_flac` take `&[Instrument]` and an optional `SoundFont`; `ExportInstrument` and `TrackerCore::export_instruments` are gone.

- **Notes play in one place.** Every note also went to the MIDI port, whatever played it, so external gear doubled the built-in sound and could not be addressed alone. Only a MIDI instrument routed to `External` now sends notes to MIDI; nothing in the editors sets that yet. Live playback decides through `rtrack_core::routing::route`, which the offline renderer will share. A sample instrument whose file is missing is now silent; it fell back to a preset synth.

- **Two effect columns play together.** Flow commands (`JMP`, `BRK`, `TIC`, `TPO`) are read from both, the right-hand one winning a conflict. Tick-0 commands fire from both, so `DEL` and `OFS` combine: a delayed note keeps its offset. Pitch slides move one offset, arpeggio and vibrato add to it, and volume slides add. `RND` varies the last continuous effect in its own column. Arpeggio now adds to a slide in progress; it reset the pitch to the note before.

- **Undo history moved into `TrackerCore`.** `TrackerCore` now owns the `EditHistory`, the pending-edit snapshot (`begin_edit`, `begin_edit_with_samples`, `commit_edit`, `cancel_edit`) and `undo`/`redo`. Both frontends had their own copies of the undo-apply logic, and each core mutation needed a snapshot call in each frontend; the sample loads had none. Frontends now only clamp their cursor after `undo`/`redo`. `load_file` clears the history itself.

- `Note::from_midi` replaces the MIDI-to-note arithmetic that `Note::transposed` carried inline, and `NoteValue` gained `name`, `from_name`, and one `PITCH_NAMES` table behind both `name` and `display_name`. The GUI instrument editor and TUI sample editor each held their own copy of a note-naming array and function; both now call `tracker::midi_note_name`. Displayed names are unchanged.

- **rtrack-tui: ratatui 0.29 -> 0.30, crossterm 0.28 -> 0.29.** Clears RUSTSEC-2026-0002 and RUSTSEC-2026-0253, two soundness advisories against the `lru` 0.12 that ratatui 0.29 pinned. crossterm moves with it because ratatui 0.30's default backend is built on 0.29; keeping 0.28 would link two copies of crossterm with separate terminal state.

- **The slice preview is computed once per change, not once per redraw.** Both editors ran transient detection on every repaint: 3.8 ms on a 60 s sample, against a 5 ms TUI redraw during playback. `rtrack_core::sample::SlicePlanCache` keeps the planned spans until the sample, its trim or a slice setting changes; a cached call takes 3.3 ns. It holds the sample's buffer, not its address, so a reloaded file at a reused address cannot match. The TUI markers now come from the same plan as slicing, which drops the transient marker at the span start and fixes the equal-slice rounding described under Fixed.

- **rtrack-gui: eframe/egui 0.31 -> 0.36; `rust-version` 1.89 -> 1.95.** 0.36 requires Rust 1.95. rtrack-core and rtrack-tui keep 1.89, and the CI msrv job checks both floors. The upgrade clears the last three `cargo audit` findings: quick-xml RUSTSEC-2026-0194/0195, paste and ttf-parser. The `.cargo/audit.toml` ignores are removed.

  The renderer stays glow, not wgpu, which eframe made the default in 0.34. This limits the upgrade to API changes and keeps the wgpu dependency tree out. On Wayland compositors without server-side decorations (GNOME), the Adwaita title bar no longer draws the window title. Drawing it pulls in `ab_glyph` and the unmaintained `ttf-parser`.

## [0.1.3] - 2026-08-26

Note on versioning: the `0.1.2` published to crates.io is older than the `0.1.2` that sat in this repository -- the published `rtrack-core` has no `editor`, `error`, `fs` or `keymap` module. The version was reused across substantively different code. 0.1.3 is the first release where the tag, the published crates and the repository describe the same thing, and the release commit is the one tagged.

### Fixed

Four bugs of one shape, listed worst first. Each was a length that came from outside -- a song file, a MIDI file, an AIFF header, a constant that stopped matching its neighbour -- used to size an allocation before anything checked it. Every one is reachable by opening a file.

- **The AIFF loader no longer takes a header's word for how much to allocate.** Every length in `load_aiff` was a number the file declared about itself, used to size a buffer before anything was read. Three of them were unchecked (`sample/mod.rs`)

  - A `COMM` chunk shorter than the 18 bytes of fields the parser reads was read into a buffer of the declared length and then indexed past it anyway, panicking instead of reporting a malformed file. It is now refused

  - An `SSND` chunk declaring fewer than 8 bytes wrapped `chunk_size - 8` round to near `usize::MAX`, which went straight into `Vec::resize`. It is now refused

  - `num_frames x channels` sized the sample buffer directly. `u32::MAX` frames of 65535 channels asked the allocator for 1.1PB and **aborted the process** -- past the point where a panic could be caught and turned into "could not open that file". The bound is now the audio actually present, which is what the decode loop already stopped at. A zero bits-per-sample field, which made the stride zero, is refused

  - Chunk reads are also capped at the size of the file on disk, so a chunk claiming more than the file contains is refused rather than reserved for

- **Loading a song no longer trusts the sizes the file declares.** A pattern's geometry is stored in a `.rtrk` separately from its cell data, and `Pattern::conform` allocates `rows x channels` cells from the declared figures whatever the data actually holds -- so two integers in a small file were an unbounded allocation. `Song::repair` corrected every size that was too *small* and none that was too large, despite `MAX_CHANNELS` having existed all along. A file declaring 9000 channels loaded and produced a song 562 times wider than the editor can display; one declaring `usize::MAX` panicked with "capacity overflow" inside the function whose stated job is to make a file from disk safe to open (`tracker/song.rs`)

  - `repair` now clamps the channel count to `MAX_CHANNELS` and the row count to a new `MAX_ROWS_PER_PATTERN`. Both ceilings are the ones the TUI and GUI already impose when those values are edited, so the clamp only rejects songs that were never editable in rtrack to begin with

  - Each clamp is reported through the returned repair list, which both frontends already put in the status line, rather than being applied silently

- **MIDI import bounds the song it will build.** The importer sized the song from the largest absolute tick in the file -- delta times added up, bounded only by their own encoding -- and allocated every pattern between the start and that point. A hand-built **37-byte** MIDI file containing one note event produced a song of 19,987 patterns; larger deltas or a smaller division value scale that linearly into gigabytes (`midi_file.rs`)

  - The song is capped at `MAX_IMPORT_PATTERNS` (1024, a little over two hours at the default 64 rows and 120 BPM, so nothing musical reaches it)

  - `import_midi_with_report` is the new entry point, returning the truncation alongside the song. `TrackerCore::import_midi_file` puts it in `LoadReport::repairs`, the same field a `.rtrk` load uses, and the TUI now runs a MIDI import through the same `describe_load` formatting as a song load instead of discarding it. A song that quietly lost its second half is worse than one that says it did. `import_midi` remains, as a wrapper that drops the report

  - Accumulating delta times now saturates instead of overflowing. `abs_tick += delta` panics in a debug build once the total passes `u32::MAX`, and in release folds late events back to the beginning of the song

- **`make test` no longer rewrites the developer's real recent-files list.** Saving a song records it in `~/.config/rtrack/recent.json`, and the frontend tests that exercise a save called the real save path -- so running the suite left test paths under `/tmp` in a menu the user actually sees. Observed, not theorised: the list held `/tmp/rtrack_test_roundtrip.rtrk` after a test run. The tests were right to call the real path; what was wrong is that the path had nowhere else to go, so `config::set_config_dir_for_test` now redirects config reads and writes for the process, and both frontends' test constructors call it (`config.rs`, both frontends)

- **The send buses were still allocating on the audio thread.** 0.1.2 fixed the master and per-channel scratch buffers to be sized from what the device says it may ask for, up to 16384 frames, and stated that the callback no longer allocates whatever buffer size the backend hands it. The send-bus input buffers kept their fixed 4096, so a larger callback with a bus enabled reached `ensure_size` and grew them from inside the callback -- the invariant held only while send buses were off (`audio/effects.rs`, `audio/mod.rs`)

  - `SendBus::new` now takes the frame capacity, so the audio thread sizes its buses to the same figure as the render scratch and `ensure_size` has nothing left to do there. The offline renderer still grows on demand, which costs it nothing

  - The existing oversized-callback test asserted this invariant but could not reach the breach: `RenderState::for_test` fixed the scratch at 4096, so its blocks never exceeded it, and its buses were disabled by default so the per-channel path never ran. `for_test_with_capacity` exists now, and two tests cover a full-size block and an oversized one with a bus engaged

  - `effects.rs` had its own copy of `MAX_CALLBACK_FRAMES` with a comment reading "must match audio/mod.rs". That duplication is how the two came to disagree; the copy is gone

  - The voice-snapshot buffer the callback fills for the UI is built at capacity rather than empty, and `clear_inputs` and `process_to_master` clamp instead of slicing straight, so a disagreement between the three lengths is quiet rather than an unwind through the audio callback

### Added

- **Both frontends now share one clipboard and one undo subsystem.** `rtrack-core::editor` holds `SubColumn`, `Clipboard`, `Edit` and `EditHistory`, and the TUI and GUI both run on them. What was duplicated: `SubColumn` twice, two clipboards with different shapes (the GUI copied a single cell, the TUI a whole row), and two undo implementations with *different coverage*:

  - The TUI cloned the whole `Song` per undoable action. Expensive, but complete: pattern add/clone, order-list edits and song settings were all undoable because all of them live in the song

  - The GUI recorded per-cell diffs. Cheap and right for typing, but its `Edit` enum could only describe cells and the sample bank -- so **adding a pattern, cloning one, or removing an order entry was not undoable in the GUI at all**

  - The shared `Edit` is neither: cells stay diffs, a structural change carries a before/after song snapshot, and `Edit::Group` covers an action that changes several of these at once -- slicing rewrites the sample bank and renames instruments together, and undoing one without the other leaves a state the user never made

  - The TUI's call sites snapshot *before* they mutate, which does not fit before/after pairs. Rather than convert thirty-three of them, each one a chance to get undo subtly wrong, the snapshot is held and the pair completed once per input event. A keypress is one undo step, as it always was; several snapshots within one key collapse into it. `undo`, `redo` and slicing commit any outstanding snapshot themselves, so a future caller adding a `push_undo` on a new path cannot silently lose a step

  - The shared `Clipboard` keeps a run and a rectangle apart, where a run is one cell for the GUI and a row for the TUI

- **Held controls are undoable, and a whole drag is one step.** The song settings in the GUI and the sample-editor fields in both frontends were outside undo entirely -- change the channel count in the GUI, or a sample's trim point anywhere, and there was no way back. They were left out for a real reason, which the TODO named: these are drag values and repeating arrow keys, so recording each change would bury the history under a single gesture

  - `EditSource` tags an edit with the control it came from, and the history amends the step it already has rather than pushing another. Coalescing keeps the *first* "before", so undo returns to where the value stood before the drag began rather than one frame back. A run of 500 frames weighs exactly what one step weighs

  - The run ends when something else happens, when focus moves to another field, or when the dialog closes -- two visits to the same control with a gap between them are two things the user did. Cell diffs never coalesce: they describe distinct cells rather than successive values of one

  - The step's size is now cached rather than recomputed. `approx_bytes` walks every pattern of a song snapshot, and eviction and undo were paying that walk again for a figure that cannot have changed

- **Dependency automation** (`.github/dependabot.yml`, `.github/workflows/audit.yml`). Dependabot groups routine minor and patch bumps into one weekly PR rather than one per crate -- forty direct dependencies raising individual PRs is how this gets switched off again -- and holds back *minor* bumps of the pre-1.0 UI and audio stacks (egui, eframe, ratatui, crossterm, cpal, fundsp), where a minor version is a migration rather than an update

  - `cargo audit` runs weekly on a schedule as well as on dependency changes, because an advisory is published against a dependency without anybody touching this repository. It is a separate workflow from `ci.yml` for the same reason: when it goes red it is reporting something about the world, not about the commit under test

- **The undo history is bounded by memory rather than by step count.** `MAX_UNDO_BYTES` (64MB) and `MAX_UNDO_STEPS` (1000) are in `constants.rs`. A step carries whatever it has to put back, so its size follows the song and a fixed step count caps the wrong quantity -- measured, a hundred steps of a 64-pattern by 16-channel by 256-row song is about 290MB, and a 256-pattern one 1.15GB, against 1.6MB for a song the size of the shipped examples. The oldest steps are dropped until the total fits, so a small song keeps a deep history and a large one a shallower one, with the same ceiling either way. The newest step is never evicted, however large: an undo key that silently does nothing is worse than one step over budget

- **The GUI can undo structural edits.** New pattern, clone pattern, remove and duplicate order entry now record an `Edit::Structure`, from the keyboard and from the pattern-matrix buttons alike. Undo also brings the cursor back inside the restored song, since undoing "add pattern" removes the order entry the cursor was moved onto (`input.rs`, `pattern_matrix.rs`)

- **The GUI wakes itself while there is something to service.** `poll_midi_input`, `sync_link` and `auto_save` all run inside `update`, which egui only calls in response to input unless something requests a repaint -- and the only two requests were conditional on playback running or the visualiser being open. With the transport stopped and the visualiser closed, a MIDI keyboard went dead and a dirty song sat unsaved until the user moved the mouse. `idle_repaint_delay` asks for a wake every 16ms while MIDI or Link is connected, every second while merely unsaved, and not at all when there is nothing to do (`app.rs`)

- **Tests for the GUI's file handling, drag-and-drop and idle behaviour**, and for the pattern grid's hit-testing. The GUI went from 33 tests to 69

- **A hostile-input test suite** (`rtrack-core/tests/hostile_input.rs`) covering all four formats rtrack opens but does not write: `.rtrk`, `.mid`, `.wav`, and `.aiff`. It asserts the weak rule deliberately -- reject or bound, never panic, and never size an allocation from a number the file chose -- and combines hand-picked shapes with a truncation sweep over every prefix of a valid file and a single-byte corruption sweep over the header region. The byte-flip sweep rediscovered the `COMM` defect above on its own. This is a stand-in for the fuzzing on the TODO, which needs a nightly toolchain and cannot run in CI as it stands

- **The pattern grid's hit-testing is a function rather than a closure.** The pointer-to-cell mapping lived inside `draw_grid`, so reaching it needed a live `Ui` and nothing tested it -- despite being pure arithmetic over layout constants that decides what every click in the editor does. It is now `hit_test` over a `GridGeometry`, covered by twelve tests: rows, channels, the four sub-columns, both scroll axes, the gutter and header, and the agreement between `max_visible_channels` and what `hit_test` considers in range

### Security

- **Five advisories against dependencies, four of them cleared by a lockfile update** -- found by adding `cargo audit` (below), not by reading. `webbrowser` (browser argument injection via `BROWSER`), `anyhow`, `event-listener`, `memmap2` and `rand` all had fixed versions available within existing semver constraints, so `cargo update` resolved them with no manifest change

  - Two remain, both high severity: `quick-xml` quadratic run time on duplicate attribute names, and an unbounded namespace-declaration allocation. rtrack does not depend on `quick-xml`; it arrives at 0.30 through `eframe -> egui-winit -> accesskit_winit -> ... -> zbus_xml`, the Linux accessibility bridge parsing D-Bus introspection XML. Nothing rtrack opens reaches it -- song, MIDI and audio files are not XML. The pin is inside eframe 0.31's tree and cannot be lifted from here, so clearing it means upgrading egui/eframe. Recorded with that reasoning, and with the way out, in `.cargo/audit.toml`

  - This turns the egui upgrade from housekeeping into something with a security reason attached

### Changed

- **`Song::save` and `Song::load` are deprecated in favour of `SongFile::save` / `SongFile::load`.** They read and write a bare song: instruments, sample references, mixer state and MIDI-learn mappings live in the same file and were silently dropped, so a `.rtrk` opened through `Song::load` came back missing most of what had been saved

  - The second reason is the one that matters. Nothing in `Song::load` checks that what it parsed is structurally possible, and its signature gives a caller no hint that anything should. A `.rtrk` is user-editable text: it can name patterns that are not there, declare a geometry its cells do not match, or ask for more channels than the editor can show. `Song::repair` exists for exactly that -- and is easy not to know about when the call that produced the `Song` never mentions it. This is the same class as the loader bounds fixed above, one layer up in the API

  - Both still work; deprecation says do not reach for this, not that it stopped functioning. A test pins that `SongFile::load` reads what `Song::save` wrote, so the note points somewhere real

  - `SongFile::load` now documents that parsing is not validation, with a runnable example of the load-then-repair pair the editor itself uses

- **Version bumped to 0.1.3 across the workspace, including the internal `rtrack-core` pins.** Publishing the frontends against an unbumped pin would have built them against the old core; `cargo publish --dry-run` catches this and it is the reason for the note at the top of this entry

- **An unsaved song's auto-save no longer lands in the working directory.** The fallback name had no directory, so it resolved against wherever rtrack was launched from and left a hidden `.untitled.rtrk.autosave` there -- from `$HOME`, in `$HOME`. It now goes to a temp path named after the song title, so two unsaved sessions do not overwrite each other's recovery file. Saving a song for the first time removes the copy it left behind: the path is remembered rather than derived, because the frontends set `file_path` before calling `save`, by which point the temp location can no longer be worked out (`types.rs`, `core.rs`)

- **Rustdoc warnings are gated.** Thirteen broken intra-doc links -- `points[i]` and `<slot>-<name>` read as markup, public documentation linking to the private `write_atomic`, unresolved paths to `SliceRange` and `SliceOverwrite` -- are fixed, and `make ci` and the CI workflow now run `cargo doc` with `-D warnings`. For a crate published to crates.io these are what docs.rs renders, which is the first thing a reader sees

- The release build workflow triggers on bare-version tags as well as `v`-prefixed ones. The repository's existing tag is `0.1.2`, so a `v*`-only filter meant a tagged release never built

- **The generated example is regenerated from its generator.** `examples/sliced-amen.rtrk` predated `cargo xtask regen-examples` and had never been produced by it: it carried eight ascending pitches over ten rows, which would pitch-shift every slice of a drum break, where the generator places one slice per instrument at its root note. `make check-examples` had been failing on this, so the gate that exists to keep the example honest was itself red

- README corrections in the per-crate readmes, which are what crates.io renders: `rtrack-core` claimed Rust 1.70+ against a declared `rust-version` of 1.89, and all three linked the licence as `../LICENSE`, a path that leaves the package root and so renders dead on crates.io. The link now points at the file in the repository

- README corrections: 12 effect commands, not 16; the test count; the auto-save description, which said "temp file" but writes beside the song; the architecture tree, which omitted `error.rs`, `fs.rs`, `keymap.rs` and placed `midi_file.rs` under `midi/`. The GUI section now says MIDI import is TUI-only

## [0.1.2] - 2026-08-22

### Fixed

- **Offline export stopped allocating a set of buffers per tick, and no longer holds the whole render in memory to write a WAV.** The tick loop allocated its master pair plus, with channel effects or send buses engaged, one pair per effect channel -- thirty-four `Vec<f32>`s per tick, zeroed and dropped. At 170bpm a tick is about 15ms, so a five-minute export spent well over a million allocations on buffers whose size barely changes. They are now allocated once and reused, resized only when a tempo change moves the frames-per-tick past the largest seen. The song body and the release tail were the same code twice; they now share one block renderer (`sample/export.rs`)

  - WAV export writes each block as it is rendered instead of accumulating the song and encoding at the end, which for five stereo minutes at 44.1kHz was about 105MB of `f32` before encoding started. FLAC still renders whole: its encoder takes the input as a single source

  - Output is unchanged. Both paths -- with and without channel effects -- were rendered before and after and compared byte for byte

- **The audio callback no longer allocates, whatever size buffer the backend hands it.** The scratch buffers were sized for a fixed 4096 frames at stream setup, and the callback called `ensure_capacity(frames)` to grow them to fit anything larger -- a blocking allocator call on the audio thread, which is exactly the dropout the buffering exists to prevent. This was not theoretical: ALSA on a test machine asks for 4410 frames, a tenth of a second at 44.1kHz. Two changes (`audio/mod.rs`):

  - The buffers are sized to the largest buffer the device says it may ask for, clamped to a sane ceiling so an implausible figure cannot talk rtrack into allocating for it. On the machine above that took oversized callbacks from one per session to none

  - A callback larger than the buffers is rendered in blocks they can hold rather than by growing them. This is free -- the DSP is sample-wise, and each buffer was already rendered in segments so that commands land on their own frame -- and it is what covers a backend that reports no buffer size, or asks for more than it said it would

  - Commands stamped for a frame in a later block still land on that frame; blocking is a rendering detail and does not quantise timing to the block size

  - `RenderState::render_block` replaces `ensure_capacity` and asserts the block fits. What the callback does is now in `fill_output`, so the oversized-buffer path is testable without an audio device: three tests cover it -- the buffers do not grow, a split callback renders sample-identical audio to a single pass, and a command due in a later block sounds on its own frame

- **Loop points from a `samples.json` are clamped to the audio that is actually there.** `load_directory` applied the metadata's loop points as written, so a hand-edited or stale file could set them past the end of the sample -- while the same sample set loaded from a `.rtrk` had its points clamped, giving the same audio two behaviours depending on which path loaded it. Points are now clamped to the frame count, and a loop whose clamped range has nothing in it is left disabled rather than enabled onto a single frame, which is a buzz rather than a loop. A zero end still means "to the end of the audio", so the ordinary whole-file loop is unaffected (`sample/mod.rs`)

- **The recent-files list is written atomically.** `save_recent_files` truncated the file and wrote in place, so a crash or a full disk part-way through replaced a complete list with an empty or half-written one. It now goes through the same `write_atomic` as saving a song (`config.rs`, `fs.rs`)

  - `write_atomic` moved out of `tracker/song.rs` into a new crate-internal `fs` module, since it now has more than one caller. `save_recent_files` also documents what it stores and where, which was previously only discoverable by reading it

- **Commands due in the same segment are applied in the order they were stamped for, not the order they arrived.** The audio thread held its pending commands in an unordered list and scanned it at every segment boundary, applying whatever was due in arrival order. A note-off stamped for an earlier frame than a note-on that had already been queued was therefore applied *after* it, silencing a note that should have sounded. The list is now kept ordered by frame, so a segment applies what is genuinely due first; commands sharing a frame keep their arrival order, since a note-off and the note-on replacing it are not interchangeable (`audio/mod.rs`)

  - The list also stopped being scanned. Taking the next due command and the next segment boundary from the front of an ordered `VecDeque` is O(1) where both were O(n), and a callback has as many segments as it has commands -- 256 of them meant a quarter of a million comparisons in the worst case. `Vec::remove` shifting the tail on every applied command is gone with it

  - New: `schedule()`, which keeps the ordering; the pending list is a `VecDeque` bounded by `COMMAND_QUEUE_CAPACITY` rather than a `Vec` trusting its own `capacity()`

- **A song that references a sample outside its own directory now loads that sample.** `.rtrk` files record a sample as a path relative to the song, falling back to an absolute path when the sample lives elsewhere -- a shared library, say -- but `resolve_relative` rewrote any absolute path as `<song_dir>/<file_name>`, discarding the directory it named. The reference either failed to resolve or, worse, resolved to a same-named file sitting next to the song. Absolute references now resolve as written, which is what the save side has always produced (`types.rs`)

  - Relative references are held to the song directory more strictly than before. A `..` component used to be filtered out, which turned `../../etc/passwd` into `<song_dir>/etc/passwd` -- a path the song never named and one that can exist. `..`, a root, and a Windows prefix are now rejected, as are references that name no file at all

  - `resolve_relative` returns `Result<PathBuf>`; a rejected path is reported through `LoadReport.missing_samples` like a file that could not be read, so it is visible in both frontends rather than resolving to something else in silence (`core.rs`)

- **Saving a song no longer writes through a symlink planted at its temp path.** The temp file was named from the process id, so anyone able to write to the song directory could pre-create that path pointing somewhere else, and `File::create` would follow it: the song text landed on whatever the link named. The temp file is now created with `create_new` (`O_CREAT|O_EXCL`), which refuses an existing path, symlink included, and carries an unpredictable name so a squatted one cannot reliably cost even a single save. `Song::save` shares the same helper as `SongFile::save` rather than its own unflushed `fs::write` + rename, and the parent directory is fsynced after the rename so the directory entry itself is durable (`tracker/song.rs`)

  - The same rewrite flushes the temp file to disk before the rename, so a crash cannot leave the directory entry pointing at content that was never written, and removes the temp file on every failure path instead of leaking it

- **Slicing no longer overwrites instruments without asking, and can be undone.** Slices land in consecutive slots from their target -- which is what makes a sliced break playable by walking instrument numbers up a pattern -- so the operation is destructive, and nothing recorded it. Subdividing slice 3 of 8 quietly ate slice 4; worse, the GUI re-applied on every change to the slice controls, so a count dragged from 2 to 32 was around thirty destructive writes rather than one. Three changes (`core.rs`, `error.rs`, `sample/mod.rs`, both frontends):

  - `TrackerCore::slice_sample` takes a `SliceOverwrite`. With `Refuse` it stops before writing anything if the target slots hold instruments this slicing did not produce -- a sample from another file, a synth patch, a name somebody typed -- and reports `Error::SlotsOccupied`. Replacing its own earlier slices is still silent, since that is the operation working

  - The GUI applies on drag release rather than mid-drag, so one gesture is one slice. The preview still follows the drag live

  - Slicing is undoable in both frontends. The TUI's undo stack carries an optional sample snapshot beside the song; the GUI's history became an `Edit` enum of cell edits or bank edits. Snapshots are cheap -- slots are `Arc<Sample>`, so no audio is copied -- and a slice that was refused leaves no undo step

  - Confirming an overwrite: a second Enter in the TUI (with the first reporting what is in the way), a "Slice anyway" button in the GUI

- **A note on a tracker channel now takes that channel over rather than layering on top of what was already sounding there.** The sample route was the only one that let notes accumulate on a channel: a pattern can say only "stop this channel" (`Note::Off` emits `TrackerEvent::NoteOff { channel }`; there is no per-note off), per-channel effect state holds a single `porta_target`/`vibrato_phase`/`pitch_offset` that `set_channel_pitch_offset` applies to every voice on the channel, the SoundFont route already cut the channel on every note-on, and live MIDI is monophonic one layer up in `preview_note`. Consecutive slices of a break therefore piled up instead of chopping. Notes from a pattern row now cut the channel, fading the outgoing voice over the de-click ramp rather than dropping it; previews and live MIDI still stack. **This changes how existing songs that rely on notes overlapping on one channel play** (`sample/playback.rs`, `audio/mod.rs`, `core.rs`, `sample/export.rs`)

  - New: `NewNoteAction::{Cut, Continue}`, taken by `SamplePlaybackEngine::note_on` and carried on `AudioCommand::SampleNoteOn`

- **Reloading a sliced song decoded the source file once per slice and gave every slot its own copy of the audio.** Slices are stored as one path repeated with different spans, and the load path called `SampleBank::load` for each entry -- so the shared buffer that slicing exists to preserve was rebuilt N times on the way back in, undoing in-memory work the format itself does correctly. An eight-way slice of the bundled amen break returned as eight decodes and eight copies. Each distinct path is now decoded once and its buffer shared across every slot referencing it (`core.rs`)

- A looping sample pitched up far enough to cover its whole loop in one frame walked out of the loop and never came back, falling silent when it ran off the end of the buffer. The wrap subtracted the loop length once rather than taking the position modulo it; measured with an eight-frame loop at rate 16, the voice reached frame 1648 against a `loop_end` of 108 (`sample/playback.rs`)

- Enabling the loop on a slice replayed the whole source file. A slice is a span of a shared buffer, but `effective_loop_start` clamped only against the loop end, so the default `loop_start` of 0 meant the start of the file rather than the start of the slice. Loop points are now clamped into the played span at both ends (`sample/mod.rs`)

- Sample voices no longer click when they stop. A slice ends at an arbitrary frame, so dropping the voice on reaching it left a step in the output -- a full-scale one for a loud slice -- and voice stealing did the same by removing a sounding voice outright. Both now fade over `SAMPLE_DECLICK_SECS` (5 ms): the tail fade stays inside the slice's own span so it never reads a neighbouring slice's audio, and a stolen voice is put into a fast release instead of being removed. A voice already below `SAMPLE_INAUDIBLE_LEVEL` is still dropped, there being nothing to fade (`sample/playback.rs`, `constants.rs`)

- `detect_transients_range` panicked when given a range past the end of the buffer instead of clamping to it, and returned `vec![0]` rather than the requested start for an empty range (`sample/mod.rs`)

- A song whose source audio has been replaced with something shorter no longer loads as silently silent slots; spans and loop points are clamped on load to the audio actually present (`core.rs`)

- A sample voice on a channel with no output buffer was folded onto the last channel, running it through effects meant for other material; it is now dropped (`sample/playback.rs`)

- **Note entry on a sample track previews the sample instead of the built-in synth.** Entering or editing a note resolved its instrument only from the track default (and only for Synth- and Sample-typed tracks) or from whatever the cell already contained, so typing on an empty row of a sliced-sample track resolved to nothing and fell through to the synth -- while playback of the same pattern correctly played the slices. `examples/sliced-amen.rtrk` showed this clearly: its slices are separate instruments named per cell, and because the song predates persisted channel state it loads as a Midi-typed track with no default instrument. Instrument resolution is now shared by every entry path, adding the tracker convention that the instrument column is sticky: a note inherits the nearest instrument above it in the same channel. The resolved instrument is both previewed and written to the cell, so what you hear while editing is what plays back (`core.rs`, `rtrack-tui/src/app/input.rs`, `playback.rs`, `rtrack-gui/src/input.rs`)

  - MIDI step and punch-in recording previewed with no instrument at all, always through the synth; they now use the same resolution

  - New: `TrackerCore::resolve_edit_instrument()` and `preview_note_for_cell()`

- One-shot sample previews are no longer cut off after 250 ms. A sliced amen break runs to roughly 340 ms, so the preview was truncated; samples that end by themselves are now left to ring, while sustaining sources (synth, external MIDI, looping samples) are still stopped on the timeout. `TrackerCore::preview_note` is now a `PreviewNote` struct rather than a tuple (`core.rs`, `constants.rs`)

- **Saving a song no longer destroys pattern reuse.** `save()` rebuilt the pattern list from the derived phrase model, emitting one pattern per order position: a song whose order was `[0, 0, 0]` became three separate patterns after saving, and edits to a shared pattern stopped applying everywhere. The rebuild is gone; saving now serializes the model as it stands (`core.rs`, `tracker/song.rs`)

- **Per-channel configuration is now persisted.** Channel name, type, volume, pan, MIDI channel, default instrument, per-channel effects, send bus settings and MIDI-learn CC mappings were never written to `.rtrk` files and were silently reset to defaults on load (`types.rs`, `tracker/song.rs`, `core.rs`)

- Songs containing an instrument with no MIDI program could not be loaded back: `InstrumentDef::midi_program` and `sample_index` had `skip_serializing_if` without a matching `default`, so rtrack wrote files it could not read. `examples/four-on-the-floor.rtrk` was among the affected files (`tracker/song.rs`)

- Note values spelled `C#`/`F#` by older versions are accepted on load again via serde aliases; `examples/four-on-the-floor.rtrk` had become unloadable (`tracker/pattern.rs`)

- A panic in the TUI no longer leaves the terminal in raw mode on the alternate screen with its backtrace written where nobody can see it; a panic hook restores the terminal first (`rtrack-tui/src/main.rs`)

- Malformed or hand-edited song files are repaired on load instead of panicking the editor on the next redraw. `Song::repair()` drops order entries pointing at missing patterns, conforms ragged pattern data to its declared geometry, replaces zero channel/row/speed/bpm values, and drops out-of-range tempo points, reporting what it changed (`tracker/song.rs`, `core.rs`)

- Render paths no longer index with `[]`. `Song::pattern_at()`/`pattern_at_mut()` are used throughout the TUI pattern editor and matrix and the GUI grid, transport, sidebar, matrix and dialogs (`tracker/song.rs`, both frontends)

- GUI note entry and note-off panicked when the edit cursor pointed at an out-of-range order position (`rtrack-gui/src/input.rs`)

- Swing applied the *next* row's timing factor to the current row. `TrackerEngine.row`/`order` are a write pointer that moves past a row as soon as its notes are emitted; timing and the UI playback cursor now use the new `sounding_row`/`sounding_order`. **This changes how swung songs play** (`engine/mod.rs`)

- CLAUDE.md stated Rust 1.70+; the workspace requires 1.87

### Added

- Regression coverage for the save/load paths reworked above: a song whose sample lives outside its own directory round-trips through `TrackerCore` (with a check that the recorded path really is absolute, so the test breaks if the save side changes), and a `.rtrk` naming a sample by walking up out of the song directory is reported rather than resolved -- that one plants a real file at the path the old `..`-stripping would have landed on, so it fails if the behaviour returns instead of merely finding nothing (`tests/persistence.rs`)

- **The audio path counts what it drops.** Three things happen silently under load, each of them the right call on a deadline and the wrong thing to leave invisible: a command the UI thread cannot queue because the ring buffer is full is dropped and never sounds, a command applied ahead of its frame to make room in the audio thread's pending list sounds early, and a callback larger than the render buffers is split into blocks. All three are now counted (relaxed `AtomicU64`s, which the audio thread only increments) and readable through `AudioEngine::stats()` and `TrackerCore::audio_stats()`, which return an `AudioStats`. Nothing about the handling changed -- this measures it, so that a redesign of the queueing has a number to argue with rather than a hunch (`audio/mod.rs`, `core.rs`)

  - `:audio` (alias `:astat`) in the TUI reports the counts; the GUI transport bar shows a red count beside the audio indicator when anything has been dropped or rescheduled, with the breakdown on hover, and stays out of the way otherwise

  - New: `rtrack_core::audio::AudioStats`, `AudioStats::all_clear()`, `AudioEngine::stats()`, `TrackerCore::audio_stats()`

- **Slicing can divide one slice instead of the whole sample.** Both frontends gained a Divide control selecting the `SliceRange` a slice action applies: *whole sample* (the default, and what slicing did before) or *this slice*, which subdivides the slot being viewed and writes the pieces into the slots that follow it. The TUI adds a `Divide` row to the sample editor between Sensitivity and the two slice actions; the GUI adds a pair of buttons to the slicing controls, and targets the viewed slot rather than the start of the slice set when subdividing (`rtrack-tui/src/app/mod.rs`, `app/input.rs`, `tui/sample_editor.rs`, `rtrack-gui/src/visualization.rs`, `instrument_editor.rs`, `app.rs`)

  - Both frontends' slice previews now follow the selected range, so the markers cannot promise boundaries the action will not produce. The TUI's transient preview was previously drawn over the slot's span while the action divided the whole buffer

  - Subdividing keeps the parent in the name -- the halves of `amen_S07` are `amen_S07_S00` and `amen_S07_S01` -- so they neither collide with the `amen_S00` still sitting in another slot nor lose track of where they came from. Re-deriving from the whole sample still discards the old numbering, which described a division being replaced

- **Sample-accurate note scheduling.** The sequencer runs off the audio device's frame clock rather than the UI thread's frame rate. Audio commands carry the frame they should sound at, and the callback renders each buffer in segments split at those frames. Previously note timing quantised to whichever frontend's loop happened to be running -- roughly 16.7 ms in the GUI against a 20.8 ms tick. Wall-clock timing is retained for headless and MIDI-only runs, where there is no frame clock to schedule against (`audio/mod.rs`, `core.rs`, `constants.rs`)

  - `TrackerCore::playback_position()` reports the position currently audible rather than the position the sequencer has run ahead to; both frontends follow it

  - `AudioEngine::frame_clock()`, `note_on_at()`, `note_on_with_params_at()`, `note_off_all_channel_at()`, `sample_note_on_at()`, `sample_note_off_channel_at()`

- Slicing left the first slot's instrument named after the whole sample, so a sliced break showed up as `amen` sitting alongside `amen_S01`..`amen_S07`. Slicing now names every slot it writes into, since it replaces the audio there (`core.rs`)

- **Slicing a sample no longer loses the slices when you save.** `.rtrk` files store a sample as a source path plus a frame span, not as audio, but `slice_equal` and `slice_at_points` copied the frames into detached samples with `trim_start`/`trim_end` left at zero. Saving therefore recorded no boundaries and reloading gave every slot the whole source file, so a sliced kit silently collapsed into N copies of the same break. Slices are now spans of a shared buffer -- `Sample::data` became `Arc<[[f32; 2]]>` -- which is both the representation the file format already expects and the one reloaded slices have always had (`sample/mod.rs`)

  - Total memory is unchanged for a normal slice-up (the slices previously partitioned the source between them; now they share one copy of it), and re-slicing no longer duplicates audio at all

  - New: `Sample::played_len()` and `played_duration()`, the trimmed extent, as distinct from `len()`/`duration()` which describe the whole buffer

- `test_generate_sliced_amen` silently skipped instead of running. It looked for its fixture under `CARGO_MANIFEST_DIR`, which is the crate directory rather than the workspace root, so `examples/data/amen.wav` was never found and the test returned early while still reporting success -- it had never asserted anything. It now resolves the workspace root, fails loudly if the committed fixture is missing, writes its output to a temp file rather than over `examples/sliced-amen.rtrk`, and additionally checks that the slices reference contiguous, non-empty spans of the source. Renamed to `test_sliced_sample_song_round_trips`, since it tests a round trip rather than generating anything (`rtrack-tui/tests/integration.rs`)

- `.gitignore` covers `*.autosave`, the files the editor writes beside a song while it runs

- `Ctrl+O` opens the song file browser, matching `Ctrl+S` for save. The commands `:open`, `:recent` and `:load` were previously the only route and were missing from the in-app help overlay (`F1`), so there was no discoverable way to open a file from inside the TUI; all four are now listed there (`rtrack-tui/src/app/input.rs`, `app/mod.rs`, `tui/mod.rs`, `rtrack-tui/README.md`, `README.md`)

- `cargo xtask regen-examples` rebuilds the generated example songs, and `--check` verifies the committed ones are current without writing (wired into `make ci` and the CI workflow). Regeneration goes through the app's own `slice_sample`, so it doubles as a check that slicing produces something that survives being saved. Replaces the regeneration that used to happen as a side effect of `cargo test` (`xtask/`, `.cargo/config.toml`, `Makefile`)

- `SongFile::to_json()`, so a caller can compare against a file without writing one

- CI (`.github/workflows/ci.yml`): formatting, clippy and tests on Linux and macOS, plus an MSRV build at the declared `rust-version`. `make fmt-check` (non-mutating) and `make ci` added; `make lint` still reformats in place, which is why it could not gate

- `rtrack_core::error::Error` and `Result`, replacing `Result<String, String>` across `TrackerCore`

- `rtrack_core::core::LoadReport`, returned by `load_file` and `import_midi_file`, carrying repairs, missing samples and a newer-version flag as data

- `rtrack_core::keymap`: the two-row piano key layout, previously duplicated verbatim in both frontends

- `Cell::transpose_note()`, replacing a near-identical `transpose_cell_note` in each frontend

- `.rtrk` files carry a `version` field (`FORMAT_VERSION`). Files predating it read as version 0; a file claiming a newer version loads but is reported as such

- `Song::repair()`, `Song::pattern_at()`, `Song::pattern_at_mut()`, `Song::rows_at()`, `Song::order_len()`, `Song::clamp_order_position()`, `Song::add_order_entry()`, `Song::clone_order_entry()`, `Song::remove_order_entry()`, `SongFile::from_song()`

- `AudioEngine::device_description()` and `take_stream_error()`; `config::load_config_verbose()`

- `TrackerCoreBuilder`: builder API for `TrackerCore` with `.headless()` (skips MIDI port and Link session creation), `.song_size(ch, rows)`, and `.midi()` / `.midi_input()` / `.link()` injection for tests and offline use (`core.rs`)

- Test coverage grew from 377 to 520. `rtrack-gui` went from zero tests to 27, via a `RtrackApp::with_core` constructor that needs no window or device; `rtrack-core/tests/persistence.rs` covers save/load round trips, format compatibility and load robustness; new unit tests cover the scheduler, the reclaim queue, the fundsp voice pool and the keymap; `rtrack-core/tests/slicing.rs` covers slice spans surviving a save and reload, buffer sharing across a reload, span clamping against a changed source file, and both slice ranges -- that `Source` re-derives from the whole sample and is idempotent, and that `Span` nests -- with each frontend covering the same two behaviours through its own slice action, and the sample engine's loop wrapping, de-click ramps and channel behaviour are covered in `sample/playback.rs`

### Changed

- **Slicing names what it divides, and the GUI no longer has its own slicer.** The GUI cut its own boundaries over the whole buffer while the core subdivided the sample's span, so the same gesture gave different results in the two frontends. Making the GUI defer to the core is not on its own the fix: the core's span semantics carve up the previous first slice when a slice-count control re-applies at a new count -- dragging 4 to 8 on the bundled amen break left eight slices covering 25% of it, and every further change quartered what was left. `TrackerCore::slice_sample` now takes a `SliceRange`: `Source` divides the whole sample, so re-applying at a different count replaces the previous slicing, and `Span` divides the slot's own span so subdividing a slice nests inside it. Both frontends' slice actions pass `Source`; the GUI's parallel implementation is gone (`sample/mod.rs`, `core.rs`, `rtrack-gui/src/instrument_editor.rs`, `rtrack-tui/src/app/mod.rs`, `xtask/`)

  - This also fixes the same trap in the TUI, where slicing a second time at a different count subdivided the first slice

  - New: `SliceRange`, `Sample::slice_bounds()`. `slice_equal()` and `slice_at_points()` take a range

  - `strip_slice_suffix` moved into `rtrack_core::sample` and is applied when naming slices, so subdividing gives `amen_S01` rather than `amen_S01_S00` in either frontend

- **Transient detection rebuilt.** It ran on the linear RMS envelope with a threshold scaled to the loudest rise in the whole sample, so a single loud hit suppressed everything after it and the detector reliably found only the loudest part of a break. Detection now runs on the log-energy envelope compared against a local average, keeps only local peaks so one onset does not fire on every window of its attack, and backtracks each onset to the quietest nearby frame so a slice starts in the dip before the hit rather than partway up its attack. On the bundled amen break at the default sensitivity this goes from 14 onsets with a hole between 1.72 s and 2.06 s to 19 on a regular 0.172 s grid; a pair of hits 30 dB apart, of which the old detector found neither, now both register. **Slice points already saved in a file are unaffected, but re-running transient slicing gives different boundaries** (`sample/mod.rs`)

- The audio thread's `SampleNoteOn` handler was a verbatim copy of `SamplePlaybackEngine::note_on` -- some forty lines of rate calculation and voice allocation duplicated from the method the offline renderer calls -- so any fix to voice handling had to be made twice or the two would drift. It now calls the method. The two per-voice render loops in `render` and `render_per_channel` likewise collapse into a single `render_voice` (`audio/mod.rs`, `sample/playback.rs`)

- **Removed the Song > Chain > Phrase layer** added earlier in this cycle. `patterns` + `order` is again the single source of truth. The chain model was never reachable from either frontend, was rebuilt from patterns on every edit, doubled the size of saved files, and was the direct cause of the pattern-reuse bug above. Chain transpose goes with it -- every rebuild reset it to zero, so nothing usable is lost. Files containing the old `phrases`/`chains`/`arrangement` blocks still load; the fields are ignored (`tracker/pattern.rs`, `tracker/song.rs`, `engine/mod.rs`, `core.rs`)

  - Removed: `Phrase`, `Chain`, `ChainEntry`, `build_virtual_pattern()`, `chain_transpose_at()`, `set_chain_transpose()`, the `add_/clone_/remove_arrangement_row()` family, `mark_phrases_dirty()`, `sync_phrases_if_dirty()`, `rebuild_phrases_from_patterns()`, `rebuild_patterns_from_phrases()`

  - `Note::transposed()` now refuses a transpose that would leave the MIDI range instead of clamping to it; clamping collapsed the extremes of a transposed selection onto a single pitch

- The audio callback no longer allocates or frees. The `FundspPad` DSP graph is drawn from a pre-built pool and retuned through `Shared` values rather than constructed per note; a reclaim queue returns finished values -- a replaced `SampleBank`, boxed parameter structs -- to the UI thread to be dropped. Per-channel sample rendering takes buffers and a range directly, removing a per-callback allocation and a pointer-aliasing `unsafe` block (`audio/mod.rs`, `audio/synth.rs`, `sample/playback.rs`)

- Empty cells serialize as `{}` instead of five explicit nulls. Re-saving the bundled examples measured 12% to 70% smaller, the sparser the pattern the larger the saving (`tracker/pattern.rs`)

- `rtrack-core` no longer writes to stdout or stderr, and no longer formats messages for users. Success values are data (`PathBuf`, counts, `LoadReport`) and diagnostics are returned rather than printed; each frontend does its own wording. `toggle_solo` returns the soloed channel, `toggle_channel_mute` the new muted state, `toggle_midi_clock` a bool (`core.rs`, `config.rs`, `audio/mod.rs`, both frontends)

- GUI undo/redo application was duplicated between the Edit menu and the keyboard handler; both now call `apply_undo`/`apply_redo`, which skip history entries naming a pattern that no longer exists rather than indexing into it (`rtrack-gui/src/input.rs`, `menu.rs`)

- `SampleBank::load` refuses files larger than `MAX_SAMPLE_FILE_BYTES` (512 MB), so a mistyped path cannot become a multi-gigabyte allocation (`sample/mod.rs`, `constants.rs`)

- Cleared all 19 clippy warnings, including 16 `float_literal_f32_fallback` in `rtrack-gui` that were scheduled to become hard errors in a future rustc. `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` both pass

- `SampleBank` slots are now `Option<Arc<Sample>>` instead of `Option<Sample>`, making bank clones O(256 refcount bumps) instead of O(total audio frames). Mutations use `Arc::make_mut` for copy-on-write semantics (`sample/mod.rs`, `core.rs`, `app/input.rs`, `instrument_editor.rs`)

- `SampleBank::load_directory` now sorts directory entries by filename before loading, ensuring deterministic slot assignment across platforms (`sample/mod.rs`)

- Export tests (`test_render_empty_song`, etc.) no longer flake due to temp-dir races; switched from `std::env::temp_dir()` to `tempfile::tempdir()` for isolated per-test directories (`sample/export.rs`)

- GUI frontend now reads `sf2` and `sample_dir` from `~/.config/rtrack/config.toml` at startup and on File > New, matching TUI behavior (`app.rs`, `menu.rs`)

### Fixed

- Loading a new song no longer keeps stale sample slots from the previous session; the sample bank is now cleared before loading referenced samples (`core.rs`)

- Fractional tempo automation values (e.g. 127.5 BPM from `tempo_map`) are no longer rounded to integers during playback; `TrackerEngine.bpm` and `TrackerEvent::TempoChanged` now use `f64` precision (`engine/mod.rs`)

- MIDI export now includes tempo changes from Fxx effects and tempo automation as `0xFF 0x51` meta-events on track 0, instead of writing only the initial song BPM (`midi_file.rs`)

- MIDI import now populates `Song.tempo_map` from tempo meta-events encountered after tick 0, preserving multi-tempo MIDI files instead of reducing them to a single BPM (`midi_file.rs`)

### Added (GUI Frontend - rtrack-gui)

- Built egui/eframe GUI frontend as alternative to TUI, sharing TrackerCore

  - Menu bar: File (New, Open, Save/Ctrl+S, Save As, Recent Files, Quit) and Edit (Undo, Redo, Copy, Cut, Paste) with native file dialogs via rfd

  - Pattern grid: custom Painter-based monospace text rendering with per-cell coloring, beat/bar highlighting, cursor tracking

  - Mouse interaction: click-to-position cursor in grid (row, channel, sub-column hit testing), scroll wheel navigation

  - Drag-to-select: click and drag across the pattern grid to create block selections (rows x channels)

  - Horizontal channel scrolling: grid auto-scrolls to keep cursor visible when channels exceed available width

  - Drag-and-drop: drop WAV/AIFF files onto the window to load samples (targets selected instrument slot when editor is open, otherwise first empty slot); drop .rtrk files to open projects

  - Real-time audio visualization: spectrum analyzer (FFT) and sample waveform viewer with voice position playheads

  - Sample slicing: equal-segment and transient-detection slicing with live preview in the visualization panel, auto-applied on parameter change

  - Instrument editor: sidebar list with synth parameter editor (patch selector, ADSR, filter, oscillator, FM), sample editor (load, trim, loop, base note, waveform preview), and MIDI program editor

  - Order list sidebar: clickable order entries with active highlight, append button, channel list with mute/solo toggles

  - Interactive transport: DragValue widgets for BPM/Speed/Octave/Edit Step, styled Play/Stop button, Follow mode checkbox, pattern info display, elapsed time (MM:SS), recording indicator

  - Undo/redo: dual-stack edit history (100 levels) tracking cell edits across note entry, hex entry, clear, and note-off

  - Clipboard: cut/copy/paste single cells and blocks (Ctrl+X/C/V)

  - Song settings dialog: editable title, BPM, speed, beat/bar highlights, swing; read-only channel/pattern/order info

  - Help dialog (F1): keyboard shortcut quick-reference overlay

  - Track config dialog: channel name, type, MIDI channel, instrument, volume, pan, per-channel effects with MIDI learn

  - MIDI ports dialog: output/input port selection, virtual port creation, clock mode

  - Pattern matrix: full-screen order list with pattern visualization

  - Theme support: Dark, Light, Monokai (F8 to cycle)

  - Full keyboard input: piano mapping (z-m/q-u), hex digit entry, modal Normal/Insert modes

  - Dependencies: eframe 0.31, egui 0.31, rfd 0.15

### Changed (Workspace Restructuring)

- Restructured from a single crate into a Cargo workspace with three crates:

  - `rtrack-core/`: headless library containing engine, audio, MIDI, samples, data model, and all non-UI logic

  - `rtrack-tui/`: TUI frontend binary (`rtrack`) + library wrapping `TrackerCore`

  - `rtrack-gui/`: GUI frontend (egui/eframe)

- Extracted `TrackerCore` into `rtrack-core/src/core.rs` as the main headless API for frontends

- Extracted shared types into `rtrack-core/src/types.rs`: `ChannelConfig`, `ChannelType`, `Instrument`, `ClockMode`, `PlaybackTiming`, `LearnableParam`, `MidiCcMapping`, utility functions

- Pushed recording logic (`record_note_at`, `record_note_off_at`, `handle_midi_cc`) from TUI's `handle_midi_input` into `TrackerCore`, so alternative frontends don't need to reimplement it

- Removed ~20 trivial delegation methods from `App` that just forwarded to `self.core.xxx()`; callers now use `app.core.xxx()` directly

- Methods that add TUI-specific logic (status_message, cursor updates) remain on `App`

- Makefile updated for workspace: `cargo build --workspace`, `cargo run -p rtrack-tui`, `cargo test --workspace`

### Fixed (Clippy Cleanup)

- Resolved all clippy warnings across the workspace (previously ~35 warnings):

  - Added `Default` implementations for `TrackerCore`, `MidiEngine`, `MidiInputEngine`, `SampleBank`, `PlaybackTiming`, `Instrument`, `FilterType`

  - Added `Sample::is_empty()` method (required by `len_without_is_empty` lint)

  - Replaced `map_or(false, ...)` with `is_some_and()` and `map_or(true, ...)` with `is_none_or()`

  - Replaced manual `div_ceil` with `usize::div_ceil()`

  - Replaced `% 2 == 0` with `.is_multiple_of(2)`

  - Removed unnecessary type casts, identity maps, and redundant `ref` patterns

  - Fixed operator precedence in fundsp DSP expressions

  - Merged identical if-else branches in pattern editor and pattern matrix

  - Used iterator patterns instead of index-based loop variables in tests

  - Replaced `.get(0)` with `.first()`

## [0.1.1] - 2026-03-08

### Added (Recent Files)

- Recent files list (`:recent` command): quickly re-open the last 3 songs

  - Persisted to `~/.config/rtrack/recent.json` (or `$XDG_CONFIG_HOME`)

  - Updated automatically on save and load

  - Popup shows filename + parent directory, navigate with Up/Down, Enter to open

  - Deduplicates by canonical path, limits to 3 entries

- 6 new tests: push ordering, deduplication, truncation, command/popup/navigation

- Test count: 358 (346 unit + 12 integration)

### Added (MIDI Learn & Aftertouch)

- MIDI learn: map any CC controller to a channel effects parameter

  - In Track Config, press `L` on a continuous effects parameter (cutoff, resonance, drive, etc.) to arm learn mode

  - Move a CC knob/fader on your MIDI controller to bind it

  - Press `U` to remove a mapping

  - CC labels (e.g. `CC1`) shown in yellow next to mapped parameters

  - One CC can control multiple parameters; same parameter on different channels can use different CCs

  - Mapped CCs modulate parameters in real-time; unmapped CCs pass through as MIDI thru

- MIDI aftertouch support: channel pressure (mono) and polyphonic key pressure

  - Both aftertouch types modulate filter cutoff on the cursor channel when filter is enabled

  - Exponential mapping: pressure 0 = 20 Hz, pressure 127 = 20 kHz

  - Ignored when filter is disabled (no-op, no crash)

- Sample selector in track config: Left/Right cycles through loaded sample bank slots with audition preview

  - Shows slot number, name, and duration (e.g. `02 kick (1.2s)`)

  - Falls back to file browser when no samples are loaded

  - Preview plays C at current octave on each selection change

- 16 new tests: MIDI learn bind/apply/replace/unlearn, CC range mapping, multi-param same CC, aftertouch modulation (channel/poly/disabled), sample selector cycling, sample bank loaded_slots

- Test count: 352 (340 unit + 12 integration)

### Added (MIDI Recording)

- Punch-in recording (`Ctrl+R` toggle): record incoming MIDI notes directly into the pattern during playback

  - When armed (playing + recording + Insert mode), NoteOn writes to the pattern at the engine's current playback position with velocity in the volume column

  - NoteOff during punch-in writes note-off at the current playback position

  - Instrument auto-fill from track default for Synth and Sample channel types (both punch-in and step recording)

  - Does not advance cursor (engine manages position); does not record NoteOff in step mode (key release timing is meaningless during step entry)

  - Record indicator in header bar: filled circle, bold red when armed, dim when off

  - 8 new tests: recording toggle, punch-in at engine position, no-record without flag, NoteOff punch-in, NoteOff not recorded in step mode, instrument auto-fill (punch-in + step), dirty flag

- Header transport indicators: play triangle, stop square, and record circle shown in the top bar

- Link indicator redesigned: shows `Link:N` in bold yellow when active (peers > 0), dim when enabled but alone; no longer uses reversed/red background

### Fixed

- Fixed sample track note preview using synth instead of sample engine during insert mode. Loading a sample via the file browser now auto-sets the channel's `default_instrument`, so `try_enter_note()` routes preview through the sample engine instead of falling through to the default synth.

- Fixed `sample_dir` config option having no effect: `load_sample_directory()` ran before `load_file()` in `setup_app()`, so loading a song file wiped the samples. Reordered so song loads first, then samples overlay on top.

### Changed (Testing & Tooling)

- Replaced wall-clock sleep loop in `test_playback_advances_position` with deterministic `engine.process_tick()` calls; integration suite dropped from ~670ms to ~70ms

- Makefile: added `fmt`, `clippy`, `lint`, `test-unit`, and `test-integration` targets

### Added (Configuration)

- User configuration file at `~/.config/rtrack/config.toml` (XDG-compliant):

  - `sf2` -- default SoundFont file path (overridden by `--sf2` CLI flag)

  - `sample_dir` -- default sample directory (overridden by `--sample-dir` CLI flag)

  - Missing or malformed config files silently fall back to defaults

  - 6 tests covering full/partial/empty/invalid config parsing and unknown field tolerance

### Changed (App State Organization)

- Extracted 3 inner structs from `App` to reduce cognitive load:

  - `PlaybackTiming` (6 fields): last_tick, tick_accumulator, clock_tick_accumulator, playback_elapsed, ext_clock_count, last_link_beat

  - `DialogState` (13 fields): settings, instrument list, sample/synth editor, MIDI port selector, help scroll, file browser

  - `EditHistory` (5 fields): undo/redo stacks, clipboard, block clipboard, block anchor

- Access patterns: `self.timing.*`, `self.dialogs.*`, `self.history.*`

### Changed (Architecture)

- Extracted deterministic `TrackerEngine` (`src/engine/mod.rs`) from duplicated playback logic

  - Single source of truth for tick-based playback: row advancement, order navigation, repeat counts, pattern break/position jump, speed/tempo changes, tempo automation, swing timing, and all continuous effects (arpeggio, portamento, vibrato, volume slide, note delay)

  - Engine emits typed `TrackerEvent`s (NoteOn, NoteOff, PitchBend, VolumeChange, MidiCC, ProgramChange, SpeedChanged, TempoChanged, RowAdvanced, GenerationAdvanced); consumers translate events to their domain

  - `App::engine` field replaces 7 individual playback state fields (`playback_row`, `playback_order`, `playback_generation`, `playback_tick`, `channel_states`, `playback_repeat_count`, `playback_speed`)

  - `app/playback.rs`: rewritten to drive `TrackerEngine` and dispatch events to MIDI/audio

  - `sample/export.rs`: `render_song()` reduced from ~400 lines to ~90 lines by replacing manual row/tick/effect loop with engine iteration; `ExportChannelState` struct deleted

  - `midi_file.rs`: `export_midi()` rewritten to run engine once, collect per-channel MIDI events, and write as format-1 tracks; `ExportMidiChannelState` struct deleted

  - Bug fixes and new effects now propagate automatically to live playback, WAV/FLAC export, and MIDI export

  - 17 engine unit tests covering tick advancement, note on/off, all effects, order repeats, generation wrap, muted channels, and swing timing

### Added (Offline Render)

- `--render` CLI flag with `-o`/`--output` for offline rendering to WAV or FLAC:

  - `rtrack --render song.rtrk -o out.wav` renders to WAV

  - `rtrack --render song.rtrk -o out.flac` renders to FLAC

  - Reuses the existing `sample::export` offline render pipeline (synth + samples + per-channel effects + send buses)

  - No real-time sleeping, no audio device required -- purely computational

  - Format detected from output file extension; unsupported extensions produce a clear error

- Extracted `App::export_instruments()` and `App::export_sample_rate()` helpers, deduplicating instrument-gathering code across WAV/FLAC/render export paths

### Changed (Playback)

- Space now starts playback from the current order position and cursor row instead of always restarting from order 0

- Ctrl+Space starts playback from the beginning (order 0, row 0) for when you want to hear the full song

- 3 new tests: play from edit order, play from start, Ctrl+Space keybinding

- Test count increased from 301 to 336 (324 unit + 12 integration)

### Added (Code Quality)

- `src/constants.rs`: centralized module for shared constants (MIDI protocol values, music theory, effect commands, tracker limits), eliminating magic numbers across the codebase

- `FileBrowserState` struct: extracted 6 file browser fields from App into a self-contained struct with `new()`, `refresh()`, `open()` methods

- `ChannelConfig` struct: consolidated 8 parallel channel Vecs (`muted_channels`, `channel_names`, `channel_types`, `channel_instruments`, `channel_volumes`, `channel_pans`, `channel_effects_params`, `midi_channel_map`) into `Vec<ChannelConfig>`

### Added (Timing, Groove & Auto-save)

- Auto-save: periodically saves to `.{filename}.autosave` every 60 seconds when the song has unsaved changes

  - Autosave file is cleaned up on manual save or quit

  - Uses the same atomic write strategy (temp file + rename) as manual save

- Row highlight configurability: `highlight_beat` and `highlight_bar` fields on Song (defaults 4 and 16)

  - Configurable via Song Settings dialog (F6): Beat Highlight (1-64) and Bar Highlight (1-256)

  - Pattern editor uses song values instead of hardcoded 4/16

  - Backwards-compatible via `#[serde(default)]`

- Tempo automation: `tempo_map` field on Song stores `Vec<TempoPoint>` (order, row, bpm)

  - Tempo changes checked during `advance_playback()` and applied to live BPM

  - Offline export (WAV/FLAC) also respects tempo automation points

- Swing/groove: `swing` field on Song (0-100, default 50 = no swing)

  - Even rows get `swing/50` of base tick time, odd rows get `(100-swing)/50`

  - Total time of an even+odd row pair is conserved (equals 2x base time)

  - Applied in both live playback and offline export

  - Configurable via Song Settings dialog as percentage

- Configurable pitch bend range per instrument: `pitch_bend_range` field on InstrumentDef (default 2.0 semitones)

  - All pitch bend effects (arpeggio, portamento, tone portamento, vibrato) use per-instrument range

  - `ChannelState.active_instrument` tracks which instrument is playing on each channel

  - `channel_pitch_bend_per_semitone()` helper replaces the old global constant

- Link beat timeline: `LinkEngine::beat_at_time_now()` captures current beat position

  - `tick_playback()` uses beat delta instead of wall-clock delta when Link is enabled

  - More accurate sync with Link peers, avoids drift from accumulating time deltas

- 16 new tests: auto-save (3), highlight (2), swing (4), tempo automation (2), pitch bend range (3), Link beat (1), backwards compat (1)

- Test count increased from 285 to 301 (289 unit + 12 integration)

### Added (Sample Slicing & File Browser)

- Sample slicing in the sample editor (Enter from instrument list):

  - Equal-segment slicing: divides sample into N equal parts (configurable slice count)

  - Transient detection: RMS energy envelope derivative with ~5ms windows, 50ms minimum onset gap, configurable sensitivity (0.0-1.0)

  - Slice results automatically create new instruments and sample refs with correct trim points

  - Three new functions: `slice_equal()`, `detect_transients()`, `slice_at_points()`

- File browser dialog (`:load` / `:open` commands, or Enter on Load field in Track Config):

  - Directory navigation with keyboard (Up/Down/PgUp/PgDn/Home/End/Backspace/Enter/Esc)

  - Extension filtering (`.wav`/`.aiff` for samples, `.rtrk`/`.mid` for songs)

  - Scrollable file list with cursor highlight

  - Reusable `FileBrowserAction` callback pattern (LoadSample, OpenSong)

- Track Config "Load" field for Sample-type channels: press Enter to open file browser for sample loading

- New vim commands: `:load` (sample file browser), `:open` (song file browser)

- New example files:

  - `examples/sliced-amen.rtrk`: 8 equal slices of amen.wav at 170 BPM, speed 3, 32 rows

  - `examples/drumloops.rtrk`: 8 amen.wav slices with loop points enabled at 130 BPM, speed 6, 64 rows

- 22 new tests: 12 sample slicing (equal/transient/edge cases), 9 file browser + slice integration, 1 example generation

- Test count increased from 263 to 285 (273 unit + 12 integration)

### Added (Extended Synth & Track Config)

- 30 built-in synth patches (up from 9), selected via `Exx` program change (0-29):

  - Original 9: Saw, Square, Sine, Triangle, Pulse, FM Bell, Organ, Noise, Fundsp Pad

  - Batch 1 (9): Bass, Pluck, Pad, Lead, Keys, Brass, Strings, Perc, Sub

  - Batch 2 (12): Acid, Chip, Stab, Mallet, Flute, Reese, Wire, Chime, Growl, Whistle, Siren, Dist

- Extended DSP capabilities for built-in synth:

  - Filter type selection: LowPass, HighPass, BandPass (SVF computes all three, now selectable)

  - Sub-oscillator: sine one octave below, mixable 0.0-1.0

  - Configurable FM synthesis: carrier:modulator ratio (0-16) and modulation index (0-10)

  - Variable pulse width (0.05-0.95) for Pulse waveform

- Per-channel audio effects chain: distortion, SVF filter, LFO chorus, stereo delay, Schroeder reverb

  - Each effect independently toggleable per track via Track Config

  - Delay: configurable time (10-2000ms), feedback (0-0.95), wet mix

  - Reverb: Schroeder algorithm (4 comb + 2 allpass filters), configurable size, damping, wet mix

  - Effects hidden for MIDI-type tracks (only apply to Synth/Sample tracks)

- Track Config popup (Enter key on channel header):

  - Channel type (Midi/Synth/Sample), MIDI channel, default instrument (Synth tracks only)

  - All per-channel effects with checkbox-style enable/disable indicators

  - Enter/Esc to close, Left/Right arrows to adjust values

- Tab/Shift+Tab now cycles through all tracks with wrapping (replaces page-based navigation)

- Per-track default instrument for Synth-type tracks, auto-filled on note entry and used as fallback during playback

- Synth editor extended with 5 new parameters: Filter Type, Sub Osc, FM Ratio, FM Index, Pulse Width

- Test count increased from 209 to 234

### Fixed (Track Config)

- Fixed track default instrument not affecting playback: cells without an explicit instrument value now fall back to the track's default instrument during playback (Synth tracks only). Previously, changing the instrument in Track Config only affected newly entered notes.

### Added (Architecture & Audio Improvements)

- Lock-free audio engine: replaced `Arc<Mutex<AudioState>>` with a lock-free SPSC command queue (`rtrb`). UI thread sends commands (note on/off, CC, pitch bend, etc.) via ring buffer; audio callback owns all synth/sample state and drains commands each callback. No mutex held during rendering.

- Shared ADSR envelope: extracted unified `Envelope` type (`src/audio/envelope.rs`) used by both the built-in synth and sample playback engine, eliminating 90+ lines of duplicated envelope code

- Per-channel volume: `channel_volumes` field on App, applied as velocity scaling before note-on during playback; resizes with channel count changes

- Cubic hermite sample interpolation: 4-point Catmull-Rom interpolation replaces linear, reducing aliasing at high pitch ratios

- CC/pitch bend MIDI import: `.mid` import now captures CC events (mapped to `Cxx` effect), program changes (mapped to `Exx` effect), and pitch bend instead of discarding them

- Smarter voice stealing: both synth and sample engines now steal the quietest voice (lowest `envelope_level * velocity`) instead of the oldest when at capacity

- Playback time display: header shows elapsed time as `M:SS` during playback

- Mute/solo indicators: "M" and "S" indicators shown in channel column headers when muted or soloed

- Minimum terminal size check: displays "Terminal too small" message instead of panicking when terminal is under 40x10

- MIDI send error feedback: status bar shows `MIDI:ERR(N)` with consecutive failure count when MIDI output disconnects mid-session

### Changed (App Organization)

- Reorganized App struct fields under clear section comments: Cursor State, Playback State, Editor State, Dialog State

- Test count increased from 203 to 209

### Added (FLAC Export, Sample ADSR)

- FLAC audio export (Ctrl+L): lossless audio export alongside existing WAV export

  - Uses `flacenc` crate (pure Rust FLAC encoder)

  - Same offline render pipeline as WAV export

- ADSR envelope on sample voices: eliminates clicks on note-on and note-off

  - 2ms attack ramp (avoids click on trigger)

  - Full sustain while note is held

  - 50ms exponential release on note-off (smooth fade instead of instant silence)

  - Envelope applied per-voice in the sample playback engine

### Fixed (WAV Export, Path Traversal)

- Fixed WAV export missing sub-tick effects: portamento, vibrato, arpeggio, and volume slide now correctly modify synth pitch and sample playback rate during offline render

  - Added `set_channel_pitch_offset()` and `set_channel_volume()` to BuiltinSynth and SamplePlaybackEngine

  - Synth voices now support a `pitch_offset` field applied in the oscillator

  - Arpeggio cycles pitch, vibrato modulates pitch, portamento slides pitch -- all audible in exported audio

- Fixed path traversal vulnerability in sample loading: `resolve_relative()` now strips `..` components from relative paths and reduces absolute paths to just the filename, preventing malicious .rtrk files from accessing files outside the song directory

- 6 new tests: portamento in export, volume slide in export, path traversal sanitization, FLAC export, sample envelope fade, sample note-off release

- Test count increased from 198 to 203

### Added (Interpolation, Follow Mode, Channel Names)

- Interpolation tool (Ctrl+I): fill volume and effect value ramps across a block selection

  - Linearly interpolates between first and last row values for each channel in the block

  - Volume interpolation: fills when both endpoints have a volume value

  - Effect interpolation: fills when both endpoints have the same effect command

  - Requires an active block selection (Ctrl+B) with at least 2 rows

- Follow mode toggle (Ctrl+F): cursor follows playback position

  - When enabled, cursor_row and edit_order sync to playback position each tick

  - On by default; "FLW" indicator shown in header when active

  - Toggle off to freely navigate while playback continues

- Channel rename (Ctrl+R): name channels with custom labels

  - Opens a text input popup for the current channel (max 10 characters)

  - Channel names display in the column header row, replacing "Not In Vl Fx" labels

  - Unnamed channels continue to show the default column labels

  - Names resize with channel count changes and reset on file load

- 6 new tests covering follow mode toggle, channel rename, interpolation (volume, effect, no-block error)

- Test count increased from 192 to 198

### Added (Block Selection, Transpose, UX)

- Block selection (Ctrl+B): rectangular region select in the pattern grid

  - Toggle anchor at cursor position, then move cursor to define the block

  - Ctrl+C/X/V copies, cuts, or pastes the 2D block (rows x channels)

  - Block is visually highlighted in the pattern editor

  - Separate block clipboard (`Vec<Vec<Cell>>`) independent of row clipboard

  - Paste inserts at cursor position, clipping to pattern bounds

- Note transpose (Shift+Up/Down): transpose notes by semitone

  - Works on the note at the cursor position

  - When a block selection is active, transposes all notes in the block

  - Handles octave wrapping and clamps to valid MIDI range (0-127)

- Quit confirmation and dirty flag:

  - `dirty` flag tracks unsaved changes (set on any edit, cleared on save/load)

  - `[*]` indicator in header bar when song has unsaved modifications

  - Pressing `q` with unsaved changes shows a confirmation dialog: [Y] Quit, [S] Save & Quit, [Any] Cancel

  - Clean songs quit immediately as before

- Pattern column headers: "Not In Vl Fx" labels displayed above the pattern grid for each visible channel

- Atomic save: file writes go to a temp file first (`.rtrack_save_<pid>_<filename>.tmp`), then rename to the target path, preventing corruption on crash

- 11 new tests covering dirty flag, quit confirmation, note transpose, block select/copy/cut/paste, and atomic save

- Test count increased from 181 to 192

### Added (Built-in Synth Rewrite)

- Replaced fundsp Sequencer-based synth with custom subtractive synthesizer

  - PolyBLEP anti-aliased oscillators (saw, square, pulse) for clean waveforms

  - State-variable filter (SVF) with 2x oversampling per voice

  - Per-voice ADSR envelope with exponential release

  - Filter envelope modulation: cutoff tracks envelope depth in octaves

  - Detuned second oscillator for chorus/thickening (per-patch configurable)

  - Manual voice pool (up to 32 voices) with automatic voice stealing

- 9 built-in patches (up from 8), selected via `Exx` program change (0-8):

  - 0: Saw -- PolyBLEP, detuned pair, filtered

  - 1: Square -- PolyBLEP, detuned pair, filtered

  - 2: Sine -- clean, wide-open filter

  - 3: Triangle -- detuned pair, lightly filtered

  - 4: Pulse -- 25% duty cycle, heavy filter envelope

  - 5: FM Bell -- 2-operator FM (ratio 3.5), envelope-modulated depth

  - 6: Organ -- additive (3 harmonics)

  - 7: Noise -- LCG noise through resonant filter with envelope

  - 8: Fundsp Pad -- fundsp-based synthesis (detuned saws through Moog filter)

- FundspPad patch proves fundsp synthesis works correctly in the audio callback without the Sequencer pattern that caused the original issues

- New example: `examples/fundsp-pad.rtrk` -- pad chord progression (C-Am-F-G) using the FundspPad patch

- Updated `examples/all-patches.rtrk` to include all 9 patches

### Added (User-Configurable Synth Patches)

- Per-instrument synth parameters: each instrument can now define its own waveform, envelope, filter, and detune settings

  - Waveform (0-8), Attack, Decay, Sustain, Release, Filter Cutoff (freq multiplier), Filter Resonance, Filter Envelope (octaves), Detune (cents)

  - When an instrument has synth params, they override the channel's default patch (set by `Exx` effect)

  - Instruments without synth params continue to use the channel default (backwards compatible)

- Synth editor UI (Tab from instrument list):

  - 9 editable fields with real-time adjustment (Up/Down +/-1, Left/Right +/-10)

  - Tab/Shift-Tab to navigate between fields

  - Delete key clears custom params (reverts to channel default)

  - Initializes from preset defaults when first opened

- `SynthParams` struct persisted in `.rtrk` files (optional, backwards-compatible via serde defaults)

- Note routing priority: sample engine > custom synth params > channel default synth

- WAV export respects per-instrument synth params in offline render

- 4 new tests covering custom params audio output, preset roundtrip, synth editor open/close/adjust, and delete-clears

### Changed (App Module Split)

- Split monolithic `src/app.rs` (3793 lines) into focused submodules:

  - `src/app/mod.rs` -- App struct, state management, undo/redo, file I/O, tests

  - `src/app/input.rs` -- keyboard/mouse input handling, mode dispatch

  - `src/app/playback.rs` -- playback engine, tick processing, effect state

- No public API changes; all existing tests continue to pass

### Fixed

- Fixed audio distortion caused by heavy FDN reverb (`reverb_stereo`) in the real-time audio callback. Replaced with a lightweight stereo delay effect (80ms L / 120ms R, 15% wet mix).

- Fixed notes sustaining indefinitely when entered in the tracker. Added preview note tracking with 250ms auto-expiry so notes are properly released after entry.

- Fixed instant click on note-off. Corrected `edit_relative` fade window timing so voice fade-outs start from the current time rather than retroactively.

- Fixed heap allocation in the audio callback (`vec![]` per callback). Pre-allocated scratch buffers in `AudioState` to avoid real-time thread allocations.

- Fixed flaky `test_link_play_stop` test by adding a delay for Link state propagation.

### Changed

- Added `[profile.dev] opt-level = 1` so the rtrack crate's own audio callback code is optimized in debug builds, preventing buffer underruns.

- Effects chain now uses stereo delay instead of FDN reverb for reliable real-time performance.

- Test count increased from 165 to 181.

### Added (Headless Playback)

- `--play` CLI flag: play a `.rtrk` file from the command line without launching the TUI

  - Audio engine runs normally (built-in synth, SF2, samples, effects) -- just no terminal UI

  - `--loops N` option: repeat the song N times (default 1, 0 = infinite loop until Ctrl+C)

  - Prints song info (title, BPM, pattern count) to stderr on start

  - Exits cleanly after the specified number of loops

- Playback generation tracking (`playback_generation` counter) detects when the order list wraps

  - Correctly handles `Bxx` position jump effects that loop back to earlier order positions

  - `Dxx` pattern break and normal order-list wrap also tracked

### Added (File Format)

- Extended `.rtrk` file format to persist instrument definitions and sample references

  - Instrument slots: name, MIDI program, and sample assignment saved per non-empty slot

  - Sample refs: source file path (relative to `.rtrk`), base note, trim, and loop points

  - On load, samples are reloaded from disk and metadata re-applied; missing files warn but do not block

  - Fully backwards-compatible: old `.rtrk` files without these fields load fine

- 2 new tests: SongFile roundtrip with instruments/samples, backwards compatibility with old format

### Added (Track Pages & Sample Directory)

- Track page navigation: Tab/Shift-Tab cycles between pages of 4 tracks (e.g., tracks 1-4 and 5-8)

- Direct track selection: Ctrl+1 through Ctrl+8 jump to specific tracks and auto-switch page

- Up to 8 channels supported with page-relative F9-F12 mute/solo bindings

- Arrow key navigation auto-switches page at channel boundaries

- Header shows current channel number and track page

- Sample directory loading: `--sample-dir <path>` loads all `<slot>-<name>.wav` files from a directory

- Optional `samples.json` metadata file for BPM, base notes, and loop points per sample

- Note-off keybinding changed from Ctrl+1 to `=` (on Note sub-column in Insert mode)

- 5 new tests: track page toggling, Ctrl+track selection, sample directory loading, metadata parsing

### Added (Samples)

- Sample loading from WAV and AIFF files via [hound](https://crates.io/crates/hound) + [dasp](https://crates.io/crates/dasp)

  - WAV: 8/16/24/32-bit integer and float formats

  - AIFF: uncompressed 8/16/24/32-bit with 80-bit extended sample rate parsing

  - Automatic mono-to-stereo conversion

- Sample playback engine with linear-interpolated pitch shifting

  - Playback rate derived from MIDI note vs sample base note: `2^((note - base_note) / 12)`

  - Sample rate conversion integrated into playback rate

  - Loop support (start/end points) for sustained playback

  - Up to 32 simultaneous voices with automatic voice stealing

- Per-instrument sample assignment: each instrument slot can reference a sample bank slot

  - When a note triggers with a sample-assigned instrument, audio routes to sample engine

  - Without a sample, falls back to fundsp synth or SF2

- Sample editor (Enter from instrument list):

  - Editable fields: base note, trim start/end, loop enable/start/end

  - Text-based waveform preview

  - Tab navigation between fields, Up/Down/Left/Right to adjust values

- WAV audio export (Ctrl+W): offline renders entire song to 16-bit stereo WAV

  - Renders fundsp synth + sample playback + effects chain

  - 2-second reverb tail appended automatically

- CLI sample loading: `--sample 0:kick.wav --sample 1:snare.wav`

- SampleEditor mode with waveform display and parameter editing

- 22 new tests covering sample loading, playback, voice management, WAV export, waveform rendering, and AIFF parsing

### Added (Effects)

- Sub-tick playback engine: each row is divided into `speed` ticks (default 6), enabling per-tick effect processing

- Per-channel effect state tracking (pitch offset, volume, vibrato phase, portamento target)

- Arpeggio effect (0xy): cycles pitch between note, note+x, note+y semitones each tick

- Portamento up (1xx): slides pitch up by xx per tick via MIDI pitch bend

- Portamento down (2xx): slides pitch down by xx per tick via MIDI pitch bend

- Tone portamento (3xx): glides from current note toward a target note at speed xx

- Vibrato (4xy): sine-wave pitch modulation with speed x and depth y

- Volume slide (5xy): increases volume by x or decreases by y per tick (sent as MIDI CC 7)

- Set speed/tempo (Fxx): xx < 0x20 sets ticks-per-row, xx >= 0x20 sets BPM

- Note delay (6xx): delays note trigger by xx ticks within the row (works for both note-on and note-off)

- MIDI pitch bend support in MidiEngine and AudioEngine

- Pitch bend reset on new notes and on playback stop

- 13 new tests covering arpeggio, portamento up/down, tone portamento, vibrato, volume slide (up/down/clamp), set speed, set tempo, sub-tick timing, note delay (on/off)

### Added (Audio Engine)

- Built-in synthesizer -- rtrack now makes sound out of the box with no external synth or SF2 file required

  - 9 built-in patches: Saw, Square, Sine, Triangle, Pulse, FM Bell, Organ, Noise, Fundsp Pad

  - Per-channel program change (effect `Exx`) selects patch (0-8, wraps)

  - Polyphonic voice management with per-voice ADSR envelopes and filtered output

  - Status bar shows "SYNTH" when built-in synth is active

- Optional SoundFont audio engine via `--sf2 path/to/file.sf2` CLI flag

  - Uses [rustysynth](https://github.com/sinshu/rustysynth) (pure Rust SF2 synthesizer) + [cpal](https://crates.io/crates/cpal) (cross-platform audio output)

  - When SF2 is loaded, it handles note playback instead of the built-in synth

  - Status bar shows "SF2" indicator when SoundFont is active

- Stereo effects chain via fundsp, applied to mixed audio output

  - Status bar shows "FX" when effects are enabled

- MIDI output remains primary path; audio engine runs alongside

- All note playback, CC, and program change messages dispatched to both MIDI and audio simultaneously

- CLI parsing via [clap](https://crates.io/crates/clap) with `--sf2` flag and positional file argument

- 11 new audio tests covering synth patches, voice lifecycle, polyphony, effects chain, and error handling

### Added (Tier 4 - Polish)

- Song settings dialog (F6): edit title, BPM, speed, channel count, and default rows with Tab navigation

- Instrument list view (F7): 256 instrument slots with editable names, scrollable list

- Order list sidebar: always-visible sidebar showing order positions with current position highlighted

- Color theme system (F8): cycle between dark (default), light, and monokai themes

- Mouse support: left-click to position cursor in pattern editor, scroll wheel to navigate rows

- Export to standard MIDI file (Ctrl+E): writes format-1 .mid file with tempo track + channel tracks

- Import from .mid: pass a .mid file as CLI argument to load it into the tracker

- MIDI clock output (Ctrl+M): sends 24 ppqn clock, start (0xFA) and stop (0xFC) messages for external sync

- 27 new tests covering song settings, instrument list, theme cycling, MIDI clock, mouse, MIDI export/import

### Added (Tier 3 - Quality of Life)

- Edit step configuration: `(` / `)` keys to decrease/increase (0-16), displayed in header

- Row insert/delete within pattern: `Insert` to insert empty row, `Backspace` to delete row (Normal mode)

- MIDI input for note entry: creates virtual port `RTRACK_MIDI_IN`, auto-enters notes in Insert mode with velocity

- Per-pattern length: each pattern tracks its own row count independently

- MIDI CC support via effect column: `Cxx` effect sends CC (controller number from instrument column, value xx)

- Program change via effect column: `Exx` effect sends MIDI program change to program xx

- 18 new tests covering edit step, row insert/delete, per-pattern length, MIDI CC/program change effects, MIDI input

### Added

- Save/load songs as `.rtrk` JSON files (Ctrl+S to save, CLI arg to load)

- Undo/redo with snapshot-based history, capped at 100 levels (Ctrl+Z / Ctrl+Y)

- Copy/cut/paste entire rows across all channels (Ctrl+C / Ctrl+X / Ctrl+V)

- Multiple pattern support: create new pattern (Ctrl+N), clone current (Ctrl+D)

- Order list navigation with Ctrl+Left/Right to move between order positions

- Order list editing: insert entry (F4), remove entry (F5)

- Per-channel MIDI channel mapping (tracker channel -> MIDI channel 0-15)

- Channel mute/unmute via F9-F12 with visual dimming on muted channels

- Status message bar that shows feedback for save/load/undo/copy/mute actions

- File path argument support (`cargo run -- song.rtrk`)

- serde serialization for all data model types (Song, Pattern, Cell, Note, NoteValue)

- 17 new tests covering save/load roundtrip, undo/redo, copy/cut/paste, order navigation, pattern create/clone, order insert/remove, channel mute, MIDI channel mapping, keybinding dispatch

### Changed

- Order position is now tracked per-session (`edit_order` field) instead of hardcoded to 0

- Note preview and playback now use per-channel MIDI mapping instead of positional channel index

- Help popup updated with new keybindings

- Status bar shows transient status messages, falls back to key hints when idle

## [0.1.0] - 2026-03-05

### Added

- Pattern editor with 4 channels x 64 rows

- Cursor navigation (arrows, PgUp/PgDn, Home/End)

- Normal and Insert input modes (Esc to toggle)

- Piano keyboard note entry (two-row layout spanning two octaves)

- Hex digit entry for instrument, volume, and effect columns

- Note-off entry and cell clearing (Delete/Backspace)

- Virtual MIDI port (`RTRACK_MIDI`) created on startup (macOS/Linux), visible to DAWs

- Fallback to first available MIDI port on platforms without virtual port support

- MIDI port selection popup (F2) to switch between virtual and hardware ports

- Ableton Link tempo synchronization via rusty_link (F3 to toggle)

  - Bidirectional BPM sync with Link peers

  - Transport start/stop sync with Link session

  - Peer count displayed in header bar

- Tab/Shift-Tab to jump between tracks

- Help screen (F1) showing all keybindings

- Note preview on entry (sends MIDI note-on when inserting notes)

- Real-time pattern playback with classic tracker timing (BPM * speed)

- Playback toggle via Space

- Active note tracking with automatic note-off on channel reuse

- Beat highlighting (every 4th row) and bar highlighting (every 16th row)

- BPM adjustment with [ / ] keys

- Octave selection with + / - keys

- Header bar showing song title, BPM, speed, pattern/order position, octave

- Status bar showing current mode, MIDI connection status, and key hints

- Song data model with multiple patterns and order list

- 40 unit tests covering data model, MIDI engine, Link engine, input handling, and UI logic
