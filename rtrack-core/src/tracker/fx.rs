//! Named effect commands: the G8 cell format (`docs/dev/g4-g8-format.md`).
//!
//! A command is three characters and a two-digit hex parameter, written as
//! one string in `.rtrk`: `"PVB44"`. MIDI CC carries its controller in the
//! command, `C07`, so the instrument column no longer has to hold it.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::constants::*;

/// An effect command, without its parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxCmd {
    Arp,
    PitchUp,
    PitchDown,
    PitchSlide,
    Vibrato,
    VolSlide,
    Delay,
    Chance,
    Random,
    Offset,
    Jump,
    Break,
    Program,
    Ticks,
    Tempo,
    /// Play table `xx` for the row's note, or restart it on the sounding one.
    Table,
    /// Instrument cutoff, resonance and drive, relative to the instrument.
    Cutoff,
    Resonance,
    Drive,
    /// Add notes `x` and `y` steps above the row's note.
    Chord,
    /// End the track's note `xx` ticks after the row starts.
    Kill,
    /// Retrigger the note every `y` ticks, `x * 8` velocity steps quieter
    /// each time.
    Retrig,
    /// Set the track's pan: `00` left, `80` centre, `FF` right.
    Pan,
    /// Detune the track by `(xx - 80) / 128` semitones.
    Detune,
    /// MIDI CC to the controller it holds.
    Cc(u8),
}

/// Every command with a fixed name, paired with it. `Cc` is spelled `Cnn`.
///
/// No name may match `C[0-9A-F]{2}`, which `Cc` uses.
const NAMES: [(FxCmd, &str); 24] = [
    (FxCmd::Arp, "ARP"),
    (FxCmd::PitchUp, "PUP"),
    (FxCmd::PitchDown, "PDN"),
    (FxCmd::PitchSlide, "PSL"),
    (FxCmd::Vibrato, "PVB"),
    (FxCmd::VolSlide, "VSL"),
    (FxCmd::Delay, "DEL"),
    (FxCmd::Chance, "CHA"),
    (FxCmd::Random, "RND"),
    (FxCmd::Offset, "OFS"),
    (FxCmd::Jump, "JMP"),
    (FxCmd::Break, "BRK"),
    (FxCmd::Program, "PRG"),
    (FxCmd::Ticks, "TIC"),
    (FxCmd::Tempo, "TPO"),
    (FxCmd::Table, "TBL"),
    (FxCmd::Cutoff, "CUT"),
    (FxCmd::Resonance, "RES"),
    (FxCmd::Drive, "DRV"),
    (FxCmd::Chord, "CHD"),
    (FxCmd::Kill, "KIL"),
    (FxCmd::Retrig, "RET"),
    (FxCmd::Pan, "PAN"),
    (FxCmd::Detune, "DET"),
];

