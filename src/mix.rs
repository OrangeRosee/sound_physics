// SPDX-License-Identifier: GPL-3.0-only
// Part of a port to Horizon of Sound Physics Remastered by henkelmax
// (https://github.com/henkelmax/sound-physics-remastered), GPL-3.0: the reverb levels follow its
// ReverbParams.

//! From what the original gives OpenAL to what Horizon's mixer takes.
//!
//! OpenAL turns high notes down by a share; Horizon cuts them off above a frequency. The original
//! tunes four echoes of its own; Horizon has three fixed ones, a room (0.6 s), a hall (1.8 s) and
//! a cavern (4 s), close to the original's three longer ones (0.55 s, 1.7 s and 4.1 s).

use crate::acoustics::Acoustics;

/// The settings that shape the mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub reverb_gain: f32,
    pub reverb_brightness: f32,
    pub air_absorption: f32,
}

impl Default for Tone {
    fn default() -> Self {
        Tone { reverb_gain: 1.0, reverb_brightness: 1.0, air_absorption: 1.0 }
    }
}

/// A sound's place in the mix, in the units and ranges of Horizon's own effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    pub gain: f32,
    pub direct: f32,
    pub lowpass: f32,
    pub highpass: f32,
    pub room: f32,
    pub hall: f32,
    pub cavern: f32,
    pub reverb_lowpass: f32,
}

/// The cutoff that lets everything through.
pub const OPEN: f32 = 20_000.0;

impl Mix {
    pub const PLAIN: Mix = Mix {
        gain: 1.0,
        direct: 1.0,
        lowpass: OPEN,
        highpass: 0.0,
        room: 0.0,
        hall: 0.0,
        cavern: 0.0,
        reverb_lowpass: OPEN,
    };

    /// This on top of what the sound already had, from another mod.
    pub fn over(self, base: Mix) -> Mix {
        Mix {
            gain: (self.gain * base.gain).clamp(0.0, 1.0),
            direct: (self.direct * base.direct).clamp(0.0, 1.0),
            lowpass: self.lowpass.min(base.lowpass),
            highpass: self.highpass.max(base.highpass),
            room: self.room.max(base.room),
            hall: self.hall.max(base.hall),
            cavern: self.cavern.max(base.cavern),
            reverb_lowpass: self.reverb_lowpass.min(base.reverb_lowpass),
        }
    }
}

/// The two-pole cutoffs, in hertz, that sound nearest to OpenAL Soft's low-pass at each share of
/// the high notes left: least squares over the audible range, weighted as the ear hears it.
const DIRECT: [(f32, f32); 13] = [
    (0.001, 165.0),
    (0.005, 367.0),
    (0.02, 725.0),
    (0.05, 1129.0),
    (0.1, 1563.0),
    (0.2, 2295.0),
    (0.3, 2994.0),
    (0.5, 4665.0),
    (0.68, 7056.0),
    (0.8, 9767.0),
    (0.908, 13926.0),
    (0.95, 17127.0),
    (0.985, OPEN),
];

/// The same for the one-pole filter on the way to the echo.
const ECHO: [(f32, f32); 13] = [
    (0.001, 30.0),
    (0.005, 85.0),
    (0.02, 216.0),
    (0.05, 401.0),
    (0.1, 663.0),
    (0.2, 1163.0),
    (0.3, 1658.0),
    (0.5, 3084.0),
    (0.68, 5250.0),
    (0.8, 8425.0),
    (0.908, 14774.0),
    (0.95, 19000.0),
    (0.985, OPEN),
];

fn cutoff(table: &[(f32, f32)], left: f32) -> f32 {
    let (first, last) = (table[0], table[table.len() - 1]);
    // The library takes no less than -60 dB. This also stops NaN.
    if left.is_nan() || left <= first.0 {
        return first.1;
    }
    for pair in table.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if left < b.0 {
            let t = (left / a.0).ln() / (b.0 / a.0).ln();
            return a.1 * (b.1 / a.1).powf(t);
        }
    }
    last.1
}

/// How much of each of the original's echoes goes to Horizon's room, room, hall and cavern. Each
/// brings Horizon's echo to the loudness of the original's: its slot gain x late gain (0.225,
/// 0.375 and 0.3) against the level the fixed echo gives back at a full send (0.29, 0.37 and 0.40).
/// The shortest echo, 0.15 s, has no counterpart; a little of it goes to the room.
const LEVELS: [f32; 4] = [0.25, 0.55, 0.70, 0.52];

/// What air leaves of the high notes over a block (`AL_AIR_ABSORPTION_FACTOR` 1).
const AIR: f32 = 0.994;

