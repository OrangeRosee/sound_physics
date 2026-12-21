// SPDX-License-Identifier: GPL-3.0-only
// Part of a port to Horizon of Sound Physics Remastered by henkelmax
// (https://github.com/henkelmax/sound-physics-remastered), GPL-3.0.

//! Keeps the copy of the nearby blocks up to date from the client's level.
//!
//! Chunks are read once, the nearest first and only a few milliseconds' worth a tick; after that
//! each changed block is told by the game. What a kind of block does to sound is worked out the
//! first time it is seen, from the game's own shapes and sounds.

use crate::Shared;
use crate::materials::{self, LineKey};
use crate::scene::{Column, Face, Material, MaterialId, PASSABLE, Section, Shape};
use crate::settings::Settings;
use mod_api::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a tick may spend on reading chunks. One is always read, however long it takes.
const TICK_TIME: Duration = Duration::from_millis(2);
/// How many chunks the client doesn't hold yet are asked for in a tick.
const TRIES: usize = 24;

/// What reading the level needs to remember. Only the window's own hooks touch it.
#[derive(Default)]
pub struct Loader {
    level: Option<LevelRef>,
    by_state: HashMap<BlockState, MaterialId>,
    by_name: HashMap<String, MaterialId>,
    occlusion: Vec<(LineKey, f32)>,
    reflectivity: Vec<(LineKey, f32)>,
    /// The settings the materials were made with.
    made_with: Option<(f32, f32)>,
}

impl Loader {
    fn forget(&mut self) {
        self.by_state.clear();
        self.by_name.clear();
        self.made_with = None;
    }
}

/// Called when the level goes: nothing of it may be heard in the next one.
pub fn reset(shared: &Shared) {
    let mut loader = shared.loader();
    loader.forget();
    loader.level = None;
    let mut live = shared.live();
    live.scene.clear();
    live.listener = None;
}

/// Moves the copy to where the listener is and reads the chunks it lacks.
pub fn tick(shared: &Shared, host: &mut dyn ClientHost, settings: &Settings, eye: [f64; 3]) {
    let Some(level) = host.client_session().client_level() else {
        reset(shared);
        return;
    };
    let mut loader = shared.loader();
    let values = (settings.default_occlusion, settings.params.default_reflectivity);
    if loader.level != Some(level) || loader.made_with != Some(values) {
        loader.forget();
        shared.live().scene.clear();
        read_files(shared, &mut loader, &*host);
        loader.level = Some(level);
        loader.made_with = Some(values);
    }
    let chunk = [(eye[0].floor() as i32) >> 4, (eye[2].floor() as i32) >> 4];
    let missing = {
        let mut live = shared.live();
        if live.scene.radius() != settings.radius {
            live.scene = crate::scene::Soundscape::new(settings.radius);
            loader.by_state.clear();
            loader.by_name.clear();
        }
        live.scene.recentre(chunk);
        live.scene.missing()
    };
    let start = Instant::now();
    for at in missing.into_iter().take(TRIES) {
        // No lock is held while the game is asked.
        let Some(sections) = host.chunk(level, at).and_then(|c| c.sections(&*host)) else { continue };
        let (column, made) = read_column(&mut loader, shared, &*host, level, settings, at, &sections);
        let mut live = shared.live();
        live.scene.materials.extend(made);
        live.scene.put(at, column);
        drop(live);
        if start.elapsed() > TICK_TIME {
            break;
        }
    }
}

/// One block changed in the level the listener is in.
pub fn block_changed(shared: &Shared, host: &dyn ClientHost, event: &ClientBlockChangedEvent<'_>) {
    let settings = shared.settings();
    let mut loader = shared.loader();
    let (Some(level), Some(_)) = (loader.level, loader.made_with) else { return };
    if host.client_session().client_level() != Some(level) {
        return;
    }
    let at = [event.pos.x, event.pos.y, event.pos.z];
    if !shared.live().scene.has([at[0] >> 4, at[2] >> 4]) {
        return;
    }
    let first = shared.live().scene.materials.len();
    let mut made = Vec::new();
    let id = match loader.by_state.get(&event.new) {
        Some(id) => *id,
        None => {
            let name = host.block_state_string(event.new).unwrap_or_default();
            let id = learn(&loader, host, level, &settings, event.new, &name, at, first, &mut made);
            loader.by_state.insert(event.new, id);
            id
        }
    };
    let mut live = shared.live();
    live.scene.materials.extend(made);
    live.scene.set_block(at, id);
}

/// A chunk came again, or went: it is read afresh when it is next in range.
pub fn chunk_changed(shared: &Shared, chunk: [i32; 2]) {
    shared.live().scene.remove(chunk);
}