impl FxCmd {
    /// What the command does, in a line: the help panel's syntax line.
    pub fn summary(self) -> &'static str {
        match self {
            Self::Arp => "arpeggio: note, +x, +y steps",
            Self::PitchUp => "bend pitch up xx/16 semitone per tick",
            Self::PitchDown => "bend pitch down xx/16 semitone per tick",
            Self::PitchSlide => "slide to the row's note at xx/16 per tick",
            Self::Vibrato => "vibrato: speed x, depth y",
            Self::VolSlide => "volume slide: up x, down y per tick",
            Self::Delay => "delay the note by xx ticks",
            Self::Chance => "play the note with probability xx/255",
            Self::Random => "repeat last continuous effect, varied by +/-xx",
            Self::Offset => "start the sample xx/256 into its span",
            Self::Jump => "jump to order position xx",
            Self::Break => "break to row xx of the next position",
            Self::Program => "program change xx",
            Self::Ticks => "ticks per row",
            Self::Tempo => "tempo in BPM",
            Self::Table => "run table xx with the note",
            Self::Cutoff => "instrument cutoff: 80 is its own",
            Self::Resonance => "instrument resonance: 80 is its own",
            Self::Drive => "instrument drive: 80 is its own",
            Self::Chord => "chord: add notes x and y steps up",
            Self::Kill => "end the note after xx ticks",
            Self::Retrig => "retrigger every y ticks, x*8 quieter each",
            Self::Pan => "pan: 00 left, 80 centre, FF right",
            Self::Detune => "detune (xx-80)/128 semitone: 80 is none",
            Self::Cc(_) => "send MIDI CC value xx",
        }
    }

    /// What the command does, at more length than [`Self::summary`], for
    /// the help panel. Kept in step with the README's effect reference.
    pub fn help(self) -> &'static str {
        match self {
            Self::Arp => "Cycles the note through three pitches, one per tick: the note, +x steps, +y steps. Steps are semitones, or scale degrees with a scale and Steps on. ARP00 does nothing. Runs on its row only.",
            Self::PitchUp => "Bends the pitch up by xx/16 semitone on each tick after the first. 10 is one semitone per tick. Runs on its row only; the bend stays until the next note.",
            Self::PitchDown => "Bends the pitch down by xx/16 semitone on each tick after the first. 10 is one semitone per tick. Runs on its row only; the bend stays until the next note.",
            Self::PitchSlide => "Glides from the sounding note toward this row's note at xx/16 semitone per tick. The row's note sets the target and is not retriggered. PSL00 does not continue an earlier slide.",
            Self::Vibrato => "Swings the pitch up and down. x sets the speed: one cycle takes 64/x ticks. y sets the depth: up to y/16 semitone either way. Each effect column keeps its own phase.",
            Self::VolSlide => "Changes the track's volume on each tick after the first: up by x, down by y. One row at speed 6 moves it 5 times. The volume stays within 00-7F. The next note resets it to the last volume written.",
            Self::Delay => "Triggers the row's note xx ticks into the row instead of on its first tick. A delay of the speed or more skips the note.",
            Self::Chance => "Plays the row's note with probability xx/255. 00 never plays it; FF always does. The draw is the same on every playback, so a render matches the editor.",
            Self::Random => "Repeats the last continuous effect in this column, its parameter moved by up to xx either way. Continuous effects: ARP, PUP, PDN, PVB, VSL, CUT, RES, DRV, RET and DET. Does nothing if the column has run none.",
            Self::Offset => "Starts the row's sample note xx/256 into its trimmed span: 00 at the start, 80 halfway. Needs a note on the row. Samples only.",
            Self::Jump => "After this row, playback continues at order position xx.",
            Self::Break => "After this row, playback moves to the next order position, at row xx.",
            Self::Program => "Changes the track's program to xx: a built-in synth patch, a SoundFont preset, or a MIDI program change.",
            Self::Ticks => "Sets the speed to xx ticks per row, from this row on. Fewer ticks play rows faster, and give slides fewer steps per row. 00 does nothing.",
            Self::Tempo => "Sets the tempo to xx BPM, from this row on. The value is hex: 78 is 120 BPM. 00 does nothing.",
            Self::Table => "Runs table xx under the row's note, in place of the instrument's own table. With no note on the row, restarts it on the sounding note.",
            Self::Cutoff => "Moves the instrument's filter cutoff by (xx-80)/32 octaves: 80 is its own, 00 is 4 octaves down. Lasts until the next CUT or a note of another instrument. Built-in synth and samples only.",
            Self::Resonance => "Moves the instrument's filter resonance. 80 is its own; 00 and FF move it by the whole range. Lasts until the next RES or a note of another instrument. Built-in synth and samples only.",
            Self::Drive => "Scales the instrument's drive by 2^((xx-80)/32). 80 is its own. Lasts until the next DRV or a note of another instrument. Built-in synth and samples only.",
            Self::Chord => "Adds notes x and y steps above the row's note, counted as ARP counts them. 0 adds none. A CHD in the other column adds two more. Needs a note on its row.",
            Self::Kill => "Ends the note xx ticks after its row starts. The count carries into later rows. A new note or a note-off cancels it.",
            Self::Retrig => "Replays the note every y ticks for the rest of the row, x*8 velocity steps quieter each time. RET03 is a roll; RET22 a fading one. The drop lasts until the next note. y = 0 does nothing.",
            Self::Pan => "Pans the track: 00 left, 80 centre, FF right. Lasts until the next PAN. Reaches the built-in synth, samples, a SoundFont and MIDI out as CC 10.",
            Self::Detune => "Detunes the track by (xx-80)/128 semitones, up to one semitone either way. 80 is none. Lasts until the next DET.",
            Self::Cc(_) => "Sends MIDI control change nn, written in hex in the command, with value xx. It goes to MIDI out and to the SoundFont on the track's channel. Common controllers: 07 volume, 0A pan, 40 sustain, 4A brightness.",
        }
    }

    /// The command with its parameter's letters: `VSLxy`, `JMPxx`, `Cnnxx`.
    pub fn template(self) -> String {
        let param = match self {
            Self::Arp | Self::Vibrato | Self::VolSlide | Self::Chord | Self::Retrig => "xy",
            _ => "xx",
        };
        match self {
            Self::Cc(_) => format!("Cnn{param}"),
            cmd => format!("{}{param}", cmd.name()),
        }
    }

    /// The three-character name shown in the effect column.
    pub fn name(self) -> String {
        match self {
            Self::Cc(controller) => format!("C{controller:02X}"),
            cmd => NAMES
                .iter()
                .find(|(c, _)| *c == cmd)
                .map(|(_, n)| (*n).to_string())
                .unwrap_or_default(),
        }
    }

    /// Parse a three-character name. Case-insensitive.
    pub fn from_name(name: &str) -> Option<Self> {
        let upper = name.to_ascii_uppercase();
        if let Some((cmd, _)) = NAMES.iter().find(|(_, n)| *n == upper) {
            return Some(*cmd);
        }
        let hex = upper.strip_prefix('C')?;
        if hex.len() != 2 {
            return None;
        }
        u8::from_str_radix(hex, 16).ok().map(Self::Cc)
    }
}

