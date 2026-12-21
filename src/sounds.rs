// SPDX-License-Identifier: GPL-3.0-only
// Part of a port to Horizon of Sound Physics Remastered by henkelmax
// (https://github.com/henkelmax/sound-physics-remastered), GPL-3.0: which sounds are worked out,
// from SoundPhysics.evaluateEnvironment and SoundRateManager.

//! Each sound the client plays gets its place's effects here, before it starts.

use crate::acoustics::{self, Acoustics, Listener, Source};
use crate::materials;
use crate::mix::{self, Mix};
use crate::scene::{Soundscape, V3, add, floor, length, scale, sub};
use crate::settings::Settings;
use mod_api::*;
use std::collections::{HashMap, VecDeque};
use std::time::Instant;

/// How far a sound of volume 1 carries (`Sound.attenuationDistance`).
const RANGE: f64 = 16.0;
/// Sounds not heard of for this many ticks are forgotten.
const FORGET_AFTER: u64 = 200;
/// How many sounds the debug overlay lists.
const RECENT: usize = 8;

/// What the sound hook reads, behind one lock.
#[derive(Default)]
pub struct Live {
    pub scene: Soundscape,
    pub settings: Settings,
    pub listener: Option<Listener>,
    /// Limits of sounds from the player's file.
    pub rates: HashMap<String, Option<u32>>,
    pub tick: u64,
    counts: HashMap<String, u32>,
    evaluated: u32,
    /// What was worked out this tick, by the block the sound is in: a crowd of sounds from one
    /// place costs one.
    places: HashMap<([i32; 3], bool), Acoustics>,
    playing: HashMap<u64, Playing>,
    pub recent: VecDeque<Report>,
}

/// A sound the mod has given effects.
struct Playing {
    /// What it had before, from another mod.
    base: Mix,
    now: Mix,
    seen: u64,
}

/// A line of the debug overlay.
#[derive(Clone, Debug)]
pub struct Report {
    pub sound: String,
    pub distance: f64,
    pub occlusion: f64,
    pub mix: Mix,
    pub moved: bool,
    pub micros: u128,
}

impl Live {
    /// A new tick: counts start again.
    pub fn begin_tick(&mut self, settings: Settings, listener: Option<Listener>) {
        self.tick += 1;
        self.settings = settings;
        self.listener = listener;
        self.counts.clear();
        self.places.clear();
        self.evaluated = 0;
        if self.tick.is_multiple_of(100) {
            let old = self.tick.saturating_sub(FORGET_AFTER);
            self.playing.retain(|_, p| p.seen >= old);
        }
        if !self.settings.debug {
            self.recent.clear();
        }
    }

    /// `play_sound`: a sound is about to start, or a playing one asks again.
    pub fn play(&mut self, instance: u64, starting: bool, sound: &mut SoundPlay) {
        if starting {
            self.playing.remove(&instance);
            let base = from_effects(&sound.effects);
            if let Some((now, from)) = self.work_out(sound) {
                self.apply(sound, base, now);
                if let Some(from) = from {
                    sound.position = from;
                }
                self.playing.insert(instance, Playing { base, now, seen: self.tick });
            }
            return;
        }
        // A sound that already plays: only one that keeps moving asks every tick.
        let known = self.playing.get(&instance).map(|p| (p.base, p.now));
        let (base, now) = known.unwrap_or((from_effects(&sound.effects), Mix::PLAIN));
        if !self.settings.enabled {
            if known.is_some() {
                self.apply(sound, base, Mix::PLAIN);
            }
            return;
        }
        let mut now = now;
        let due = (self.tick.wrapping_add(instance)).is_multiple_of(self.settings.update_interval.max(1));
        if self.settings.update_moving && due {
            if let Some((fresh, _)) = self.work_out(sound) {
                now = fresh;
                self.playing.insert(instance, Playing { base, now, seen: self.tick });
            }
        } else if known.is_none() {
            return;
        }
        if let Some(playing) = self.playing.get_mut(&instance) {
            playing.seen = self.tick;
        }
        self.apply(sound, base, now);
    }

    fn apply(&self, sound: &mut SoundPlay, base: Mix, now: Mix) {
        let whole = now.over(base);
        let effects = to_effects(whole);
        if effects.valid() {
            sound.effects = effects;
        }
    }

    /// The effects of the place a sound plays in, and where it is heard from if that is
    /// elsewhere. None leaves the sound as it is.
    fn work_out(&mut self, sound: &SoundPlay) -> Option<(Mix, Option<V3>)> {
        let listener = self.listener?;
        if !self.settings.enabled || sound.relative || !sound.position.iter().all(|v| v.is_finite()) {
            return None;
        }
        // Discs are not asked about again as the listener walks away.
        if sound.source == SoundSource::Records {
            return None;
        }
        let id = sound.identifier.as_str();
        let path = id.split_once(':').map_or(id, |(_, path)| path);
        if !self.settings.ambient && path.starts_with("ambient.") {
            return None;
        }
        let at = sound.position;
        let away = sub(at, listener.at);
        let distance = length(away);
        if distance > self.settings.params.max_distance || !self.scene.knows(listener.at) {
            return None;
        }
        if !self.take_turn(id) {
            return None;
        }
        let start = Instant::now();
        // `.*block..*`, with the category.
        let block = sound.source == SoundSource::Blocks
            || path.find("block").is_some_and(|i| path.len() > i + "block".len());
        let place = (floor(at), block);
        let heard = match self.places.get(&place) {
            Some(heard) => *heard,
            None => {
                // Past the budget, and past the known chunks, only the walls count.
                let echo = self.evaluated < self.settings.budget && self.scene.knows(at);
                let range = RANGE * f64::from(sound.volume.max(1.0));
                let source = Source { at, block, range };
                let heard = acoustics::evaluate(&self.scene, &self.settings.params, source, listener, echo);
                self.evaluated += 1;
                self.places.insert(place, heard);
                heard
            }
        };
        let mix = mix::mix(&heard, self.settings.tone, distance);
        let from = heard.from.map(|way| add(listener.at, scale(way, distance)));
        if self.settings.debug {
            self.recent.push_front(Report {
                sound: path.to_string(),
                distance,
                occlusion: heard.occlusion,
                mix,
                moved: from.is_some(),
                micros: start.elapsed().as_micros(),
            });
            self.recent.truncate(RECENT);
        }
        Some((mix, from))
    }

    /// `SoundRateManager.incrementAndCheckLimit`: whether this sound may still be worked out in
    /// this tick.
    fn take_turn(&mut self, id: &str) -> bool {
        let limit = match self.rates.get(id) {
            Some(limit) => *limit,
            None => materials::default_rate(id),
        };
        let Some(limit) = limit else { return true };
        if limit == 0 {
            return false;
        }
        let count = self.counts.entry(id.to_string()).or_insert(0);
        *count += 1;
        *count <= limit
    }
}

fn from_effects(e: &SoundEffects) -> Mix {
    Mix {
        gain: e.gain,
        direct: e.direct,
        lowpass: e.lowpass,
        highpass: e.highpass,
        room: e.room,
        hall: e.hall,
        cavern: e.cavern,
        reverb_lowpass: e.reverb_lowpass,
    }
}

fn to_effects(m: Mix) -> SoundEffects {
    let mut e = SoundEffects::NONE;
    e.gain = m.gain;
    e.direct = m.direct;
    e.lowpass = m.lowpass;
    e.highpass = m.highpass;
    e.room = m.room;
    e.hall = m.hall;
    e.cavern = m.cavern;
    e.reverb_lowpass = m.reverb_lowpass;
    e
}
