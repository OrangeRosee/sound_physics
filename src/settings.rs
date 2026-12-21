// SPDX-License-Identifier: GPL-3.0-only
// Part of a port to Horizon of Sound Physics Remastered by henkelmax
// (https://github.com/henkelmax/sound-physics-remastered), GPL-3.0: the options of its
// SoundPhysicsConfig with their defaults, on Horizon's mod page.

//! The mod's page on Options > Mods.

use crate::acoustics::Params;
use crate::mix::Tone;
use mod_api::*;

/// The settings, as the hooks read them.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub params: Params,
    pub tone: Tone,
    pub default_occlusion: f32,
    pub ambient: bool,
    pub update_moving: bool,
    pub update_interval: u64,
    /// Chunks each way that sound knows about.
    pub radius: i32,
    /// Sounds worked out in full in a tick; the rest only hear the walls.
    pub budget: u32,
    pub debug: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: true,
            params: Params::default(),
            tone: Tone::default(),
            default_occlusion: 1.0,
            ambient: false,
            update_moving: false,
            update_interval: 5,
            radius: 4,
            budget: 24,
            debug: false,
        }
    }
}

/// A slider: key, lowest, highest, step, default.
struct Slider(&'static str, f64, f64, f64, f64);

const REVERB_GAIN: Slider = Slider("reverb_gain", 0.0, 2.0, 0.05, 1.0);
const REVERB_BRIGHTNESS: Slider = Slider("reverb_brightness", 0.1, 2.0, 0.05, 1.0);
const REVERB_DISTANCE: Slider = Slider("reverb_distance", 0.1, 16.0, 0.1, 1.5);
const REVERB_ATTENUATION: Slider = Slider("reverb_attenuation_distance", 0.0, 512.0, 1.0, 0.0);
const BLOCK_ABSORPTION: Slider = Slider("block_absorption", 0.1, 4.0, 0.05, 1.0);
const DEFAULT_OCCLUSION: Slider = Slider("default_block_occlusion_factor", 0.0, 10.0, 0.05, 1.0);
const DEFAULT_REFLECTIVITY: Slider = Slider("default_block_reflectivity", 0.1, 4.0, 0.05, 0.5);
const OCCLUSION_VARIATION: Slider = Slider("occlusion_variation", 0.0, 4.0, 0.05, 0.35);
const NON_FULL: Slider = Slider("non_full_block_occlusion_factor", 0.0, 1.0, 0.05, 0.25);
const MAX_OCCLUSION: Slider = Slider("max_occlusion", 0.0, 1024.0, 1.0, 64.0);
const AIR_ABSORPTION: Slider = Slider("air_absorption", 0.0, 5.0, 0.05, 1.0);
const UNDERWATER: Slider = Slider("underwater_filter", 0.0, 1.0, 0.05, 0.9);
const INTERVAL: Slider = Slider("sound_update_interval", 1.0, 100.0, 1.0, 5.0);
const RAYS: Slider = Slider("environment_evaluation_ray_count", 8.0, 64.0, 1.0, 32.0);
const BOUNCES: Slider = Slider("environment_evaluation_ray_bounces", 2.0, 16.0, 1.0, 4.0);
const OCCLUSION_RAYS: Slider = Slider("max_occlusion_rays", 1.0, 128.0, 1.0, 16.0);
const MAX_DISTANCE: Slider = Slider("max_sound_processing_distance", 0.0, 512.0, 1.0, 512.0);
const RADIUS: Slider = Slider("level_clone_range", 2.0, 8.0, 1.0, 4.0);
const BUDGET: Slider = Slider("max_sounds_per_tick", 1.0, 128.0, 1.0, 24.0);

fn text(key: &str) -> (String, String) {
    (format!("option.sound_physics.{key}"), format!("option.sound_physics.{key}.tooltip"))
}

fn toggle(key: &str, on: bool) -> SettingSpec {
    let (label, tooltip) = text(key);
    SettingSpec::toggle(key, label, on).tooltip(tooltip)
}

fn slider(s: Slider) -> SettingSpec {
    let (label, tooltip) = text(s.0);
    SettingSpec::range(s.0, label, s.1, s.2, s.3, s.4).tooltip(tooltip)
}

pub fn register(r: &mut dyn Registrar) {
    let pages = [
        (
            "sound",
            vec![
                toggle("enabled", true),
                slider(REVERB_GAIN),
                slider(REVERB_BRIGHTNESS),
                slider(REVERB_DISTANCE),
                slider(REVERB_ATTENUATION),
                slider(BLOCK_ABSORPTION),
                slider(AIR_ABSORPTION),
                slider(UNDERWATER),
                toggle("sound_direction_evaluation", true),
                toggle("redirect_non_occluded_sounds", true),
                toggle("evaluate_ambient_sounds", false),
                toggle("update_moving_sounds", false),
                slider(INTERVAL),
            ],
        ),
        (
            "blocks",
            vec![
                slider(DEFAULT_OCCLUSION),
                slider(DEFAULT_REFLECTIVITY),
                slider(OCCLUSION_VARIATION),
                slider(NON_FULL),
                slider(MAX_OCCLUSION),
                toggle("strict_occlusion", false),
            ],
        ),
        (
            "performance",
            vec![
                slider(RAYS),
                slider(BOUNCES),
                slider(OCCLUSION_RAYS),
                slider(BUDGET),
                slider(MAX_DISTANCE),
                slider(RADIUS),
                toggle("debug_overlay", false),
            ],
        ),
    ];
    for (page, specs) in pages {
        let heading = format!("option.sound_physics.category.{page}");
        for spec in specs {
            let key = spec.key.to_string();
            // Refused only for a key or a range the mod itself got wrong.
            if r.register_setting(spec).is_ok() {
                let _ = r.categorize_setting(&key, &heading);
            }
        }
    }
    let _ = r.show_setting_when_choice(
        INTERVAL.0,
        "update_moving_sounds",
        SettingValue::Toggle(true),
    );
}

pub fn read(host: &dyn ClientHost) -> Settings {
    let on = |key: &str, default: bool| host.setting_bool(key).unwrap_or(default);
    let num = |s: Slider| {
        host.setting_f64(s.0).filter(|v| v.is_finite()).unwrap_or(s.4).clamp(s.1, s.2)
    };
    Settings {
        enabled: on("enabled", true),
        params: Params {
            reverb_attenuation_distance: num(REVERB_ATTENUATION) as f32,
            reverb_distance: num(REVERB_DISTANCE) as f32,
            block_absorption: num(BLOCK_ABSORPTION) as f32,
            occlusion_variation: num(OCCLUSION_VARIATION),
            underwater_filter: num(UNDERWATER) as f32,
            rays: num(RAYS) as usize,
            bounces: num(BOUNCES) as usize,
            non_full_block_factor: num(NON_FULL) as f32,
            max_occlusion_rays: num(OCCLUSION_RAYS) as usize,
            max_occlusion: num(MAX_OCCLUSION),
            strict_occlusion: on("strict_occlusion", false),
            evaluate_direction: on("sound_direction_evaluation", true),
            // Its name in the original says the opposite: on, it leaves the sounds in plain sight
            // where they are.
            redirect_non_occluded: on("redirect_non_occluded_sounds", true),
            max_distance: num(MAX_DISTANCE),
            default_reflectivity: num(DEFAULT_REFLECTIVITY) as f32,
        },
        tone: Tone {
            reverb_gain: num(REVERB_GAIN) as f32,
            reverb_brightness: num(REVERB_BRIGHTNESS) as f32,
            air_absorption: num(AIR_ABSORPTION) as f32,
        },
        default_occlusion: num(DEFAULT_OCCLUSION) as f32,
        ambient: on("evaluate_ambient_sounds", false),
        update_moving: on("update_moving_sounds", false),
        update_interval: num(INTERVAL) as u64,
        radius: num(RADIUS) as i32,
        budget: num(BUDGET) as u32,
        debug: on("debug_overlay", false),
    }
}