/// A command and its parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fx {
    pub cmd: FxCmd,
    pub param: u8,
}

impl Fx {
    /// What this command does with its parameter, for the status bar:
    /// `VSL0F` at speed 6 is "volume down 15 per tick, 75 per row".
    ///
    /// `speed` is ticks per row. Per-tick effects run on ticks 1 to
    /// `speed - 1`, so their per-row total uses `speed - 1`.
    pub fn describe(self, speed: u8) -> String {
        let p = self.param;
        let (x, y) = (p >> 4, p & 0x0F);
        let ticks = speed.saturating_sub(1) as f64;
        // Pitch amounts are in 1/16 semitone.
        let semis = |v: u8| v as f64 / 16.0;
        let per_row = |per_tick: f64, unit: &str| {
            format!(
                "{per_tick}{unit} per tick, {}{unit} per row",
                per_tick * ticks
            )
        };
        match self.cmd {
            FxCmd::Arp if p == 0 => "arpeggio: off".into(),
            FxCmd::Arp => format!("arpeggio: note, +{x}, +{y} steps, one per tick"),
            FxCmd::PitchUp => format!("bend up {}", per_row(semis(p), " semitone")),
            FxCmd::PitchDown => format!("bend down {}", per_row(semis(p), " semitone")),
            FxCmd::PitchSlide => format!("slide to the row's note, {} semitone per tick", semis(p)),
            // Speed 0 never moves the phase; depth 0 never bends.
            FxCmd::Vibrato if x == 0 || y == 0 => "vibrato: off".into(),
            FxCmd::Vibrato => format!(
                "vibrato: depth {} semitone, one cycle per {} ticks",
                semis(y),
                64.0 / x as f64
            ),
            FxCmd::VolSlide => {
                let delta = x as i16 - y as i16;
                match delta.signum() {
                    0 => "volume slide: no change".into(),
                    1 => format!("volume up {}", per_row(delta as f64, "")),
                    _ => format!("volume down {}", per_row(-delta as f64, "")),
                }
            }
            FxCmd::Delay => format!("delay the note by {p} ticks"),
            FxCmd::Chance => format!(
                "play the note with probability {}%",
                (p as f64 / 255.0 * 100.0).round()
            ),
            FxCmd::Random => {
                format!("repeat the column's last continuous effect, parameter +/-{p}")
            }
            FxCmd::Offset => format!(
                "start the sample {}% into its span",
                (p as f64 / 256.0 * 100.0).round()
            ),
            FxCmd::Jump => format!("jump to order position {p:02X}"),
            FxCmd::Break => format!("break to row {p:02X} of the next position"),
            FxCmd::Program => format!("program change to {p}"),
            FxCmd::Ticks if p == 0 => "ticks per row: 00 does nothing".into(),
            FxCmd::Ticks => format!("{p} ticks per row"),
            FxCmd::Tempo if p == 0 => "tempo: 00 does nothing".into(),
            FxCmd::Tempo => format!("tempo {p} BPM"),
            FxCmd::Table => format!("run table {p:02X} with the note"),
            FxCmd::Cutoff => format!(
                "cutoff {:+} octave from the instrument's",
                crate::types::Timbre::cutoff_of(p)
            ),
            FxCmd::Resonance => format!(
                "resonance {:+}% of its range from the instrument's",
                ((p as f64 - 128.0) / 128.0 * 100.0).round()
            ),
            FxCmd::Drive => format!(
                "drive x{:.2} the instrument's",
                2f32.powf(crate::types::Timbre::drive_of(p))
            ),
            FxCmd::Chord => format!("chord: add notes +{x} and +{y} steps"),
            FxCmd::Kill => format!("end the note {p} ticks after the row starts"),
            FxCmd::Retrig if y == 0 => "retrigger: y = 0 does nothing".into(),
            FxCmd::Retrig => format!("retrigger every {y} ticks, {} quieter each", x as u16 * 8),
            FxCmd::Pan => match p.cmp(&0x80) {
                std::cmp::Ordering::Equal => "pan centre".into(),
                std::cmp::Ordering::Less => {
                    format!("pan {}% left", ((0x80 - p) as f64 / 128.0 * 100.0).round())
                }
                std::cmp::Ordering::Greater => {
                    format!("pan {}% right", ((p - 0x80) as f64 / 128.0 * 100.0).round())
                }
            },
            FxCmd::Detune => format!("detune {:+} semitone", (p as f64 - 128.0) / 128.0),
            FxCmd::Cc(controller) => format!("MIDI CC {controller} = {p}"),
        }
    }
}