pub fn mix(a: &Acoustics, tone: Tone, distance: f64) -> Mix {
    let air = AIR.powf(tone.air_absorption.max(0.0) * distance.clamp(0.0, 1.0e4) as f32);
    let level = |i: usize| (a.sends[i] * LEVELS[i] * tone.reverb_gain).max(0.0);
    let parts = [level(0), level(1), level(2), level(3)];
    let total: f32 = parts.iter().sum();
    let reverb_lowpass = if total > 1.0e-4 {
        let left = parts.iter().zip(&a.cutoffs).map(|(p, c)| p * c).sum::<f32>() / total;
        let bright = tone.reverb_brightness.clamp(0.1, 2.0);
        // Horizon's echo has a tone of its own, so less brightness can only take from it.
        cutoff(&ECHO, left * air) * if bright < 1.0 { bright * bright } else { bright }
    } else {
        OPEN
    };
    // Too little to hear isn't worth keeping an echo running for.
    let send = |v: f32| if v < 0.002 { 0.0 } else { v.min(1.0) };
    Mix {
        gain: 1.0,
        direct: a.direct_gain.clamp(0.0, 1.0),
        lowpass: cutoff(&DIRECT, a.direct_cutoff * air).clamp(20.0, OPEN),
        highpass: 0.0,
        room: send(parts[0] + parts[1]),
        hall: send(parts[2]),
        cavern: send(parts[3]),
        reverb_lowpass: reverb_lowpass.clamp(20.0, OPEN),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> Acoustics {
        Acoustics {
            occlusion: 0.0,
            direct_gain: 1.0,
            direct_cutoff: 1.0,
            sends: [0.0; 4],
            cutoffs: [1.0; 4],
            from: None,
        }
    }

    #[test]
    fn nothing_in_the_way_is_a_plain_sound() {
        assert_eq!(mix(&plain(), Tone::default(), 0.0), Mix::PLAIN);
    }

    #[test]
    fn a_stone_wall_cuts_near_a_kilohertz() {
        let left = (-3.0f32).exp();
        let a = Acoustics { direct_cutoff: left, direct_gain: left.powf(0.1), ..plain() };
        let m = mix(&a, Tone::default(), 0.0);
        assert!((1000.0..1300.0).contains(&m.lowpass), "{m:?}");
        assert!((0.7..0.8).contains(&m.direct), "{m:?}");
    }

    #[test]
    fn the_cutoffs_only_ever_rise() {
        for table in [&DIRECT, &ECHO] {
            let mut last = 0.0;
            for i in 0..=1000 {
                let hz = cutoff(table, i as f32 / 1000.0);
                assert!(hz >= last && (20.0..=OPEN * 1.0001).contains(&hz), "{i}: {hz}");
                last = hz;
            }
            assert_eq!(cutoff(table, f32::NAN), table[0].1);
        }
    }

    #[test]
    fn far_sounds_lose_high_notes_to_the_air() {
        let near = mix(&plain(), Tone::default(), 2.0).lowpass;
        let far = mix(&plain(), Tone::default(), 60.0).lowpass;
        assert!(far < near && far > 5000.0, "{near} {far}");
        let none = Tone { air_absorption: 0.0, ..Tone::default() };
        assert_eq!(mix(&plain(), none, 60.0).lowpass, OPEN);
    }

    #[test]
    fn each_echo_goes_to_its_own_bus_and_stays_in_range() {
        let loud = Tone { reverb_gain: 2.0, ..Tone::default() };
        let m = mix(&Acoustics { sends: [1.0; 4], ..plain() }, loud, 0.0);
        assert_eq!((m.room, m.hall, m.cavern), (1.0, 1.0, 1.0));
        let m = mix(&Acoustics { sends: [0.0, 0.0, 0.0, 0.4], ..plain() }, Tone::default(), 0.0);
        assert!(m.cavern > 0.2 && m.room == 0.0 && m.hall == 0.0, "{m:?}");
        let dull = Tone { reverb_brightness: 0.5, ..Tone::default() };
        let a = Acoustics { sends: [0.5; 4], ..plain() };
        assert!(mix(&a, dull, 0.0).reverb_lowpass < mix(&a, Tone::default(), 0.0).reverb_lowpass);
        let hidden = Acoustics { sends: [0.5; 4], cutoffs: [0.05; 4], ..plain() };
        assert!(mix(&hidden, Tone::default(), 0.0).reverb_lowpass < 500.0);
    }

    #[test]
    fn another_mods_effects_stay() {
        let theirs = Mix { gain: 0.5, lowpass: 800.0, cavern: 0.3, ..Mix::PLAIN };
        assert_eq!(Mix::PLAIN.over(theirs), theirs);
        let ours = Mix { direct: 0.5, lowpass: 2000.0, cavern: 0.6, ..Mix::PLAIN };
        let both = ours.over(theirs);
        assert_eq!((both.gain, both.direct, both.lowpass, both.cavern), (0.5, 0.5, 800.0, 0.6));
    }
}
