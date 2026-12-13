use std::io;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use crossterm::{
    event::{self, DisableMouseCapture, EnableMouseCapture, Event},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};

use rtrack_tui::app::App;
use rtrack_tui::tui;

#[derive(Parser)]
#[command(name = "rtrack", version, about = "A TUI music tracker")]
struct Cli {
    /// Song file to open (.rtrk or .mid)
    file: Option<PathBuf>,

    /// SoundFont file for built-in audio engine
    #[arg(long)]
    sf2: Option<PathBuf>,

    /// Load a sample file into a slot: --sample 0:kick.wav --sample 1:snare.wav
    #[arg(long = "sample", value_name = "SLOT:FILE")]
    samples: Vec<String>,

    /// Load samples from a directory (files named `<slot>-<name>`.wav/.aiff)
    #[arg(long = "sample-dir", value_name = "DIR")]
    sample_dir: Option<PathBuf>,

    /// Play the song headless (no TUI) and exit when done
    #[arg(long)]
    play: bool,

    /// Number of times to loop in headless mode (default: 1, 0 = infinite)
    #[arg(long, default_value = "1")]
    loops: u32,

    /// Render a song to an audio file offline (no real-time playback).
    /// Requires --output to specify the destination file.
    #[arg(long)]
    render: bool,

    /// Output file path for --render (format detected from extension: .wav or .flac)
    #[arg(long, short)]
    output: Option<PathBuf>,

    /// How much of the song --render writes: a loop count (2) or seconds (90s)
    #[arg(long, default_value = "1")]
    length: rtrack_core::engine::ExportLength,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let (config, config_warnings) = rtrack_core::config::load_config_verbose();
    for warning in &config_warnings {
        eprintln!("Config warning: {}", warning);
    }

    // CLI args take precedence over config file
    let sf2 = cli.sf2.or(config.sf2);
    let sample_dir = cli.sample_dir.or(config.sample_dir);