impl FxCmd {
    /// The command an old single-digit effect selected (versions 0 and 1).
    ///
    /// `param` splits `F` into speed and tempo; `controller` is the instrument
    /// column, which held the controller for `C`. Compared unmasked, as the
    /// engine compared it: `0x14` was a no-op, not `4`. `A` was never
    /// assigned.
    pub fn from_digit(digit: u8, param: u8, controller: Option<u8>) -> Option<Self> {
        Some(match digit {
            EFFECT_ARPEGGIO => Self::Arp,
            EFFECT_PORTA_UP => Self::PitchUp,
            EFFECT_PORTA_DOWN => Self::PitchDown,
            EFFECT_TONE_PORTA => Self::PitchSlide,
            EFFECT_VIBRATO => Self::Vibrato,
            EFFECT_VOLUME_SLIDE => Self::VolSlide,
            EFFECT_NOTE_DELAY => Self::Delay,
            EFFECT_PROBABILITY => Self::Chance,
            EFFECT_RANDOMIZE => Self::Random,
            EFFECT_SAMPLE_OFFSET => Self::Offset,
            EFFECT_POSITION_JUMP => Self::Jump,
            EFFECT_MIDI_CC => Self::Cc(controller.unwrap_or(0)),
            EFFECT_PATTERN_BREAK => Self::Break,
            EFFECT_PROGRAM_CHANGE => Self::Program,
            EFFECT_SET_SPEED if param < 0x20 => Self::Ticks,
            EFFECT_SET_SPEED => Self::Tempo,
            _ => return None,
        })
    }
}

impl Fx {
    pub const fn new(cmd: FxCmd, param: u8) -> Self {
        Self { cmd, param }
    }

