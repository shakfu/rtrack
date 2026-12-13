pub mod pattern_editor;
pub mod sample_editor;
pub mod synth_editor;
pub mod theme;
pub mod visualization;

use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
    Frame,
};

use crate::app::{App, Mode};
use theme::Theme;

/// Center a popup of given size within the available area.
fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width.saturating_sub(2));
    let h = height.min(area.height.saturating_sub(2));
    let x = (area.width.saturating_sub(w)) / 2;
    let y = (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    if area.width < 40 || area.height < 10 {
        let msg = format!(
            "Terminal too small ({}x{}, need 40x10)",
            area.width, area.height
        );
        let text = Paragraph::new(msg).style(Style::default().fg(ratatui::style::Color::Red));
        f.render_widget(text, area);
        return;
    }

    let theme = app.theme();

    // Show visualization panel when audio is active
    let has_vis = app.core.audio.is_some();
    let vis_height = if has_vis { app.vis.panel.height() } else { 0 };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(if has_vis {
            vec![
                Constraint::Length(2),          // header (1 content + bottom border)
                Constraint::Min(10),            // main area
                Constraint::Length(vis_height), // visualization
                Constraint::Length(1),          // status bar
            ]
        } else {
            vec![
                Constraint::Length(2), // header (1 content + bottom border)
                Constraint::Min(10),   // main area
                Constraint::Length(0), // no visualization
                Constraint::Length(1), // status bar
            ]
        })
        .split(f.area());

    draw_header(f, app, chunks[0], &theme);

    if app.mode == Mode::PatternMatrix {
        // Full-screen pattern matrix replaces order sidebar + pattern editor
        draw_pattern_matrix(f, app, chunks[1], &theme);
    } else {
        pattern_editor::draw(f, app, chunks[1], &theme);
    }

    // Bottom panel
    if has_vis && chunks[2].height > 0 {
        use crate::tui::visualization::BottomPanel;
        match app.vis.panel {
            BottomPanel::StatusBarMeterSep => {
                visualization::draw_separator(f, chunks[2]);
            }
            BottomPanel::VerticalMeterSpectrum => {
                visualization::draw_visualization(f, &app.vis, chunks[2]);
            }
            BottomPanel::SampleView => {
                sample_editor::draw_sample_panel(f, app, chunks[2]);
            }
        }
    }

    draw_status_bar(f, app, chunks[3], &theme);

    match app.mode {
        Mode::MidiPortSelect => draw_port_selector(f, app, &theme),
        Mode::Help => draw_help(f, app, &theme),
        Mode::FieldHelp => draw_field_help(f, app, &theme),
        Mode::SongSettings => draw_song_settings(f, app, &theme),
        Mode::InstrumentList => draw_instrument_list(f, app, &theme),
        Mode::Modulation => {
            draw_instrument_list(f, app, &theme);
            draw_modulation(f, app, &theme);
        }
        Mode::PhraseList => draw_phrase_list(f, app, &theme),
        Mode::TableEditor => draw_table_editor(f, app, &theme),
        Mode::SampleEditor => sample_editor::draw_sample_editor(f, app),
        Mode::SynthEditor => synth_editor::draw_synth_editor(f, app),
        Mode::QuitConfirm => draw_quit_confirm(f, app, &theme),
        Mode::TrackConfig => draw_track_config(f, app, &theme),
        Mode::FileBrowser => draw_file_browser(f, app, &theme),
        Mode::RecentFiles => draw_recent_files(f, app, &theme),
        _ => {}
    }
}

fn draw_header(f: &mut Frame, app: &App, area: Rect, theme: &Theme) {
    let song = &app.core.song;
    let pattern_idx = app.current_order_position();
    let pattern_num = song.order.get(pattern_idx).copied().unwrap_or(0);

    let title_display = if app.core.dirty {
        format!("{}*", song.title)
    } else {
        song.title.clone()
    };

    let mins = (app.core.timing.playback_elapsed / 60.0) as u32;
    let secs = (app.core.timing.playback_elapsed % 60.0) as u32;
    let centis = ((app.core.timing.playback_elapsed.fract()) * 100.0) as u32;

    // Each part with the order it is dropped in when the header does not
    // fit: 1 first, 0 never. The title (`TITLE`) is shortened instead.
    const TITLE: u8 = u8::MAX;
    let mut parts: Vec<(u8, Span)> = vec![
        (
            1,
            Span::styled(
                " rtrack ",
                Style::default()
                    .fg(theme.header_title)
                    .add_modifier(Modifier::BOLD),
            ),
        ),
        (
            TITLE,
            Span::styled(
                format!(" {}  ", title_display),
                Style::default().fg(theme.status_text),
            ),
        ),
        (
            0,
            Span::styled(
                format!("{}bpm", app.core.live_tempo().0.round()),
                Style::default().fg(theme.header_bpm),
            ),
        ),
        (
            0,
            Span::styled(
                if app.core.is_playing() {
                    " \u{25B6}"
                } else {
                    " \u{25A0}"
                },
                if app.core.is_playing() {
                    Style::default().fg(theme.header_title)
                } else {
                    Style::default()
                },
            ),
        ),
        (
            0,
            Span::styled(
                " \u{25CF}",
                if app.core.recording {
                    Style::default()
                        .fg(theme.mode_insert)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.status_hint)
                },
            ),
        ),
        (
            4,
            Span::styled(
                format!(" {:02}:{:02}:{:02}", mins, secs, centis),
                Style::default().fg(theme.header_bpm),
            ),
        ),
        (
            0,
            Span::styled(
                match app.phrase_view {
                    Some(view) => format!(
                        "  Phrase:{:02X}/{:02X} {} rows, {} uses",
                        view.phrase,
                        song.phrases.len().saturating_sub(1),
                        song.rows_at(app.sheet()),
                        song.phrase_uses(view.phrase)
                    ),
                    None => format!(
                        "  P:{:02X}/{:02X}",
                        pattern_num,
                        song.current_pattern_count() - 1
                    ),
                },
                Style::default().fg(theme.header_position),
            ),
        ),
        (
            3,
            Span::styled(
                format!("  Oct:{}", app.current_octave),
                Style::default().fg(theme.header_octave),
            ),
        ),
        (
            2,
            Span::styled(
                format!("  Stp:{}", app.edit_step),
                Style::default().fg(theme.header_octave),
            ),
        ),
        (
            0,
            Span::styled(
                format!("  Ch:{}/{}", app.cursor_channel + 1, app.core.song.channels),
                Style::default().fg(theme.header_octave),
            ),
        ),
    ];
    if app.core.link.is_enabled() {
        let peers = app.core.link.num_peers();
        let style = if peers > 0 {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.status_hint)
        };
        parts.push((5, Span::styled(format!("  Link:{}", peers), style)));
    }
    let spans = fit_header(parts, TITLE, area.width as usize);
    let block = Block::default()
        .borders(Borders::BOTTOM)
        .border_style(Style::default().fg(theme.header_border));
    let inner = block.inner(area);
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(Line::from(spans)), inner);
}

