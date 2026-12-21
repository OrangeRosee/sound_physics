// SPDX-License-Identifier: GPL-3.0-only
// A port to Horizon of Sound Physics Remastered by henkelmax and contributors
// (https://github.com/henkelmax/sound-physics-remastered), GPL-3.0, itself from Sound Physics by
// Sonic Ether and Sound Physics Fabric by vlad2305m.

//! Sound Physics: walls muffle sounds, caves echo, and a sound around a corner comes from the
//! opening.
//!
//! `acoustics` sends rays from a sound through `scene`, a copy of the nearby blocks that `world`
//! keeps up to date; `mix` turns the answer into the effects of Horizon's mixer, and `sounds`
//! gives them to each sound as it starts. `materials` holds what each block does to sound.
mod acoustics;
mod materials;
mod mix;
mod scene;
mod settings;
mod sounds;
mod world;

use acoustics::Listener;
use mod_api::*;
use settings::Settings;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What the hooks share. `loader` is always taken before `live`, and no call into the game is
/// made while `live` is held.
#[derive(Default)]
pub(crate) struct Shared {
    loader: Mutex<world::Loader>,
    live: Mutex<sounds::Live>,
}

impl Shared {
    fn loader(&self) -> MutexGuard<'_, world::Loader> {
        self.loader.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn live(&self) -> MutexGuard<'_, sounds::Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn settings(&self) -> Settings {
        self.live().settings.clone()
    }
}

#[derive(Default)]
struct SoundPhysics {
    shared: Shared,
}

#[mod_api::horizon_mod]
impl Hooks for SoundPhysics {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        settings::register(r);
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        let settings = settings::read(&*host);
        let eye = settings.enabled.then(|| host.camera()).flatten().map(|c| c.position);
        let listener = eye.map(|at| Listener {
            at,
            under_water: host
                .local_player()
                .and_then(|p| p.entity().is_under_water(&*host))
                .unwrap_or(false),
        });
        self.shared.live().begin_tick(settings.clone(), listener);
        if let Some(eye) = eye {
            world::tick(&self.shared, host, &settings, eye);
        }
    }

    fn client_block_changed(&self, host: &dyn ClientHost, event: &mut ClientBlockChangedEvent<'_>) {
        world::block_changed(&self.shared, host, event);
    }

    fn client_chunk_load(&self, _host: &mut dyn ClientHost, event: &mut ClientChunkLoadEvent<'_>) {
        world::chunk_changed(&self.shared, event.chunk);
    }

    fn client_chunk_unload(&self, _host: &mut dyn ClientHost, event: &mut ClientChunkUnloadEvent<'_>) {
        world::chunk_changed(&self.shared, event.chunk);
    }

    fn client_level_unload(&self, _host: &mut dyn ClientHost, _event: &mut ClientLevelUnloadEvent<'_>) {
        world::reset(&self.shared);
    }

    fn play_sound(&self, _cx: &dyn LoopContext, event: &mut PlaySoundEvent<'_>) {
        if let Some(sound) = event.sound.as_mut() {
            self.shared.live().play(event.instance, event.starting, sound);
        }
    }

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        let (ready, chunks, recent) = {
            let live = self.shared.live();
            if !live.settings.debug || !live.settings.enabled {
                return;
            }
            let chunks = (live.scene.radius() * 2 + 1).pow(2) as usize;
            let recent: Vec<sounds::Report> = live.recent.iter().cloned().collect();
            (chunks - live.scene.missing().len(), chunks, recent)
        };
        let word = |key: &str, english: &str| {
            host.translate(&format!("overlay.sound_physics.{key}")).unwrap_or_else(|| english.into())
        };
        let (walls, volume, cut) = (word("walls", "walls"), word("volume", "volume"), word("cutoff", "cutoff"));
        let (room, hall, cavern) = (word("room", "room"), word("hall", "hall"), word("cavern", "cavern"));
        let mut lines = vec![format!("Sound Physics | {}: {ready}/{chunks}", word("chunks", "chunks"))];
        for r in &recent {
            let m = r.mix;
            let mut line = format!(
                "{} {:.0} m | {walls} {:.2}, {volume} {:.2}, {cut} {:.0} Hz | {room} {:.2}, {hall} {:.2}, {cavern} {:.2}, {cut} {:.0} Hz | {} us",
                r.sound, r.distance, r.occlusion, m.direct, m.lowpass, m.room, m.hall, m.cavern, m.reverb_lowpass, r.micros,
            );
            if r.moved {
                line.push_str(" | ");
                line.push_str(&word("moved", "moved"));
            }
            lines.push(line);
        }
        for (i, line) in lines.iter().enumerate() {
            let y = 4.0 + i as f32 * 10.0;
            let width = event.draw.text_width(line);
            event.draw.fill([2.0, y - 1.0, width + 4.0, 10.0], 0x7800_0000);
            event.draw.text(line, [4.0, y], 0xFFFF_FFFF, true);
        }
    }
}