    /// Convert a cell from the single-digit format (versions 0 and 1).
    ///
    /// `instrument` is the cell's instrument column. Returns the effect, if
    /// any, and whether `Cxx` consumed the instrument column as its
    /// controller. A missing parameter reads as 0, as the engine read it.
    pub fn from_legacy(
        effect: Option<u8>,
        value: Option<u8>,
        instrument: Option<u8>,
    ) -> (Option<Self>, bool) {
        let param = value.unwrap_or(0);
        let Some(cmd) = effect.and_then(|e| FxCmd::from_digit(e, param, instrument)) else {
            return (None, false);
        };
        let consumed = matches!(cmd, FxCmd::Cc(_)) && instrument.is_some();
        (Some(Self::new(cmd, param)), consumed)
    }
}

impl fmt::Display for Fx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{:02X}", self.cmd.name(), self.param)
    }
}

impl std::str::FromStr for Fx {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() != 5 || !s.is_ascii() {
            return Err(format!(
                "effect {s:?} is not three characters and two hex digits"
            ));
        }
        let cmd = FxCmd::from_name(&s[..3]).ok_or_else(|| format!("unknown effect {s:?}"))?;
        let param = u8::from_str_radix(&s[3..], 16)
            .map_err(|_| format!("effect {s:?} has a non-hex parameter"))?;
        Ok(Self { cmd, param })
    }
}

impl Serialize for Fx {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Fx {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_name_the_parameter_letters() {
        assert_eq!(FxCmd::VolSlide.template(), "VSLxy");
        assert_eq!(FxCmd::Jump.template(), "JMPxx");
        assert_eq!(FxCmd::Cc(7).template(), "Cnnxx");
    }

    #[test]
    fn describe_decodes_the_parameter() {
        let d = |cmd, param| Fx::new(cmd, param).describe(6);
        // Per-tick effects run on ticks 1..speed, so 5 ticks at speed 6.
        assert_eq!(
            d(FxCmd::VolSlide, 0x0F),
            "volume down 15 per tick, 75 per row"
        );
        assert_eq!(d(FxCmd::VolSlide, 0x20), "volume up 2 per tick, 10 per row");
        assert_eq!(d(FxCmd::VolSlide, 0x33), "volume slide: no change");
        assert_eq!(
            d(FxCmd::PitchUp, 0x10),
            "bend up 1 semitone per tick, 5 semitone per row"
        );
        assert_eq!(d(FxCmd::Arp, 0x00), "arpeggio: off");
        assert_eq!(
            d(FxCmd::Arp, 0x47),
            "arpeggio: note, +4, +7 steps, one per tick"
        );
        assert_eq!(d(FxCmd::Vibrato, 0x08), "vibrato: off");
        assert_eq!(d(FxCmd::Vibrato, 0x40), "vibrato: off");
        assert_eq!(d(FxCmd::Chance, 0x80), "play the note with probability 50%");
        assert_eq!(d(FxCmd::Ticks, 0), "ticks per row: 00 does nothing");
        assert_eq!(d(FxCmd::Tempo, 0x78), "tempo 120 BPM");
        assert_eq!(d(FxCmd::Jump, 0x10), "jump to order position 10");
        assert_eq!(
            d(FxCmd::Cutoff, 0x90),
            "cutoff +0.5 octave from the instrument's"
        );
        assert_eq!(
            d(FxCmd::Cutoff, 0x60),
            "cutoff -1 octave from the instrument's"
        );
        assert_eq!(d(FxCmd::Retrig, 0x20), "retrigger: y = 0 does nothing");
        assert_eq!(
            d(FxCmd::Retrig, 0x23),
            "retrigger every 3 ticks, 16 quieter each"
        );
        assert_eq!(d(FxCmd::Pan, 0x80), "pan centre");
        assert_eq!(d(FxCmd::Pan, 0x00), "pan 100% left");
        assert_eq!(d(FxCmd::Pan, 0xFF), "pan 99% right");
        assert_eq!(d(FxCmd::Detune, 0xC0), "detune +0.5 semitone");
        assert_eq!(d(FxCmd::Drive, 0xA0), "drive x2.00 the instrument's");
        assert_eq!(d(FxCmd::Cc(7), 0x40), "MIDI CC 7 = 64");
        // Speed 1 has no per-tick ticks at all.
        assert_eq!(
            Fx::new(FxCmd::VolSlide, 0x0F).describe(1),
            "volume down 15 per tick, 0 per row"
        );
    }