fn read_column(
    loader: &mut Loader,
    shared: &Shared,
    host: &dyn ClientHost,
    level: LevelRef,
    settings: &Settings,
    chunk: [i32; 2],
    sections: &[SectionData],
) -> (Column, Vec<Material>) {
    let first = shared.live().scene.materials.len();
    let mut made = Vec::new();
    let lowest = sections.first().map_or(0, |s| s.y);
    let mut out = Vec::with_capacity(sections.len());
    for section in sections {
        if section.non_empty_blocks == 0 {
            out.push(Section::Uniform(PASSABLE));
            continue;
        }
        let ids: Vec<MaterialId> = section
            .block_palette
            .iter()
            .enumerate()
            .map(|(slot, name)| {
                if let Some(id) = loader.by_name.get(name) {
                    return *id;
                }
                let Some(state) = host.block_state_id(name) else { return PASSABLE };
                let id = match loader.by_state.get(&state) {
                    Some(id) => *id,
                    None => {
                        // Where the section first has it, to ask the level about it there.
                        let i = section.blocks.iter().position(|b| usize::from(*b) == slot).unwrap_or(0) as i32;
                        let at = [
                            chunk[0] * 16 + (i & 15),
                            section.y * 16 + (i >> 8),
                            chunk[1] * 16 + ((i >> 4) & 15),
                        ];
                        let id = learn(loader, host, level, settings, state, name, at, first, &mut made);
                        loader.by_state.insert(state, id);
                        id
                    }
                };
                loader.by_name.insert(name.clone(), id);
                id
            })
            .collect();
        out.push(match ids[..] {
            [only] => Section::Uniform(only),
            _ => Section::new(
                section.blocks.iter().map(|b| ids.get(usize::from(*b)).copied().unwrap_or(PASSABLE)).collect(),
            ),
        });
    }
    (Column { lowest, sections: out }, made)
}

/// What a kind of block does to sound. New materials go to `made`, numbered from `first`.
#[allow(clippy::too_many_arguments)]
fn learn(
    loader: &Loader,
    host: &dyn ClientHost,
    level: LevelRef,
    settings: &Settings,
    state: BlockState,
    name: &str,
    at: [i32; 3],
    first: usize,
    made: &mut Vec<Material>,
) -> MaterialId {
    let states = host.block_states();
    if states.is_air(state) == Some(true) {
        return PASSABLE;
    }
    let shape = match states.collision(state) {
        Some(StateCollision::Fixed(boxes) | StateCollision::Contextual(boxes)) => Shape::from_boxes(&boxes),
        // Bamboo, shulker boxes and the like: as it stands here.
        _ => shape_at(host, level, at),
    };
    // The block above may fill this one with its fluid; the scene looks for that itself.
    let fluid = f64::from(level.fluid_height(host, at).unwrap_or(0.0)).clamp(0.0, 8.0 / 9.0);
    if shape == Shape::Empty && fluid <= 0.0 {
        return PASSABLE;
    }
    let block = name.split('[').next().unwrap_or(name);
    let break_sound = states.sound(state).map(|s| s.break_sound.to_string()).unwrap_or_default();
    let sounds = materials::sound_type(&break_sound);
    let mut in_tag = |tag: &str| host.block_in_tag(state.block(), tag) == Some(true);
    let occlusion = materials::value_for(&loader.occlusion, block, sounds, &mut in_tag)
        .or_else(|| materials::default_occlusion(block, sounds))
        .unwrap_or(settings.default_occlusion);
    let reflectivity = materials::value_for(&loader.reflectivity, block, sounds, &mut in_tag)
        .or_else(|| materials::default_reflectivity(sounds))
        .unwrap_or(settings.params.default_reflectivity);
    let sturdy = Face::ALL.map(|face| {
        let side = match face {
            Face::Down => BlockFace::Down,
            Face::Up => BlockFace::Up,
            Face::North => BlockFace::North,
            Face::South => BlockFace::South,
            Face::West => BlockFace::West,
            Face::East => BlockFace::East,
        };
        level.block_face_sturdy(host, at, side, SupportType::Full).unwrap_or(shape == Shape::Full)
    });
    let water = fluid > 0.0 && !block.contains("lava");
    let Ok(id) = MaterialId::try_from(first + made.len()) else { return PASSABLE };
    made.push(Material { shape, fluid, water, occlusion, reflectivity, sturdy });
    id
}

fn shape_at(host: &dyn ClientHost, level: LevelRef, at: [i32; 3]) -> Shape {
    let low = at.map(f64::from);
    // A little inside the block, so its neighbours aren't touched.
    let within = [
        low[0] + 1.0e-3,
        low[1] + 1.0e-3,
        low[2] + 1.0e-3,
        low[0] + 0.999,
        low[1] + 0.999,
        low[2] + 0.999,
    ];
    let boxes: Vec<[f64; 6]> = level
        .collision_boxes(host, within)
        .unwrap_or_default()
        .into_iter()
        .map(|b| std::array::from_fn(|i| (b[i] - low[i % 3]).clamp(0.0, 1.0)))
        .filter(|b: &[f64; 6]| (0..3).all(|i| b[i + 3] > b[i]))
        .collect();
    Shape::from_boxes(&boxes)
}

/// The player's own values, in the mod's data folder. A missing file is written with an
/// explanation of its lines.
fn read_files(shared: &Shared, loader: &mut Loader, host: &dyn ClientHost) {
    let files = host.data_files();
    let text = |name: &str, fresh: &str| -> String {
        let Ok(path) = ConfigPath::new(name) else { return String::new() };
        match files.read(&path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(ConfigFileError::NotFound) => {
                let _ = files.write(&path, fresh.as_bytes());
                String::new()
            }
            Err(_) => String::new(),
        }
    };
    loader.occlusion = materials::parse_blocks(&text("occlusion.properties", materials::OCCLUSION_FILE));
    loader.reflectivity =
        materials::parse_blocks(&text("reflectivity.properties", materials::REFLECTIVITY_FILE));
    let rates = materials::parse_rates(&text("sound_rates.properties", materials::RATES_FILE));
    shared.live().rates = rates.into_iter().collect();
}