/// Fit header parts into `width` columns: drop parts by rank, lowest
/// first, then shorten the part ranked `title` with "...", then drop it.
/// Rank 0 is kept.
fn fit_header(mut parts: Vec<(u8, Span<'_>)>, title: u8, width: usize) -> Vec<Span<'_>> {
    let used = |parts: &[(u8, Span)]| parts.iter().map(|(_, s)| s.width()).sum::<usize>();
    while used(&parts) > width {
        let droppable = parts
            .iter()
            .enumerate()
            .filter(|(_, (rank, _))| *rank != 0 && *rank != title)
            .min_by_key(|(_, (rank, _))| *rank)
            .map(|(i, _)| i);
        match droppable {
            Some(i) => {
                parts.remove(i);
            }
            None => break,
        }
    }
    let over = used(&parts).saturating_sub(width);
    if over > 0 {
        if let Some((_, span)) = parts.iter_mut().find(|(rank, _)| *rank == title) {
            // " name  " keeps its leading space and gains "..." in place of
            // its tail; char by char, so a multi-byte name cuts cleanly.
            let text = span.content.trim_end().to_string();
            let keep = span.width().saturating_sub(over + 5);
            let mut short = String::new();
            for c in text.chars() {
                if Span::raw(format!("{short}{c}")).width() > keep.max(2) {
                    break;
                }
                short.push(c);
            }
            span.content = format!("{short}...  ").into();
        }
        // Even shortened it does not fit: the tempo and position matter more.
        if used(&parts) > width {
            parts.retain(|(rank, _)| *rank != title);
        }
    }
    parts.into_iter().map(|(_, s)| s).collect()
}

fn draw_status_bar(f: &mut Frame, app: &App, area: Rect, theme: &Theme) {
    if app.mode == Mode::Command {
        let text = format!(":{}", app.command_buf);
        let cmd_line = Paragraph::new(text).style(Style::default().fg(theme.status_text));
        f.render_widget(cmd_line, area);
        return;
    }

    // What the field under the cursor is, right-aligned. It takes its width
    // first, so a long message is clipped at its edge rather than hiding it.
    let mut area = area;
    if let Some(hint) = app.field_hint() {
        let hint = Span::styled(format!(" {hint} "), Style::default().fg(theme.status_text));
        let width = (hint.width() as u16).min(area.width);
        let [rest, right] =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(width)]).areas(area);
        f.render_widget(Paragraph::new(Line::from(hint)), right);
        area = rest;
    }

    let midi_status = if app.core.midi.send_error_count > 0 {
        Span::styled(
            format!(" MIDI:ERR({}) ", app.core.midi.send_error_count),
            Style::default().fg(theme.mode_insert),
        )
    } else if app.core.midi_connected() {
        Span::styled(
            format!(" MIDI:{} ", app.core.midi_port_display_name()),
            Style::default().fg(theme.midi_connected),
        )
    } else {
        Span::styled(" MIDI:-- ", Style::default().fg(theme.midi_disconnected))
    };

    let mode_span = match app.mode {
        Mode::Normal => Span::styled(" NORMAL ", Style::default().fg(theme.mode_normal)),
        Mode::Insert => Span::styled(
            " INSERT ",
            Style::default()
                .fg(theme.mode_insert)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::MidiPortSelect => Span::styled(
            " MIDI SELECT ",
            Style::default()
                .fg(theme.mode_port_select)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::Help | Mode::FieldHelp => Span::styled(
            " HELP ",
            Style::default()
                .fg(theme.mode_help)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::SongSettings => Span::styled(
            " SETTINGS ",
            Style::default()
                .fg(theme.mode_port_select)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::InstrumentList | Mode::Modulation => Span::styled(
            " INSTRUMENTS ",
            Style::default()
                .fg(theme.mode_port_select)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::TableEditor => Span::styled(
            " TABLE ",
            Style::default()
                .fg(theme.mode_port_select)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::PhraseList => Span::styled(
            " PHRASES ",
            Style::default()
                .fg(theme.mode_port_select)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::SampleEditor => Span::styled(
            " SAMPLE EDIT ",
            Style::default()
                .fg(theme.header_octave)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::SynthEditor => Span::styled(
            " SYNTH EDIT ",
            Style::default()
                .fg(theme.header_octave)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::QuitConfirm => Span::styled(
            " QUIT? ",
            Style::default()
                .fg(theme.mode_insert)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::TrackConfig => Span::styled(
            " TRACK ",
            Style::default()
                .fg(theme.header_octave)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::PatternMatrix => Span::styled(
            " MATRIX ",
            Style::default()
                .fg(theme.mode_port_select)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::FileBrowser => Span::styled(
            " FILES ",
            Style::default()
                .fg(theme.mode_port_select)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::RecentFiles => Span::styled(
            " RECENT ",
            Style::default()
                .fg(theme.mode_port_select)
                .add_modifier(Modifier::BOLD),
        ),
        Mode::Command => Span::from(""), // handled above, never reached
    };

    let audio_span = if app.core.has_sf2() {
        Span::styled(" SF2 ", Style::default().fg(theme.header_octave))
    } else if app.core.has_audio() {
        Span::styled(" SYNTH ", Style::default().fg(theme.header_octave))
    } else {
        Span::from("")
    };

    let fx_span = if app.core.audio_effects_enabled() {
        Span::styled(" FX ", Style::default().fg(theme.effect_set))
    } else {
        Span::from("")
    };

    let mut spans = vec![mode_span, midi_status, audio_span, fx_span];

    if let Some(ref msg) = app.status_message {
        spans.push(Span::styled(
            format!(" {} ", msg),
            Style::default().fg(theme.status_text),
        ));
    } else if app.vis.panel == visualization::BottomPanel::StatusBarMeterSep {
        // Shortened hints + embedded mini meter
        spans.push(Span::styled(
            " [:]Cmd [F1]Help ",
            Style::default().fg(theme.status_hint),
        ));
        // Calculate remaining width for meter
        let used: usize = spans.iter().map(|s| s.width()).sum();
        let remaining = (area.width as usize).saturating_sub(used);
        let meter_spans = visualization::build_statusbar_meter_spans(&app.vis, remaining);
        spans.extend(meter_spans);
    } else {
        spans.push(Span::styled(
            " [:]Cmd [?]Field [F1]Help [Space]Play/Stop [Esc]Mode [Tab]Page [q]Quit ",
            Style::default().fg(theme.status_hint),
        ));
    }

    let status = Paragraph::new(Line::from(spans));
    f.render_widget(status, area);
}

fn draw_modulation(f: &mut Frame, app: &App, theme: &Theme) {
    use crate::app::MOD_FIELDS;
    use rtrack_core::modulation::ModSource;
    let mods = app.core.instruments[app.dialogs.instrument_cursor].mods;
    let area = centered_rect(50, 18, f.area());
    f.render_widget(Clear, area);
    let style = |i: usize| {
        if i == app.dialogs.mod_field {
            Style::default()
                .fg(theme.popup_highlight_fg)
                .bg(theme.popup_highlight_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.popup_text)
        }
    };
    let mut lines = Vec::new();
    for (s, slot) in mods.iter().enumerate() {
        let base = s * MOD_FIELDS;
        let mut rows: Vec<(usize, String)> = Vec::new();
        match slot {
            None => rows.push((base, format!("  Slot {}  off", s + 1))),
            Some(m) => {
                let source = match m.source {
                    ModSource::Envelope { .. } => "envelope",
                    ModSource::Lfo { .. } => "LFO",
                };
                rows.push((base, format!("  Slot {}  {source}", s + 1)));
                rows.push((base + 1, format!("    Dest     {}", m.dest.name())));
                rows.push((base + 2, format!("    Amount   {:+}", m.amount)));
                match m.source {
                    ModSource::Envelope {
                        attack,
                        hold,
                        decay,
                    } => {
                        rows.push((base + 3, format!("    Attack   {attack} ticks")));
                        rows.push((base + 4, format!("    Hold     {hold} ticks")));
                        rows.push((base + 5, format!("    Decay    {decay} ticks")));
                    }
                    ModSource::Lfo { shape, period } => {
                        rows.push((base + 3, format!("    Shape    {}", shape.name())));
                        rows.push((base + 4, format!("    Period   {period} ticks")));
                    }
                }
            }
        }
        lines.extend(
            rows.into_iter()
                .map(|(i, text)| Line::from(Span::styled(text, style(i)))),
        );
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  Up/Down field  Left/Right change  PgUp/PgDn 16",
        Style::default().fg(theme.status_hint),
    )));
    let popup = Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title(format!(
        " Modulation: {:02X} ",
        app.dialogs.instrument_cursor
    )));
    f.render_widget(popup, area);
}

fn build_help_lines(theme: &Theme) -> Vec<Line<'static>> {
    let key_style = Style::default().fg(theme.popup_key);
    let text_style = Style::default().fg(theme.popup_text);
    let section_style = Style::default()
        .fg(theme.popup_title)
        .add_modifier(Modifier::BOLD);
    let dim_style = Style::default().fg(theme.status_hint);

    vec![
        Line::from(Span::styled("  Global Keys", section_style)),
        Line::from(""),
        Line::from(vec![
            Span::styled("  F1           ", key_style),
            Span::styled("Toggle help", text_style),
        ]),
        Line::from(vec![
            Span::styled("  F2           ", key_style),
            Span::styled("MIDI port selector", text_style),
        ]),
        Line::from(vec![
            Span::styled("  F3           ", key_style),
            Span::styled("Toggle Ableton Link", text_style),
        ]),
        Line::from(vec![
            Span::styled("  F4           ", key_style),
            Span::styled("Cycle bottom panel (meter/spectrum/sample)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Space        ", key_style),
            Span::styled("Play / Stop", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Esc          ", key_style),
            Span::styled("Toggle Normal / Insert mode", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Tab/S-Tab    ", key_style),
            Span::styled("Next / prev track (wraps)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Arrows       ", key_style),
            Span::styled("Move cursor", text_style),
        ]),
        Line::from(vec![
            Span::styled("  PgUp/PgDn    ", key_style),
            Span::styled("Move cursor 16 rows", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Home/End     ", key_style),
            Span::styled("Jump to first / last row", text_style),
        ]),
        Line::from(vec![
            Span::styled("  + / -        ", key_style),
            Span::styled("Octave up / down", text_style),
        ]),
        Line::from(vec![
            Span::styled("  [ / ]        ", key_style),
            Span::styled("BPM down / up", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+S       ", key_style),
            Span::styled("Save", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+O       ", key_style),
            Span::styled("Open song (file browser)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+Z / Y   ", key_style),
            Span::styled("Undo / Redo", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+C/X/V   ", key_style),
            Span::styled("Copy / Cut / Paste row (or block)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+B       ", key_style),
            Span::styled("Toggle block selection", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Shift+Up/Dn  ", key_style),
            Span::styled(
                "Transpose note(s) a semitone, or a scale degree",
                text_style,
            ),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+I       ", key_style),
            Span::styled("Interpolate block (volume/effect ramp)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+F       ", key_style),
            Span::styled("Toggle follow mode (cursor follows playback)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+T :loop ", key_style),
            Span::styled(
                "Toggle pattern loop (repeat the playing pattern)",
                text_style,
            ),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+R       ", key_style),
            Span::styled(
                "Toggle recording (punch-in MIDI notes during playback)",
                text_style,
            ),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+L/R     ", key_style),
            Span::styled("Next / prev order position", text_style),
        ]),
        Line::from(vec![
            Span::styled("  F9-F12       ", key_style),
            Span::styled("Mute/unmute ch (current page)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  ( / )        ", key_style),
            Span::styled("Edit step down / up", text_style),
        ]),
        Line::from(""),
        Line::from(Span::styled("  Normal Mode", section_style)),
        Line::from(""),
        Line::from(vec![
            Span::styled("  q            ", key_style),
            Span::styled("Quit", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+N       ", key_style),
            Span::styled("New pattern (append to order)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+D       ", key_style),
            Span::styled("Clone current pattern", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Enter        ", key_style),
            Span::styled("Track config (name, type, effects)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :            ", key_style),
            Span::styled("Command mode (vim-style)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  ?            ", key_style),
            Span::styled("Explain the field under the cursor", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ins / Bksp   ", key_style),
            Span::styled("Insert / delete row in pattern", text_style),
        ]),
        Line::from(vec![
            Span::styled("  F5           ", key_style),
            Span::styled("Phrase editor: show a phrase in the grid", text_style),
        ]),
        Line::from(vec![
            Span::styled("    Ctrl+<- -> ", key_style),
            Span::styled("Phrase editor: previous / next phrase", text_style),
        ]),
        Line::from(vec![
            Span::styled("    Ctrl+N / D ", key_style),
            Span::styled("Phrase editor: new / duplicate phrase", text_style),
        ]),
        Line::from(vec![
            Span::styled("  F6           ", key_style),
            Span::styled("Song settings dialog", text_style),
        ]),
        Line::from(vec![
            Span::styled("  F7           ", key_style),
            Span::styled("Instrument list", text_style),
        ]),
        Line::from(vec![
            Span::styled("    Ctrl+O     ", key_style),
            Span::styled("MIDI instrument: built in / selected MIDI port", text_style),
        ]),
        Line::from(vec![
            Span::styled("    Ctrl+<- -> ", key_style),
            Span::styled("MIDI instrument: program", text_style),
        ]),
        Line::from(vec![
            Span::styled("    Ctrl+Up/Dn ", key_style),
            Span::styled("MIDI instrument: channel (track's, 1-16)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  F8           ", key_style),
            Span::styled("Cycle color theme", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+E       ", key_style),
            Span::styled("Export to MIDI file (.mid)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+W       ", key_style),
            Span::styled("Export to WAV file", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+L       ", key_style),
            Span::styled("Export to FLAC file", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+M       ", key_style),
            Span::styled("Toggle MIDI clock output", text_style),
        ]),
        Line::from(""),
        Line::from(Span::styled("  Insert Mode", section_style)),
        Line::from(""),
        Line::from(vec![
            Span::styled("  z s x d c .. ", key_style),
            Span::styled("Notes C C# D D# E .. (lower octave)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  q 2 w 3 e .. ", key_style),
            Span::styled("Notes C C# D D# E .. (upper octave)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  0-9 / a-f    ", key_style),
            Span::styled("Hex entry (inst/vol/fx columns)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Del/Bksp     ", key_style),
            Span::styled("Clear sub-column at cursor", text_style),
        ]),
        Line::from(vec![
            Span::styled("  =            ", key_style),
            Span::styled("Enter note-off (===)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  Esc          ", key_style),
            Span::styled("Return to Normal mode", text_style),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "--- Commands (: in Normal) ---",
            section_style,
        )),
        Line::from(vec![
            Span::styled("  :p :pattern  ", key_style),
            Span::styled("Pattern matrix (full screen)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :w :write    ", key_style),
            Span::styled("Save file", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :w <path>    ", key_style),
            Span::styled("Save as (:w! replaces a file)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :q :quit     ", key_style),
            Span::styled("Quit (prompts if unsaved)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :q!          ", key_style),
            Span::styled("Force quit without saving", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :wq          ", key_style),
            Span::styled("Save and quit", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :open        ", key_style),
            Span::styled("Open song (file browser)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :recent      ", key_style),
            Span::styled("Open a recently used song", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :load        ", key_style),
            Span::styled("Load sample into current channel", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :h :help     ", key_style),
            Span::styled("Help screen", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :set         ", key_style),
            Span::styled("Song settings", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :phrase [NN] ", key_style),
            Span::styled("Link the track to a new phrase, or phrase NN", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :tr N        ", key_style),
            Span::styled(
                "Transpose the linked phrase at playback, e.g. :tr -5",
                text_style,
            ),
        ]),
        Line::from(vec![
            Span::styled("  :unlink      ", key_style),
            Span::styled("Unlink the track, keeping the phrase rows", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :run         ", key_style),
            Span::styled("Linked phrase: restart per pattern / run on", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :table [NN]  ", key_style),
            Span::styled("Table editor: the cursor's instrument, or NN", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :tname :tdel ", key_style),
            Span::styled("Rename / delete the open table", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :phrases     ", key_style),
            Span::styled(
                "Phrase list: rename, resize, link (or open, in the editor)",
                text_style,
            ),
        ]),
        Line::from(vec![
            Span::styled("  :pedit [NN]  ", key_style),
            Span::styled(
                "Phrase editor: the track's phrase, or phrase NN",
                text_style,
            ),
        ]),
        Line::from(vec![
            Span::styled("  :pdel [NN]   ", key_style),
            Span::styled(
                "Delete the phrase on view, or NN; its tracks keep its rows",
                text_style,
            ),
        ]),
        Line::from(vec![
            Span::styled("  :fx2         ", key_style),
            Span::styled("Show the second effect column", text_style),
        ]),
        Line::from(vec![
            Span::styled("  = on effect  ", key_style),
            Span::styled("Edit the effect by name, e.g. PVB44 or C0740", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :inst        ", key_style),
            Span::styled("Instrument list", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :midi        ", key_style),
            Span::styled("MIDI port selector", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :fx :effects ", key_style),
            Span::styled("Track config (name, type, effects)", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :wav :flac   ", key_style),
            Span::styled("Export audio", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :link        ", key_style),
            Span::styled("Toggle Ableton Link", text_style),
        ]),
        Line::from(vec![
            Span::styled("  :audio       ", key_style),
            Span::styled("Dropped/rescheduled audio commands", text_style),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  [Up/Down] scroll | [Esc/F1] close",
            dim_style,
        )),
    ]
}

fn draw_help(f: &mut Frame, app: &App, theme: &Theme) {
    let all_lines = build_help_lines(theme);
    let total_lines = all_lines.len();

    let area = f.area();
    // As wide as the widest line, so none is cut where the terminal allows.
    let widest = all_lines.iter().map(|l| l.width()).max().unwrap_or(0) as u16;
    let popup_width = (widest + 2).min(area.width.saturating_sub(4));
    // Show as many lines as fit, with borders
    let max_content_height = area.height.saturating_sub(4);
    let content_height = (total_lines as u16).min(max_content_height);
    let popup_height = content_height + 2; // +2 for borders
    let popup_area = centered_rect(popup_width, popup_height, area);

    f.render_widget(Clear, popup_area);

    // Apply scroll offset
    let scroll = app.dialogs.help_scroll;
    let max_scroll = total_lines.saturating_sub(content_height as usize);
    let offset = scroll.min(max_scroll);
    let visible_lines: Vec<Line> = all_lines
        .into_iter()
        .skip(offset)
        .take(content_height as usize)
        .collect();

    let scroll_indicator = if max_scroll > 0 {
        format!(" Help [{}/{}] ", offset + 1, max_scroll + 1)
    } else {
        " Help ".to_string()
    };

    let help = Paragraph::new(visible_lines).block(
        Block::default()
            .title(scroll_indicator)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border)),
    );

    f.render_widget(help, popup_area);
}

/// The `?` popup: what the field under the cursor holds and does.
fn draw_field_help(f: &mut Frame, app: &App, theme: &Theme) {
    let help = app.field_help();
    let area = f.area();
    let width = 64.min(area.width.saturating_sub(4));
    // Wrapped here, not by the Paragraph, so the line count is the height.
    let inner = width.saturating_sub(2) as usize;
    let styled = |text: &str, style: Style| {
        wrap(text, inner)
            .into_iter()
            .map(move |l| Line::from(Span::styled(l, style)))
    };
    let mut lines: Vec<Line> =
        styled(&help.hint, Style::default().add_modifier(Modifier::BOLD)).collect();
    if let Some(syntax) = &help.syntax {
        lines.extend(styled(syntax, Style::default().fg(theme.status_hint)));
    }
    lines.push(Line::from(""));
    lines.extend(styled(help.body, Style::default()));

    let popup_area = centered_rect(width, lines.len() as u16 + 2, area);
    f.render_widget(Clear, popup_area);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .title(" Field help: any key closes ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(theme.popup_border)),
        ),
        popup_area,
    );
}

/// Greedy word wrap of `text` to `width` display columns. A word wider than
/// `width` is split between characters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let cols = |s: &str| Span::raw(s).width();
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && cols(&line) + 1 + cols(word) > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for ch in word.chars() {
            let mut buf = [0u8; 4];
            if !line.is_empty() && cols(&line) + cols(ch.encode_utf8(&mut buf)) > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push(ch);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

fn draw_song_settings(f: &mut Frame, app: &App, theme: &Theme) {
    use crate::app::SettingsField;

    let area = f.area();
    let popup_area = centered_rect(42, 14, area);

    f.render_widget(Clear, popup_area);

    let fields = [
        (SettingsField::Title, "Title"),
        (SettingsField::Bpm, "BPM"),
        (SettingsField::Speed, "Speed"),
        (SettingsField::Channels, "Channels"),
        (SettingsField::Rows, "Rows"),
        (SettingsField::HighlightBeat, "Beat Hilight"),
        (SettingsField::HighlightBar, "Bar Hilight"),
        (SettingsField::Groove, "Groove"),
        (SettingsField::Scale, "Scale"),
        (SettingsField::Steps, "Steps"),
    ];

    let lines: Vec<Line> = fields
        .iter()
        .map(|(field, label)| {
            let is_active = *field == app.dialogs.settings_field;
            let display_val = if is_active {
                format!("{}_", app.dialogs.settings_edit_buf)
            } else {
                match field {
                    SettingsField::Title => app.core.song.title.clone(),
                    SettingsField::Bpm => app.core.song.bpm.to_string(),
                    SettingsField::Speed => app.core.song.speed.to_string(),
                    SettingsField::Channels => app.core.song.channels.to_string(),
                    SettingsField::Rows => app.core.song.rows_per_pattern.to_string(),
                    SettingsField::HighlightBeat => app.core.song.highlight_beat.to_string(),
                    SettingsField::HighlightBar => app.core.song.highlight_bar.to_string(),
                    SettingsField::Groove => app.core.song.groove_text(),
                    SettingsField::Scale => match app.core.song.scale {
                        Some(sc) => sc.display(),
                        None => "off".to_string(),
                    },
                    SettingsField::Steps => {
                        crate::app::steps_text(app.core.song.scale_steps).to_string()
                    }
                }
            };
            let label_style = Style::default().fg(theme.settings_label);
            let val_style = if is_active {
                Style::default()
                    .fg(theme.settings_active)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.settings_value)
            };
            Line::from(vec![
                Span::styled(format!("  {:14}", label), label_style),
                Span::styled(display_val, val_style),
            ])
        })
        .collect();

    let widget = Paragraph::new(lines).block(
        Block::default()
            .title(" Song Settings ")
            .title_bottom(" Tab:next  Enter/Esc:close ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border)),
    );
    f.render_widget(widget, popup_area);
}

fn draw_instrument_list(f: &mut Frame, app: &App, theme: &Theme) {
    let area = f.area();
    let popup_width = 50.min(area.width.saturating_sub(4));
    let popup_area = centered_rect(popup_width, 20, area);

    f.render_widget(Clear, popup_area);

    let visible = (popup_area.height.saturating_sub(2)) as usize;
    let start = app.dialogs.instrument_cursor.saturating_sub(visible / 2);

    let items: Vec<ListItem> = (start..256.min(start + visible))
        .map(|i| {
            let inst = &app.core.instruments[i];
            let name = if inst.name.is_empty() {
                "---".to_string()
            } else {
                inst.name.clone()
            };
            // Show indicators for what's configured
            let mut tags = String::new();
            let has_data = !inst.is_default(i);
            match &inst.kind {
                rtrack_core::InstrumentKind::Synth(sp) => {
                    use rtrack_core::audio::synth::Patch;
                    let patch_name = Patch::from_program(sp.waveform).name();
                    tags.push_str(&format!(" [{}]", patch_name));
                }
                rtrack_core::InstrumentKind::Sample { .. } => tags.push_str(" [SMP]"),
                rtrack_core::InstrumentKind::Midi {
                    program,
                    channel,
                    output,
                } if has_data => {
                    match output {
                        rtrack_core::MidiOutput::Builtin => {}
                        rtrack_core::MidiOutput::External { port: None } => tags.push_str(" [EXT]"),
                        // The port's name, cut on a character boundary.
                        rtrack_core::MidiOutput::External { port: Some(name) } => {
                            let short: String = name.chars().take(12).collect();
                            tags.push_str(&format!(" [EXT:{short}]"));
                        }
                    }
                    tags.push_str(&format!(" [PRG:{:02X}]", program));
                    if let Some(c) = channel {
                        tags.push_str(&format!(" [CH:{}]", c + 1));
                    }
                }
                rtrack_core::InstrumentKind::Midi { .. } => {}
            }
            let text = format!(" {:02X} {}{}", i, name, tags);
            let style = if i == app.dialogs.instrument_cursor {
                Style::default()
                    .fg(theme.popup_highlight_fg)
                    .bg(theme.popup_highlight_bg)
                    .add_modifier(Modifier::BOLD)
            } else if has_data {
                Style::default().fg(theme.popup_text)
            } else {
                Style::default().fg(theme.status_hint)
            };
            ListItem::new(text).style(style)
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .title(" Instruments ")
            .title_bottom(" Esc:close  Type:name  Enter:sample  Tab:synth ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border)),
    );
    f.render_widget(list, popup_area);
}

fn draw_phrase_list(f: &mut Frame, app: &App, theme: &Theme) {
    let area = f.area();
    let popup_width = 60.min(area.width.saturating_sub(4));
    let popup_area = centered_rect(popup_width, 20, area);
    f.render_widget(Clear, popup_area);

    let phrases = &app.core.song.phrases;
    let visible = (popup_area.height.saturating_sub(2)) as usize;
    let start = app.dialogs.phrase_cursor.saturating_sub(visible / 2);
    let items: Vec<ListItem> = if phrases.is_empty() {
        vec![
            ListItem::new(" No phrases yet: :phrase links the cursor's track to a new one")
                .style(Style::default().fg(theme.status_hint)),
        ]
    } else {
        (start..phrases.len().min(start + visible))
            .map(|i| {
                let ph = &phrases[i];
                let text = format!(
                    " {:02X} {}  {} rows, {} uses",
                    i,
                    ph.name,
                    ph.rows.len(),
                    app.core.song.phrase_uses(i)
                );
                let style = if i == app.dialogs.phrase_cursor {
                    Style::default()
                        .fg(theme.popup_highlight_fg)
                        .bg(theme.popup_highlight_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.popup_text)
                };
                ListItem::new(text).style(style)
            })
            .collect()
    };
    let list = List::new(items).block(
        Block::default()
            .title(" Phrases ")
            .title_bottom(if app.phrase_view.is_some() {
                " Esc:close Type:name ^<>:length Del:delete Enter:show "
            } else {
                " Esc:close Type:name ^<>:length Del:delete Enter:link "
            })
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border)),
    );
    f.render_widget(list, popup_area);
}

fn draw_table_editor(f: &mut Frame, app: &App, theme: &Theme) {
    use crate::app::TableField;
    let area = f.area();
    let popup_area = centered_rect(50.min(area.width.saturating_sub(4)), 24, area);
    f.render_widget(Clear, popup_area);

    let number = app.dialogs.table_number;
    let blank = rtrack_core::tracker::Table::new(1);
    let stored = app.core.song.tables.get(&number);
    let table = stored.unwrap_or(&blank);
    let text = Style::default().fg(theme.popup_text);
    let dim = Style::default().fg(theme.status_hint);
    let active = Style::default()
        .fg(theme.popup_highlight_fg)
        .bg(theme.popup_highlight_bg)
        .add_modifier(Modifier::BOLD);

    let mut lines = vec![
        Line::from(Span::styled(
            match stored {
                Some(_) => format!(
                    "  {} ticks/row   {}",
                    table.ticks_per_row,
                    match table.loop_from {
                        Some(r) => format!("loops from row {r:X}"),
                        None => "stops at the end".to_string(),
                    }
                ),
                None => "  Not created yet: editing creates it".to_string(),
            },
            dim,
        )),
        Line::from(Span::styled("      pitch  vol  effect", dim)),
    ];
    for (i, row) in table.rows.iter().enumerate() {
        let here = i == app.dialogs.table_row;
        let field = |f: TableField, s: String| {
            let style = if here && app.dialogs.table_field == f {
                active
            } else {
                text
            };
            Span::styled(s, style)
        };
        let marker = if table.loop_from == Some(i as u8) {
            ">"
        } else {
            " "
        };
        lines.push(Line::from(vec![
            Span::styled(format!("  {marker}{i:X}  "), dim),
            field(TableField::Transpose, format!("{:+4}", row.transpose)),
            Span::raw("   "),
            field(
                TableField::Volume,
                row.volume.map_or("--".to_string(), |v| format!("{v:02X}")),
            ),
            Span::raw("   "),
            field(
                TableField::Effect,
                row.fx.map_or("-----".to_string(), |fx| fx.to_string()),
            ),
        ]));
    }

    let title = if table.name.is_empty() {
        format!(" Table {number:02X} ")
    } else {
        format!(" Table {number:02X} {} ", table.name)
    };
    let widget = Paragraph::new(lines).block(
        Block::default()
            .title(title)
            .title_bottom(" +/-:adjust ^<>:rows []:ticks l:loop =:fx Esc ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border)),
    );
    f.render_widget(widget, popup_area);
}

fn draw_quit_confirm(f: &mut Frame, app: &App, theme: &Theme) {
    let area = f.area();
    let popup_area = centered_rect(44, 5, area);
    f.render_widget(Clear, popup_area);

    let verb = if app.pending_open.is_some() {
        "Open"
    } else {
        "Quit"
    };
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  Unsaved changes! {verb} without saving?"),
            Style::default().fg(theme.popup_text),
        )),
        Line::from(Span::styled(
            format!("  [Y] {verb}  [S] Save & {verb}  [Any] Cancel"),
            Style::default().fg(theme.popup_key),
        )),
    ];

    let widget = Paragraph::new(lines).block(
        Block::default()
            .title(format!(" {verb} Confirmation "))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border)),
    );
    f.render_widget(widget, popup_area);
}

/// The track's default instrument, as the track dialog shows it.
fn track_instrument_label(app: &App, ch: usize) -> String {
    use rtrack_core::audio::synth::Patch;
    use rtrack_core::InstrumentKind;
    let Some(i) = app.core.channels.get(ch).and_then(|c| c.default_instrument) else {
        return "-- (none)".to_string();
    };
    let inst = &app.core.instruments[i as usize];
    let label = match &inst.kind {
        _ if !inst.name.is_empty() => inst.name.clone(),
        InstrumentKind::Sample { slot, .. } => match app.core.sample_bank.get(*slot) {
            Some(s) => format!("{} ({:.1}s)", s.name, s.duration()),
            None => "(no sample)".to_string(),
        },
        InstrumentKind::Synth(sp) => Patch::from_program(sp.waveform).name().to_string(),
        InstrumentKind::Midi {
            program, output, ..
        } if output.is_builtin() => Patch::from_program(*program).name().to_string(),
        InstrumentKind::Midi { program, .. } => format!("MIDI port, program {program}"),
    };
    format!("{i:02X} {label}")
}

fn draw_track_config(f: &mut Frame, app: &App, theme: &Theme) {
    let area = f.area();
    let ch = app.cursor_channel;
    let popup_area = centered_rect(60, 27, area);
    f.render_widget(Clear, popup_area);

    let params = app
        .core
        .channels
        .get(ch)
        .map(|c| c.effects_params.clone())
        .unwrap_or_default();
    let field = app.ch_fx_field;
    // Effects fields start after Name and Instrument
    let fx_off: usize = 2;

    let active = Style::default()
        .fg(theme.settings_active)
        .add_modifier(Modifier::BOLD);
    let normal = Style::default().fg(theme.popup_text);
    let on_style = Style::default()
        .fg(theme.mode_insert)
        .add_modifier(Modifier::BOLD);
    let off_style = Style::default().fg(theme.muted_dim);
    let dim = Style::default().fg(theme.status_hint);

    let style_for = |f_idx: usize| -> Style {
        if field == f_idx {
            active
        } else {
            normal
        }
    };

    let on_off = |enabled: bool, f_idx: usize| -> Span {
        if enabled {
            Span::styled("[x]", if field == f_idx { active } else { on_style })
        } else {
            Span::styled("[ ]", if field == f_idx { active } else { off_style })
        }
    };

    // Build a lookup for CC mappings on this channel
    let cc_label = |fx_rel: usize| -> Span<'static> {
        if let Some(param) = crate::app::LearnableParam::from_fx_field(fx_rel) {
            for m in &app.core.midi_cc_mappings {
                if m.channel == ch && m.param == param {
                    return Span::styled(
                        format!(" CC{}", m.cc),
                        Style::default().fg(Color::Yellow),
                    );
                }
            }
        }
        Span::raw("")
    };

    let name_display = if field == 0 {
        format!("{}_", app.rename_buf)
    } else {
        app.rename_buf.clone()
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled("  Name: ", style_for(0)),
            Span::styled(name_display, style_for(0)),
        ]),
        Line::from(vec![
            Span::styled("  Inst: ", style_for(1)),
            Span::styled(track_instrument_label(app, ch), style_for(1)),
            Span::styled("  (L/R:select  Enter:load sample)", dim),
        ]),
    ];

    {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("  -- Effects --", dim)));

        // Filter
        lines.push(Line::from(vec![
            Span::styled("  Filter        ", style_for(fx_off)),
            on_off(params.filter_enabled, fx_off),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Cutoff      ", style_for(fx_off + 1)),
            Span::styled(
                format!("{:.0} Hz", params.filter_cutoff),
                style_for(fx_off + 1),
            ),
            cc_label(1),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Resonance   ", style_for(fx_off + 2)),
            Span::styled(
                format!("{:.2}", params.filter_resonance),
                style_for(fx_off + 2),
            ),
            cc_label(2),
        ]));
        lines.push(Line::from(""));

        // Distortion
        lines.push(Line::from(vec![
            Span::styled("  Distortion    ", style_for(fx_off + 3)),
            on_off(params.distortion_enabled, fx_off + 3),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Drive       ", style_for(fx_off + 4)),
            Span::styled(
                format!("{:.1}", params.distortion_drive),
                style_for(fx_off + 4),
            ),
            cc_label(4),
        ]));
        lines.push(Line::from(""));

        // Chorus
        lines.push(Line::from(vec![
            Span::styled("  Chorus        ", style_for(fx_off + 5)),
            on_off(params.chorus_enabled, fx_off + 5),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Rate        ", style_for(fx_off + 6)),
            Span::styled(
                format!("{:.1} Hz", params.chorus_rate),
                style_for(fx_off + 6),
            ),
            cc_label(6),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Depth       ", style_for(fx_off + 7)),
            Span::styled(format!("{:.1}", params.chorus_depth), style_for(fx_off + 7)),
            cc_label(7),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Mix         ", style_for(fx_off + 8)),
            Span::styled(format!("{:.2}", params.chorus_mix), style_for(fx_off + 8)),
            cc_label(8),
        ]));
        lines.push(Line::from(""));

        // Delay
        lines.push(Line::from(vec![
            Span::styled("  Delay         ", style_for(fx_off + 9)),
            on_off(params.delay_enabled, fx_off + 9),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Time        ", style_for(fx_off + 10)),
            Span::styled(
                format!("{:.0} ms", params.delay_time),
                style_for(fx_off + 10),
            ),
            cc_label(10),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Feedback    ", style_for(fx_off + 11)),
            Span::styled(
                format!("{:.2}", params.delay_feedback),
                style_for(fx_off + 11),
            ),
            cc_label(11),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Mix         ", style_for(fx_off + 12)),
            Span::styled(format!("{:.2}", params.delay_mix), style_for(fx_off + 12)),
            cc_label(12),
        ]));
        lines.push(Line::from(""));

        // Reverb
        lines.push(Line::from(vec![
            Span::styled("  Reverb        ", style_for(fx_off + 13)),
            on_off(params.reverb_enabled, fx_off + 13),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Size        ", style_for(fx_off + 14)),
            Span::styled(format!("{:.2}", params.reverb_size), style_for(fx_off + 14)),
            cc_label(14),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Damp        ", style_for(fx_off + 15)),
            Span::styled(format!("{:.2}", params.reverb_damp), style_for(fx_off + 15)),
            cc_label(15),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    Mix         ", style_for(fx_off + 16)),
            Span::styled(format!("{:.2}", params.reverb_mix), style_for(fx_off + 16)),
            cc_label(16),
        ]));
    }

    let hint = " Tab:next  L/R:adjust  L:learn  U:unlearn  Esc:close ";

    let widget = Paragraph::new(lines).block(
        Block::default()
            .title(format!(" Track {} ", ch + 1))
            .title_bottom(hint)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border)),
    );
    f.render_widget(widget, popup_area);
}

fn draw_file_browser(f: &mut Frame, app: &App, theme: &Theme) {
    let area = f.area();
    let popup_h = 20.min(area.height.saturating_sub(4));
    let popup_area = centered_rect(70, popup_h, area);
    f.render_widget(Clear, popup_area);

    let dir_display = app.dialogs.file_browser.dir.to_string_lossy().to_string();
    let title = format!(" {} ", dir_display);

    let block = Block::default()
        .title(title)
        .title_bottom(" Up/Down:nav  Enter:open  Backspace:parent  Esc:cancel ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.popup_border));

    let inner = block.inner(popup_area);
    f.render_widget(block, popup_area);

    let visible_rows = inner.height as usize;
    let num_entries = app.dialogs.file_browser.entries.len();
    let cursor = app.dialogs.file_browser.cursor;

    // Calculate scroll offset to keep cursor visible
    let scroll = if cursor >= visible_rows {
        cursor - visible_rows + 1
    } else {
        0
    };

    let mut lines = Vec::new();

    if num_entries == 0 {
        lines.push(Line::from(Span::styled(
            "  (empty directory)",
            Style::default().fg(theme.status_hint),
        )));
    } else {
        for (i, entry) in app
            .dialogs
            .file_browser
            .entries
            .iter()
            .enumerate()
            .skip(scroll)
            .take(visible_rows)
        {
            let is_selected = i == cursor;
            let marker = if is_selected { "> " } else { "  " };

            let (icon, name_style) = if entry.is_dir {
                (
                    "/",
                    if is_selected {
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::Cyan)
                    },
                )
            } else {
                (
                    "",
                    if is_selected {
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.popup_text)
                    },
                )
            };

            let marker_style = if is_selected {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.status_hint)
            };

            lines.push(Line::from(vec![
                Span::styled(marker, marker_style),
                Span::styled(format!("{}{}", entry.name, icon), name_style),
            ]));
        }
    }

    let para = Paragraph::new(lines);
    f.render_widget(para, inner);
}

fn draw_recent_files(f: &mut Frame, app: &App, theme: &Theme) {
    let area = f.area();
    let count = app.recent_files.len();
    let popup_h = (count as u16 + 2).max(4).min(area.height.saturating_sub(4));
    let popup_area = centered_rect(60, popup_h, area);
    f.render_widget(Clear, popup_area);

    let block = Block::default()
        .title(" Recent Files ")
        .title_bottom(" Enter:open  Esc:cancel ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.popup_border));
    let inner = block.inner(popup_area);
    f.render_widget(block, popup_area);

    let mut lines = Vec::new();
    if count == 0 {
        lines.push(Line::from(Span::styled(
            "  (no recent files)",
            Style::default().fg(theme.status_hint),
        )));
    } else {
        for (i, path) in app.recent_files.iter().enumerate() {
            let is_selected = i == app.dialogs.recent_cursor;
            let display = path
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or_else(|| path.to_str().unwrap_or("?"));
            let dir_display = path.parent().and_then(|p| p.to_str()).unwrap_or("");
            let marker = if is_selected { "> " } else { "  " };
            let style = if is_selected {
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.popup_text)
            };
            let dim = Style::default().fg(theme.status_hint);
            let marker_style = if is_selected {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.status_hint)
            };
            lines.push(Line::from(vec![
                Span::styled(marker, marker_style),
                Span::styled(display.to_string(), style),
                Span::styled(format!("  {}", dir_display), dim),
            ]));
        }
    }

    let para = Paragraph::new(lines);
    f.render_widget(para, inner);
}

fn draw_port_selector(f: &mut Frame, app: &App, theme: &Theme) {
    let area = f.area();
    let popup_height =
        (app.dialogs.midi_port_list.len() as u16 + 2).min(area.height.saturating_sub(4));
    let popup_area = centered_rect(50, popup_height, area);

    // Clear the area behind the popup
    f.render_widget(Clear, popup_area);

    let items: Vec<ListItem> = app
        .dialogs
        .midi_port_list
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let style = if i == app.dialogs.midi_port_cursor {
                Style::default()
                    .fg(theme.popup_highlight_fg)
                    .bg(theme.popup_highlight_bg)
                    .add_modifier(Modifier::BOLD)
            } else if app.core.midi.port_name.as_deref() == Some(name) {
                Style::default().fg(theme.midi_connected)
            } else {
                Style::default().fg(theme.popup_text)
            };
            ListItem::new(format!(" {} ", name)).style(style)
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .title(" MIDI Output Port ")
            .title_bottom(" Enter:select  Esc:cancel ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border)),
    );

    f.render_widget(list, popup_area);
}

fn draw_pattern_matrix(f: &mut Frame, app: &App, area: Rect, theme: &Theme) {
    use ratatui::style::Color;

    let num_channels = app.core.song.channels;
    let ch_col_w: u16 = 5;
    let label_w: u16 = 15; // " 0: [00] x01 |"

    let block = Block::default()
        .title(" Pattern Matrix ")
        .title_bottom(" Enter:jump Ins:dup Del:rm +/-:pat [/]:rep ^N:new ^D:clone ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.popup_border));
    f.render_widget(block, area);

    let inner = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    );

    if inner.height < 2 || inner.width < 10 {
        return;
    }

    let buf = f.buffer_mut();
    let header_style = Style::default()
        .fg(theme.header_title)
        .add_modifier(Modifier::BOLD);
    let dim_style = Style::default().fg(theme.popup_text);

    // Header row: "Pos Pat  Rep | Ch1  Ch2  ..."
    let header_y = inner.y;
    let header_label = "Pos Pat  Rep |";
    write_str(buf, inner.x, header_y, inner, header_label, header_style);
    for ch in 0..num_channels {
        let col_x = inner.x + label_w + ch as u16 * ch_col_w;
        let name = app
            .core
            .channels
            .get(ch)
            .map(|c| &c.name)
            .filter(|n| !n.is_empty());
        let label = match name {
            Some(n) => format!("{:>4} ", n.chars().take(4).collect::<String>()),
            None => format!(" Ch{} ", ch + 1),
        };
        write_str(buf, col_x, header_y, inner, &label, header_style);
    }

    // Separator line
    let sep_y = inner.y + 1;
    if sep_y < inner.y + inner.height {
        for x in inner.x..inner.x + inner.width {
            buf[(x, sep_y)].set_char('-');
            buf[(x, sep_y)].set_style(dim_style);
        }
    }

    // Compute visible range with centered scrolling
    let data_height = (inner.height.saturating_sub(2)) as usize;
    let order_len = app.core.song.order.len();
    let half = data_height / 2;
    let scroll_offset = if order_len <= data_height || app.matrix_cursor <= half {
        0
    } else if app.matrix_cursor + half >= order_len {
        order_len.saturating_sub(data_height)
    } else {
        app.matrix_cursor - half
    };

    // Precompute: for each pattern, which channels have data?
    let pattern_channel_has_data: Vec<Vec<bool>> = app
        .core
        .song
        .patterns
        .iter()
        .map(|pat| {
            let mut channel_data = vec![false; pat.channels];
            for row in &pat.data {
                for (ch, cell) in row.iter().enumerate() {
                    if !cell.is_empty() {
                        channel_data[ch] = true;
                    }
                }
            }
            channel_data
        })
        .collect();

    // Draw order rows
    for vis_row in 0..data_height {
        let ord_idx = scroll_offset + vis_row;
        if ord_idx >= order_len {
            break;
        }
        let y = inner.y + 2 + vis_row as u16;
        if y >= inner.y + inner.height {
            break;
        }
        let pat_idx = app.core.song.order.get(ord_idx).copied().unwrap_or(0);
        let is_cursor = ord_idx == app.matrix_cursor;
        let is_playing = app.core.playing && ord_idx == app.current_order_position();

        // Row label: " 0: [00] x01 |"
        let repeat = app
            .core
            .song
            .order_repeats
            .get(ord_idx)
            .copied()
            .unwrap_or(1);
        let rep_str = if repeat == 0 {
            " -- ".to_string()
        } else {
            format!(" x{:<2}", repeat)
        };
        let label = format!("{:>2}: [{:02X}]{} |", ord_idx, pat_idx, rep_str);
        let label_style = if is_cursor {
            Style::default()
                .fg(theme.popup_highlight_fg)
                .bg(theme.popup_highlight_bg)
                .add_modifier(Modifier::BOLD)
        } else if is_playing {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            dim_style
        };
        write_str(buf, inner.x, y, inner, &label, label_style);

        // Channel cells: filled block vs dots
        let has_data = pattern_channel_has_data.get(pat_idx);
        for ch in 0..num_channels {
            let col_x = inner.x + label_w + ch as u16 * ch_col_w;
            let ch_has_data = has_data.and_then(|d| d.get(ch)).copied().unwrap_or(false);
            let (cell_text, cell_style) = if is_cursor {
                let text = if ch_has_data { "#### " } else { "  .  " };
                let style = Style::default()
                    .fg(theme.popup_highlight_fg)
                    .bg(theme.popup_highlight_bg)
                    .add_modifier(if ch_has_data {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    });
                (text, style)
            } else if ch_has_data {
                (
                    "#### ",
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                ("  .  ", Style::default().fg(theme.muted_dim))
            };
            write_str(buf, col_x, y, inner, cell_text, cell_style);
        }
    }
}

/// Write a string into the buffer, clipping to `bounds`.
fn write_str(
    buf: &mut ratatui::buffer::Buffer,
    x: u16,
    y: u16,
    bounds: Rect,
    s: &str,
    style: Style,
) {
    for (i, c) in s.chars().enumerate() {
        let cx = x + i as u16;
        if cx < bounds.x + bounds.width && y < bounds.y + bounds.height {
            buf[(cx, y)].set_char(c);
            buf[(cx, y)].set_style(style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::make_app;
    use crate::app::SettingsField;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    /// Render the whole screen, then crop to the popup's box-drawing frame.
    /// Cropping keeps these snapshots from breaking when the pattern grid or
    /// status bar changes underneath the dialog.
    fn popup_snapshot(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buf = terminal.backend().buffer().clone();

        let mut lines = Vec::new();
        for y in 0..buf.area.height {
            // Indexed by character, not byte: the box-drawing glyphs are
            // multi-byte and slicing a String by byte lands mid-character.
            let row: Vec<char> = (0..buf.area.width)
                .flat_map(|x| buf[(x, y)].symbol().chars().collect::<Vec<_>>())
                .collect();
            let start = row
                .iter()
                .position(|c| "\u{250c}\u{2502}\u{2514}".contains(*c));
            let end = row
                .iter()
                .rposition(|c| "\u{2510}\u{2502}\u{2518}".contains(*c));
            if let (Some(s), Some(e)) = (start, end) {
                if e > s {
                    lines.push(row[s..=e].iter().collect::<String>());
                }
            }
        }
        lines.join("\n")
    }

    /// [`popup_snapshot`] with the box-drawing characters as ASCII, so the
    /// expected text in a test is plain.
    fn ascii_popup(app: &App) -> String {
        popup_snapshot(app)
            .chars()
            .map(|c| match c {
                '\u{250c}' | '\u{2510}' | '\u{2514}' | '\u{2518}' => '+',
                '\u{2500}' => '-',
                '\u{2502}' => '|',
                c => c,
            })
            .collect()
    }

    #[test]
    fn the_quit_prompt_renders() {
        let mut app = make_app();
        app.mode = Mode::QuitConfirm;
        let expected = "\
+ Quit Confirmation -----------------------+
|                                          |
|  Unsaved changes! Quit without saving?   |
|  [Y] Quit  [S] Save & Quit  [Any] Cancel |
+------------------------------------------+";
        assert_eq!(ascii_popup(&app), expected);
    }

    #[test]
    fn the_synth_editor_renders_every_field_and_its_keys() {
        let mut app = make_app();
        app.core.instruments[1].kind = rtrack_core::InstrumentKind::Synth(
            rtrack_core::audio::synth::SynthParams::from_patch(0),
        );
        app.dialogs.synth_editor_slot = 1;
        app.mode = Mode::SynthEditor;
        let expected = "\
+ Synth Editor - 01 --- ------------------------------+
|                                                     |
|> Waveform      0 (Saw)                              |
|  Attack        0.005s                               |
|  Decay         0.100s                               |
|  Sustain       0.70                                 |
|  Release       0.150s                               |
|  Drive         off                                  |
|  Filter Type   LP                                   |
|  Filter Cut    4.0x                                 |
|  Filter Res    0.30                                 |
|  Filter Env    2.0 oct                              |
|  Detune        8.0 cents                            |
|  Sub Osc       0.00                                 |
|  FM Ratio      0.0                                  |
|  FM Index      0.0                                  |
|  Pulse Width   0.25                                 |
|                                                     |
|  Tab: next  Up/Down: +/-1  Left/Right: +/-10        |
|  Del: clear  Esc: close                             |
+-----------------------------------------------------+";
        assert_eq!(ascii_popup(&app), expected);
    }

    #[test]
    fn the_instrument_list_renders_names_kinds_and_keys() {
        let mut app = make_app();
        app.core.instruments[1].kind = rtrack_core::InstrumentKind::Synth(
            rtrack_core::audio::synth::SynthParams::from_patch(0),
        );
        app.core.instruments[1].name = "lead".into();
        app.open_instrument_list();
        let shot = ascii_popup(&app);
        let lines: Vec<&str> = shot.lines().collect();
        assert_eq!(
            lines[..3],
            [
                "+ Instruments -----------------------------------+",
                "| 00 ---                                         |",
                "| 01 lead [Saw]                                  |"
            ]
        );
        assert_eq!(
            lines.last(),
            Some(&"+ Esc:close  Type:name  Enter:sample  Tab:synth -+")
        );
    }

    #[test]
    fn the_phrase_list_renders_with_its_whole_key_line() {
        use rtrack_core::tracker::PhraseTiming;
        let mut app = make_app();
        let p = app.core.song.add_phrase(8);
        app.core.song.phrases[p].name = "bass".into();
        app.core.song.link_column(0, 0, p, PhraseTiming::Aligned);
        app.open_phrase_list();
        let shot = ascii_popup(&app);
        let lines: Vec<&str> = shot.lines().collect();
        assert_eq!(
            lines[..2],
            [
                "+ Phrases -------------------------------------------------+",
                "| 00 bass  8 rows, 1 uses                                  |"
            ]
        );
        assert_eq!(
            lines.last(),
            Some(&"+ Esc:close Type:name ^<>:length Del:delete Enter:link ----+")
        );
    }

    #[test]
    fn the_table_editor_renders_a_new_table_with_its_whole_key_line() {
        let mut app = make_app();
        app.open_table_editor(Some(1));
        let shot = ascii_popup(&app);
        let lines: Vec<&str> = shot.lines().collect();
        assert_eq!(
            lines[..4],
            [
                "+ Table 01 --------------------------------------+",
                "|  Not created yet: editing creates it           |",
                "|      pitch  vol  effect                        |",
                "|   0    +0   --   -----                         |"
            ]
        );
        assert_eq!(
            lines.last(),
            Some(&"+ +/-:adjust ^<>:rows []:ticks l:loop =:fx Esc --+")
        );
    }

    #[test]
    fn the_pattern_grid_renders_a_cell() {
        use rtrack_core::tracker::{Cell, Note, NoteValue};
        let mut app = make_app();
        app.core.song.set_cell(
            0,
            0,
            0,
            Cell {
                note: Some(Note::On {
                    value: NoteValue::C,
                    octave: 4,
                }),
                instrument: Some(1),
                volume: Some(0x40),
                ..Cell::default()
            },
        );
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let line = |y: u16| (0..100).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert_eq!(line(2), "    | 1          [---]   | 2          [---]   | 3          [---]   | 4          [---]               ");
        assert_eq!(line(3), "00  | C-4  01  40  ----- | ---  --  --  ----- | ---  --  --  ----- | ---  --  --  -----             ");
        assert_eq!(line(4), "01  | ---  --  --  ----- | ---  --  --  ----- | ---  --  --  ----- | ---  --  --  -----             ");
    }

    #[test]
    fn a_long_status_message_does_not_hide_the_field_hint() {
        use rtrack_core::editor::SubColumn;
        use rtrack_core::tracker::{Cell, Fx, FxCmd};
        let mut app = make_app();
        app.core.song.set_cell(
            0,
            0,
            0,
            Cell {
                fx: [Some(Fx::new(FxCmd::VolSlide, 0x0F)), None],
                ..Cell::default()
            },
        );
        app.cursor_sub = SubColumn::Effect;
        app.status_message = Some("x".repeat(200));
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let last: String = (0..100).map(|x| buf[(x, 31)].symbol()).collect();
        let hint = format!(
            " 1 Effect 1: VSL0F volume down 15 per tick, {} per row ",
            15 * (app.core.song.speed as u32 - 1)
        );
        assert!(last.ends_with(&hint), "{last:?}");
        assert!(last.contains("xxx"), "{last:?}");
    }

    #[test]
    fn wrap_breaks_between_words_and_splits_only_overlong_ones() {
        assert_eq!(wrap("aa bb cc", 5), ["aa bb", "cc"]);
        assert_eq!(wrap("aa bb", 5), ["aa bb"]);
        assert_eq!(wrap("abcdefg hi", 3), ["abc", "def", "g", "hi"]);
        assert_eq!(wrap("", 5), [""]);
        // Width is display columns, not bytes.
        assert_eq!(wrap("\u{e9}\u{e9} x", 4), ["\u{e9}\u{e9} x"]);
    }

    #[test]
    fn question_mark_explains_the_field_under_the_cursor() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use rtrack_core::editor::SubColumn;
        use rtrack_core::tracker::{Cell, Fx, FxCmd};
        let mut app = make_app();
        app.core.song.set_cell(
            0,
            0,
            0,
            Cell {
                fx: [Some(Fx::new(FxCmd::VolSlide, 0x0F)), None],
                ..Cell::default()
            },
        );
        app.cursor_sub = SubColumn::Effect;
        app.mode = Mode::Normal;
        app.handle_key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::SHIFT));
        assert_eq!(app.mode, Mode::FieldHelp);

        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let screen: String = (0..32)
            .map(|y| (0..100).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(screen.contains("VSL0F volume down 15 per tick"), "{screen}");
        assert!(screen.contains("VSLxy volume slide: up x, down y per tick"));
        assert!(screen.contains("Changes the track's volume"));
        // The popup is exactly tall enough for the whole wrapped text: the
        // last line is directly above the bottom border.
        let rows: Vec<&str> = screen.lines().collect();
        let last = rows.iter().position(|r| r.contains("written.")).unwrap();
        assert!(rows[last + 1].contains('\u{2514}'), "{screen}");

        app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn no_help_line_is_cut_on_a_wide_terminal() {
        let theme = theme::Theme::dark();
        let lines = build_help_lines(&theme);
        let widest = lines.iter().map(|l| l.width()).max().unwrap();
        let mut app = make_app();
        app.mode = Mode::Help;
        let mut terminal = Terminal::new(TestBackend::new(140, 200)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let screen: String = (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        assert!(
            widest + 2 <= 136,
            "the help is wider than this test's terminal"
        );
        for line in &lines {
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            assert!(screen.contains(text.trim_end()), "cut: {text:?}");
        }
    }

    #[test]
    fn an_empty_sample_slot_names_real_ways_to_load_one() {
        let mut app = make_app();
        app.core.instruments[0].kind = rtrack_core::InstrumentKind::sample(0);
        app.open_sample_editor();
        let shot = ascii_popup(&app);
        assert!(
            shot.contains(":load") && shot.contains("--sample <slot>:<file>"),
            "{shot}"
        );
    }

    #[test]
    fn a_channel_name_with_a_multibyte_char_at_the_cut_draws() {
        let mut app = make_app();
        // Sharp s spans bytes 3-4, where the four-char label is cut.
        app.core.channels[0].name = "Ha\u{df}s".to_string();
        app.mode = crate::app::Mode::PatternMatrix;
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
    }

    #[test]
    fn a_sample_name_with_a_multibyte_char_at_the_cut_draws() {
        let mut app = make_app();
        let wav = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("examples/data/amen.wav");
        let bank = std::sync::Arc::make_mut(&mut app.core.sample_bank);
        bank.load(0, &wav).unwrap();
        let mut sample = bank.get(0).unwrap().clone();
        // The panel cuts at 20 bytes; the sharp s spans bytes 19-20.
        sample.name = format!("{}\u{df}", "a".repeat(19));
        bank.samples[0] = Some(std::sync::Arc::new(sample));
        app.core.instruments[0].kind = rtrack_core::InstrumentKind::sample(0);
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal
            .draw(|f| sample_editor::draw_sample_panel(f, &app, f.area()))
            .unwrap();
    }

    /// A as in aligned: `[P..]` read as a pattern number from the order list.
    #[test]
    fn a_linked_track_header_tags_its_phrase_by_timing() {
        use rtrack_core::tracker::PhraseTiming;
        let mut app = make_app();
        app.core.song.add_phrase(4);
        app.core.song.link_column(0, 0, 0, PhraseTiming::Aligned);
        app.core.song.link_column(0, 1, 0, PhraseTiming::Running);
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let screen: String = (0..buf.area.height)
            .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
            .map(|(x, y)| buf[(x, y)].symbol().to_string())
            .collect();
        assert!(
            screen.contains("[A00]") && screen.contains("[R00]"),
            "{screen}"
        );
    }

    /// The header's first line at `width` columns.
    fn header_at(app: &App, width: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, 2)).unwrap();
        terminal
            .draw(|f| draw_header(f, app, f.area(), &theme::Theme::dark()))
            .unwrap();
        let buf = terminal.backend().buffer().clone();
        (0..width).map(|x| buf[(x, 0)].symbol()).collect::<String>()
    }

    #[test]
    fn a_wide_header_shows_everything() {
        let app = make_app();
        let line = header_at(&app, 100);
        assert!(line.starts_with(" rtrack  Untitled  120bpm"), "{line:?}");
        for part in ["00:00:00", "P:00/00", "Oct:4", "Stp:1", "Ch:1/4"] {
            assert!(line.contains(part), "{part} missing: {line:?}");
        }
    }

    #[test]
    fn a_narrow_header_keeps_tempo_position_and_track() {
        let mut app = make_app();
        app.core.song.title = "A very long song title that cannot fit".into();
        for width in [60, 40, 30] {
            let line = header_at(&app, width);
            for part in ["bpm", "P:00/00", "Ch:1/4"] {
                assert!(line.contains(part), "{part} missing at {width}: {line:?}");
            }
            assert!(!line.contains("rtrack"), "the label goes first: {line:?}");
        }
        let line = header_at(&app, 40);
        assert!(line.contains("..."), "the title is shortened: {line:?}");
    }

    #[test]
    fn a_multibyte_title_shortens_cleanly() {
        let mut app = make_app();
        app.core.song.title = "\u{30C6}\u{30B9}\u{30C8}\u{66F2}\u{306E}\u{540D}\u{524D}".repeat(4);
        for width in [20, 34, 50] {
            header_at(&app, width);
        }
    }

    #[test]
    fn a_linked_tracks_gutter_marks_each_repetition() {
        use rtrack_core::tracker::PhraseTiming;
        let mut app = make_app();
        app.core.song.add_phrase(3);
        app.core.song.link_column(0, 1, 0, PhraseTiming::Aligned);
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let lines: Vec<String> = (0..buf.area.height)
            .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect())
            .collect();
        // Rows 00-07: the separator before track 2 is the gutter.
        let gutter: String = (0..8)
            .map(|r| {
                let line = lines
                    .iter()
                    .find(|l| l.trim_start().starts_with(&format!("{r:02X} ")))
                    .unwrap_or_else(|| panic!("row {r:02X} not drawn"));
                let seps: Vec<char> = line
                    .char_indices()
                    .filter(|&(_, c)| c == '|' || c == '+')
                    .map(|(_, c)| c)
                    .collect();
                seps[1]
            })
            .collect();
        assert_eq!(gutter, "+||+||+|", "{}", lines.join("\n"));
    }

    #[test]
    fn the_phrase_view_draws_one_column_named_for_the_phrase() {
        let mut app = make_app();
        let p = app.core.song.add_phrase(3);
        app.core.song.phrases[p].name = "riff".into();
        app.core.song.phrases[p].rows[2].volume = Some(0x42);
        app.cursor_channel = 2;
        app.open_phrase_view(Some(p));

        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let screen: String = (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        for text in ["Phrase:00/00 3 rows, 0 uses", "riff", "[PHR]", "42"] {
            assert!(screen.contains(text), "{text} missing:\n{screen}");
        }
        assert!(
            screen
                .lines()
                .any(|l| l.trim_end() == "02  | ---  --  42  -----"),
            "one column, no other track:\n{screen}"
        );
    }

    #[test]
    fn the_sample_editor_shows_every_row_down_to_its_key_help() {
        let mut app = make_app();
        let mut bank = rtrack_core::sample::SampleBank::new();
        bank.samples[0] = Some(std::sync::Arc::new(rtrack_core::sample::Sample {
            name: "s".into(),
            data: vec![[0.0, 0.0]; 1000].into(),
            sample_rate: 44100.0,
            base_note: 60,
            trim_start: 0,
            trim_end: 0,
            loop_enabled: false,
            loop_mode: Default::default(),
            loop_start: 0,
            loop_end: 0,
            source_path: None,
            sliced_from: None,
        }));
        app.core.sample_bank = std::sync::Arc::new(bank);
        app.core.instruments[0].kind = rtrack_core::InstrumentKind::sample(0);
        app.open_sample_editor();
        let shot = popup_snapshot(&app);
        for row in ["Resonance", "[Transient]", "Tab: next field"] {
            assert!(shot.contains(row), "{row} missing:\n{shot}");
        }
    }

    #[test]
    fn the_song_settings_dialog_renders_every_field() {
        let mut app = make_app();
        app.open_song_settings();

        let expected = "\
┌ Song Settings ─────────────────────────┐
│  Title         Untitled_               │
│  BPM           120                     │
│  Speed         6                       │
│  Channels      4                       │
│  Rows          64                      │
│  Beat Hilight  4                       │
│  Bar Hilight   16                      │
│  Groove        off                     │
│  Scale         off                     │
│  Steps         degrees                 │
│                                        │
│                                        │
└ Tab:next  Enter/Esc:close ─────────────┘";
        assert_eq!(popup_snapshot(&app), expected);
    }

    #[test]
    fn the_scale_row_shows_the_songs_scale() {
        use rtrack_core::theory::{Scale, ScaleSetting};
        use rtrack_core::tracker::NoteValue;

        let mut app = make_app();
        app.core.song.scale = Some(ScaleSetting::new(NoteValue::D, Scale::Dorian));
        app.open_song_settings();

        let snapshot = popup_snapshot(&app);
        assert!(
            snapshot.contains("│  Scale         D dorian                │"),
            "scale row missing from:\n{snapshot}"
        );
    }

    #[test]
    fn the_active_field_shows_the_edit_cursor() {
        let mut app = make_app();
        app.open_song_settings();
        app.dialogs.settings_field = SettingsField::Scale;
        app.dialogs.settings_edit_buf = "c minor".to_string();

        let snapshot = popup_snapshot(&app);
        assert!(
            snapshot.contains("│  Scale         c minor_                │"),
            "edit buffer not shown on the active row:\n{snapshot}"
        );
        assert!(
            snapshot.contains("│  Title         Untitled                │"),
            "inactive rows should show the value without a cursor:\n{snapshot}"
        );
    }
}