    #[test]
    fn every_name_round_trips_and_none_collides_with_cc() {
        for (cmd, name) in NAMES {
            assert_eq!(cmd.name(), name);
            assert_eq!(FxCmd::from_name(name), Some(cmd));
            let cc_shaped =
                name.starts_with('C') && name[1..].chars().all(|c| c.is_ascii_hexdigit());
            assert!(!cc_shaped, "{name} reads as a CC");
        }
        for controller in 0..=u8::MAX {
            let cmd = FxCmd::Cc(controller);
            assert_eq!(FxCmd::from_name(&cmd.name()), Some(cmd));
        }
    }

    #[test]
    fn text_form_round_trips_through_serde() {
        let fx = Fx {
            cmd: FxCmd::Cc(7),
            param: 0x40,
        };
        let json = serde_json::to_string(&fx).unwrap();
        assert_eq!(json, r#""C0740""#);
        assert_eq!(serde_json::from_str::<Fx>(&json).unwrap(), fx);
        assert_eq!("pvb44".parse::<Fx>().unwrap().cmd, FxCmd::Vibrato);
    }

    #[test]
    fn malformed_text_is_an_error_not_a_panic() {
        for bad in [
            "",
            "PVB4",
            "PVB444",
            "XYZ44",
            "PVBZZ",
            "C0G40",
            "PVB4\u{e9}",
        ] {
            assert!(bad.parse::<Fx>().is_err(), "{bad:?} parsed");
        }
    }

    #[test]
    fn legacy_digits_map_to_names() {
        let cases = [
            (0x0, "ARP"),
            (0x1, "PUP"),
            (0x2, "PDN"),
            (0x3, "PSL"),
            (0x4, "PVB"),
            (0x5, "VSL"),
            (0x6, "DEL"),
            (0x7, "CHA"),
            (0x8, "RND"),
            (0x9, "OFS"),
            (0xB, "JMP"),
            (0xD, "BRK"),
            (0xE, "PRG"),
        ];
        for (digit, name) in cases {
            let (fx, consumed) = Fx::from_legacy(Some(digit), Some(0x12), None);
            assert_eq!(fx.unwrap().to_string(), format!("{name}12"));
            assert!(!consumed);
        }
    }

    #[test]
    fn legacy_f_splits_by_value() {
        let f = |v| Fx::from_legacy(Some(0xF), Some(v), None).0;
        // `F00` did nothing, and `TIC00` does nothing.
        assert_eq!(f(0x00).unwrap().cmd, FxCmd::Ticks);
        assert_eq!(f(0x01).unwrap().cmd, FxCmd::Ticks);
        assert_eq!(f(0x1F).unwrap().cmd, FxCmd::Ticks);
        assert_eq!(f(0x20).unwrap().cmd, FxCmd::Tempo);
        assert_eq!(f(0xFF).unwrap().cmd, FxCmd::Tempo);
    }

    #[test]
    fn legacy_cc_takes_its_controller_from_the_instrument_column() {
        let (fx, consumed) = Fx::from_legacy(Some(0xC), Some(0x40), Some(7));
        assert_eq!(fx.unwrap().to_string(), "C0740");
        assert!(consumed);

        // The engine read a missing controller as 0.
        let (fx, consumed) = Fx::from_legacy(Some(0xC), Some(0x40), None);
        assert_eq!(fx.unwrap().cmd, FxCmd::Cc(0));
        assert!(!consumed);
    }

    #[test]
    fn legacy_edge_cases() {
        assert_eq!(Fx::from_legacy(None, Some(5), Some(1)), (None, false));
        assert_eq!(Fx::from_legacy(Some(0xA), Some(5), None), (None, false));
        assert_eq!(Fx::from_legacy(Some(0x14), Some(5), None), (None, false));
        // A missing parameter reads as 0, as in the engine.
        assert_eq!(Fx::from_legacy(Some(0x4), None, None).0.unwrap().param, 0);
    }
}