    if cli.render {
        if cli.file.is_none() {
            eprintln!("Error: --render requires a song file");
            std::process::exit(1);
        }
        if cli.output.is_none() {
            eprintln!("Error: --render requires --output <path.wav|path.flac>");
            std::process::exit(1);
        }
        let result = run_render(
            cli.file,
            sf2.clone(),
            cli.samples,
            sample_dir.clone(),
            cli.output.unwrap(),
            cli.length,
        );
        if let Err(e) = result {
            eprintln!("Error: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }

    if cli.play {
        if cli.file.is_none() {
            eprintln!("Error: --play requires a song file");
            std::process::exit(1);
        }
        let result = run_headless(
            cli.file,
            sf2.clone(),
            cli.samples,
            sample_dir.clone(),
            cli.loops,
        );
        if let Err(e) = result {
            eprintln!("Error: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }

    // Setup terminal. Install the panic hook first: a panic after raw mode is
    // enabled would otherwise leave the terminal unusable and print its
    // message onto the alternate screen, where nobody can read it.
    install_panic_hook();
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run_app(&mut terminal, cli.file, sf2, cli.samples, sample_dir);

    // Restore terminal
    restore_terminal();
    terminal.show_cursor()?;

    if let Err(e) = result {
        eprintln!("Error: {}", e);
    }

    Ok(())
}

/// Put the terminal back into a usable state. Safe to call more than once and
/// from a panic handler, so every error is deliberately ignored.
fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
}

/// Restore the terminal before the default panic handler prints anything.
/// Without this a panic inside the draw loop leaves the shell in raw mode on
/// the alternate screen, with the backtrace written to a screen the user
/// never sees.
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        default_hook(info);
    }));
}

/// Build the app, returning it with any problem starting audio: no engine at
/// all, or an engine without the configured SoundFont. With `headless`, a song
/// that fails to load is an error, since no screen would show the failure.
fn setup_app(
    sf2_path: Option<PathBuf>,
    samples: Vec<String>,
    sample_dir: Option<PathBuf>,
    file: Option<PathBuf>,
    headless: bool,
) -> Result<(App, Option<String>)> {
    let mut app = App::new();

    let audio_problem =
        match rtrack_core::audio::AudioEngine::new_with_sf2_fallback(sf2_path.as_deref()) {
            Ok((engine, sf2_warning)) => {
                app.status_message = Some(engine.device_description().to_string());
                app.core.audio = Some(engine);
                sf2_warning
            }
            Err(e) => Some(format!("No audio: {e:#}")),
        };

    // Load song file first, since it resets sample bank and instruments
    if let Some(path) = file {
        if headless {
            if let Some(note) = app.load_headless(path)? {
                eprintln!("{note}");
            }
        } else if path.extension().is_some_and(|e| e == "mid" || e == "midi") {
            app.import_midi_file(path);
        } else {
            app.load_file(path);
        }
    }

    // Load samples after file so they aren't wiped by load_file
    let dirty = app.core.dirty;
    for spec in &samples {
        if let Some((slot_str, file_str)) = spec.split_once(':') {
            if let Ok(slot) = slot_str.parse::<usize>() {
                app.load_sample(slot, PathBuf::from(file_str));
            }
        }
    }

    if let Some(dir) = sample_dir {
        app.load_sample_directory(&dir);
    }

    // Command-line loads set up the session; they are not edits to undo.
    app.core.cancel_edit();
    app.core.history.clear();
    app.core.dirty = dirty;

    // Last, so a load message does not replace it before anyone reads it.
    if let Some(problem) = &audio_problem {
        app.status_message = Some(problem.clone());
    }

    Ok((app, audio_problem))
}

fn run_render(
    file: Option<PathBuf>,
    sf2_path: Option<PathBuf>,
    samples: Vec<String>,
    sample_dir: Option<PathBuf>,
    output: PathBuf,
    length: rtrack_core::engine::ExportLength,
) -> Result<()> {
    // Offline rendering does not use the audio device, but it plays the
    // SoundFont as live playback would.
    let sound_font = sf2_path
        .as_deref()
        .map(rtrack_core::audio::load_sound_font)
        .transpose()?;
    let (app, _) = setup_app(sf2_path, samples, sample_dir, file, true)?;
    let sound_font = sound_font.or_else(|| app.core.sound_font().cloned());

    let ext = output
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let title = &app.core.song.title;
    let bpm = app.core.song.bpm;
    let order_len = app.core.song.order.len();
    eprintln!(
        "Rendering: \"{}\" ({} BPM, {} patterns in order) -> {}",
        title,
        bpm,
        order_len,
        output.display()
    );

    let sample_rate = app.core.export_sample_rate();

    match ext.as_str() {
        "wav" => {
            rtrack_core::sample::export::render_to_wav(
                &output,
                &app.core.song,
                &app.core.sample_bank,
                &app.core.instruments,
                sound_font.as_ref(),
                &app.core.channels,
                &app.core.send_bus_params,
                sample_rate,
                length,
            )?;
        }
        "flac" => {
            rtrack_core::sample::export::render_to_flac(
                &output,
                &app.core.song,
                &app.core.sample_bank,
                &app.core.instruments,
                sound_font.as_ref(),
                &app.core.channels,
                &app.core.send_bus_params,
                sample_rate,
                length,
            )?;
        }
        _ => {
            anyhow::bail!("Unsupported output format \".{}\". Use .wav or .flac", ext);
        }
    }

    eprintln!("Done.");
    Ok(())
}

fn run_headless(
    file: Option<PathBuf>,
    sf2_path: Option<PathBuf>,
    samples: Vec<String>,
    sample_dir: Option<PathBuf>,
    loops: u32,
) -> Result<()> {
    let (mut app, audio_problem) = setup_app(sf2_path, samples, sample_dir, file, true)?;
    // No TUI screen in this mode, so stderr is safe and the only place to say.
    if let Some(problem) = audio_problem {
        eprintln!("{problem}");
    }

    let title = app.core.song.title.clone();
    let order_len = app.core.song.order.len();
    let bpm = app.core.song.bpm;
    eprintln!(
        "Playing: \"{}\" ({} BPM, {} patterns in order)",
        title, bpm, order_len
    );
    if loops == 0 {
        eprintln!("Looping: infinite (Ctrl+C to stop)");
    } else {
        eprintln!("Looping: {} time(s)", loops);
    }

    app.play();

    loop {
        app.tick_playback();

        if loops > 0 && app.core.engine.generation >= loops {
            break;
        }

        // Sleep to match real-time playback
        std::thread::sleep(Duration::from_millis(1));
    }

    app.core.stop();
    eprintln!("Done.");
    Ok(())
}

fn run_app(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    file: Option<PathBuf>,
    sf2_path: Option<PathBuf>,
    samples: Vec<String>,
    sample_dir: Option<PathBuf>,
) -> Result<()> {
    let (mut app, _) = setup_app(sf2_path, samples, sample_dir, file, false)?;

    loop {
        terminal.draw(|f| tui::draw(f, &app))?;

        // Poll with a short timeout so we can tick playback
        let timeout = if app.core.is_playing() {
            Duration::from_millis(5)
        } else {
            Duration::from_millis(50)
        };

        if event::poll(timeout)? {
            match event::read()? {
                Event::Key(key) => app.handle_key(key),
                Event::Mouse(mouse) => {
                    // Pattern editor starts at y=3 (header height), x=7 (order sidebar)
                    app.handle_mouse(mouse, 3, 7);
                }
                _ => {}
            }
        }

        app.core.sync_link();
        app.poll_midi_input();

        if app.core.is_playing() {
            app.tick_playback();
        }

        app.report_audio_errors();
        app.core.expire_preview_note();
        app.vis.update(&mut app.core.audio);
        app.auto_save();

        if app.should_quit {
            app.core.stop();
            app.core.cleanup_autosave();
            break;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_flag_prints_the_crate_version() {
        let Err(err) = Cli::try_parse_from(["rtrack", "--version"]) else {
            panic!("--version should stop parsing");
        };
        assert_eq!(err.kind(), clap::error::ErrorKind::DisplayVersion);
        assert_eq!(
            err.to_string().trim(),
            format!("rtrack {}", env!("CARGO_PKG_VERSION"))
        );
    }
}
