// SPDX-License-Identifier: GPL-3.0-only
// Part of a port to Horizon of Sound Physics Remastered by henkelmax
// (https://github.com/henkelmax/sound-physics-remastered), GPL-3.0: the values of its
// OcclusionConfig, ReflectivityConfig and SoundRateConfig, and the format of their files.

//! How much sound each kind of block stops and returns, and which sounds are left alone.
//!
//! As in the original, a block's values follow the sounds it makes (wool, stone, glass), unless a
//! file names the block itself or a tag of it.

/// The kind of a block's sounds from its breaking sound: `wool` of `minecraft:block.wool.break`.
pub fn sound_type(break_sound: &str) -> &str {
    let path = break_sound.split_once(':').map_or(break_sound, |(_, path)| path);
    let path = path.strip_prefix("block.").unwrap_or(path);
    path.strip_suffix(".break").unwrap_or(path)
}

/// `OcclusionConfig.addDefaults`; None is the default of the settings.
pub fn default_occlusion(block: &str, sounds: &str) -> Option<f32> {
    match block {
        "minecraft:water" => return Some(0.25),
        "minecraft:lava" => return Some(0.75),
        "minecraft:jukebox" => return Some(0.0),
        _ => {}
    }
    Some(match sounds {
        "wool" => 1.5,
        "moss" => 0.75,
        "honey_block" => 0.5,
        "glass" | "snow" | "powder_snow" | "bamboo" | "bamboo_sapling" | "wet_grass"
        | "moss_carpet" => 0.1,
        "weeping_vines" | "twisting_vines" | "vine" | "sweet_berry_bush" | "spore_blossom"
        | "small_dripleaf" | "roots" | "pointed_dripstone" | "scaffolding" | "crop" | "fungus"
        | "large_amethyst_bud" | "medium_amethyst_bud" | "small_amethyst_bud" | "ladder"
        | "chain" => 0.0,
        _ => return None,
    })
}

/// `ReflectivityConfig.addDefaults`; None is the default of the settings.
pub fn default_reflectivity(sounds: &str) -> Option<f32> {
    Some(match sounds {
        "stone" | "netherite_block" | "tuff" | "amethyst_block" | "basalt" | "calcite"
        | "bone_block" | "deepslate" | "deepslate_bricks" | "deepslate_tiles"
        | "polished_deepslate" | "nether_bricks" => 1.5,
        "copper" | "metal" => 1.25,
        "netherrack" | "nether_gold_ore" | "nether_ore" => 1.1,
        "glass" => 0.75,
        "stem" | "wood" => 0.4,
        "gravel" | "grass" => 0.3,
        "soul_sand" | "soul_soil" | "coral_block" | "sand" => 0.2,
        "snow" => 0.15,
        "wool" | "honey_block" | "moss" => 0.1,
        _ => return None,
    })
}

/// `SoundRateConfig.createDefaultMap`: how many of a sound may be worked out in a tick. None is
/// no limit, 0 leaves the sound alone.
pub fn default_rate(sound: &str) -> Option<u32> {
    let path = sound.strip_prefix("minecraft:").unwrap_or(sound);
    let alone = matches!(path, "weather.rain" | "weather.rain.above" | "entity.lightning_bolt.thunder")
        || path.starts_with("item.goat_horn.sound.");
    alone.then_some(0)
}

/// What a line of a file is about.
#[derive(Clone, Debug, PartialEq)]
pub enum LineKey {
    /// `WOOL=1.5`: blocks with these sounds.
    Sounds(String),
    /// `\#minecraft\:logs=1.0`: blocks in this tag.
    Tagged(String),
    /// `minecraft\:oak_log=1.0`: this block.
    Named(String),
}

/// The lines of an `occlusion.properties` or `reflectivity.properties`, in the original's format.
/// Lines that don't read are passed by.
pub fn parse_blocks(text: &str) -> Vec<(LineKey, f32)> {
    entries(text)
        .filter_map(|(key, value)| {
            let value: f32 = value.parse().ok()?;
            if !value.is_finite() || value < 0.0 {
                return None;
            }
            let key = if let Some(tag) = key.strip_prefix('#') {
                LineKey::Tagged(with_namespace(tag)?)
            } else if key.contains(':') {
                LineKey::Named(with_namespace(&key)?)
            } else {
                let name = key.to_ascii_lowercase();
                LineKey::Sounds(if name == "amethyst" { "amethyst_block".into() } else { name })
            };
            Some((key, value.min(1024.0)))
        })
        .collect()
}

/// The lines of a `sound_rates.properties`: `minecraft\:entity.tnt.primed=4`; -1 is no limit.
pub fn parse_rates(text: &str) -> Vec<(String, Option<u32>)> {
    entries(text)
        .filter_map(|(key, value)| {
            let limit = match value.as_str() {
                "true" => None,
                "false" => Some(0),
                number => u32::try_from(number.parse::<i64>().ok()?).ok(),
            };
            Some((with_namespace(&key)?, limit))
        })
        .collect()
}

fn with_namespace(id: &str) -> Option<String> {
    let id = id.trim().to_ascii_lowercase();
    let fits = |c: char| c.is_ascii_alphanumeric() || "_-./:".contains(c);
    if id.is_empty() || !id.chars().all(fits) {
        return None;
    }
    Some(if id.contains(':') { id } else { format!("minecraft:{id}") })
}

/// `key=value` lines of a Java properties file. A line opening with a bare `#` is a comment, but
/// `#minecraft:logs=1.0`, which people write for the escaped `\#minecraft\:logs`, is taken too.
fn entries(text: &str) -> impl Iterator<Item = (String, String)> + '_ {
    text.lines().filter_map(|line| {
        let line = line.trim();
        let (key, value) = line.split_once('=')?;
        let comment = line.starts_with('#') && (key.contains(' ') || !key.contains(':'));
        if comment || line.starts_with('!') {
            return None;
        }
        let key: String = key.trim().chars().filter(|c| *c != '\\').collect();
        (!key.is_empty()).then(|| (key, value.trim().to_string()))
    })
}

/// The value a file gives a block: its own line's, else its first tag's, else its sounds'.
pub fn value_for(
    lines: &[(LineKey, f32)],
    block: &str,
    sounds: &str,
    in_tag: &mut dyn FnMut(&str) -> bool,
) -> Option<f32> {
    let last = |wanted: &dyn Fn(&LineKey) -> bool| {
        lines.iter().rev().find(|(key, _)| wanted(key)).map(|(_, value)| *value)
    };
    if let Some(value) = last(&|key| matches!(key, LineKey::Named(id) if id == block)) {
        return Some(value);
    }
    for (key, value) in lines {
        if let LineKey::Tagged(tag) = key
            && in_tag(tag)
        {
            return Some(*value);
        }
    }
    last(&|key| matches!(key, LineKey::Sounds(name) if name == sounds))
}

pub const OCCLUSION_FILE: &str = "\
# How much sound each block stops, on top of the mod's own values. 1.0 is a usual block, 0 is none.
# Как сильно блоки глушат звук, в дополнение к значениям мода. 1.0 - обычный блок, 0 - не глушит.
# Join a world again to apply. / Чтобы применить, перезайдите в мир.
#
# By the block's sounds / по звукам блока:   WOOL=1.5
# By tag / по тегу:                          \\#minecraft\\:logs=1.0
# By block / по блоку:                       minecraft\\:oak_log=1.0
";

pub const REFLECTIVITY_FILE: &str = "\
# How much sound each block returns, on top of the mod's own values. 1.5 is stone, 0.1 is wool.
# Как сильно блоки отражают звук, в дополнение к значениям мода. 1.5 - камень, 0.1 - шерсть.
# Join a world again to apply. / Чтобы применить, перезайдите в мир.
#
# By the block's sounds / по звукам блока:   STONE=1.5
# By tag / по тегу:                          \\#minecraft\\:planks=0.4
# By block / по блоку:                       minecraft\\:oak_log=0.4
";

pub const RATES_FILE: &str = "\
# How many of a sound are worked out in one tick. -1 is no limit, 0 leaves the sound as it is.
# Сколько одинаковых звуков обрабатывать за тик. -1 - без ограничений, 0 - не трогать этот звук.
# Join a world again to apply. / Чтобы применить, перезайдите в мир.
#
# Example / пример:   minecraft\\:entity.generic.explode=4
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_of_sounds_comes_from_the_breaking_sound() {
        assert_eq!(sound_type("minecraft:block.wool.break"), "wool");
        assert_eq!(sound_type("block.amethyst_block.break"), "amethyst_block");
        assert_eq!(sound_type("mymod:thing"), "thing");
        assert_eq!(sound_type(""), "");
    }

    #[test]
    fn the_original_values() {
        assert_eq!(default_occlusion("minecraft:white_wool", "wool"), Some(1.5));
        assert_eq!(default_occlusion("minecraft:stone", "stone"), None);
        assert_eq!(default_occlusion("minecraft:water", ""), Some(0.25));
        assert_eq!(default_occlusion("minecraft:jukebox", "wood"), Some(0.0));
        assert_eq!(default_reflectivity("stone"), Some(1.5));
        assert_eq!(default_reflectivity("wool"), Some(0.1));
        assert_eq!(default_reflectivity("cherry_wood"), None);
    }

    #[test]
    fn rain_thunder_and_horns_are_left_alone() {
        assert_eq!(default_rate("minecraft:weather.rain"), Some(0));
        assert_eq!(default_rate("minecraft:entity.lightning_bolt.thunder"), Some(0));
        assert_eq!(default_rate("minecraft:item.goat_horn.sound.3"), Some(0));
        assert_eq!(default_rate("minecraft:entity.pig.ambient"), None);
    }

    #[test]
    fn the_files_read_as_the_originals_do() {
        let text = "# a comment = 3\n#\nWOOL=2\n\\#minecraft\\:logs=1.25\n#minecraft:planks=0.5\n\
                    minecraft\\:oak_log=3.0\nAMETHYST=1\nbad\nSAND=x\nMUD=-1\nDIRT=NaN\n";
        assert_eq!(
            parse_blocks(text),
            [
                (LineKey::Sounds("wool".into()), 2.0),
                (LineKey::Tagged("minecraft:logs".into()), 1.25),
                (LineKey::Tagged("minecraft:planks".into()), 0.5),
                (LineKey::Named("minecraft:oak_log".into()), 3.0),
                (LineKey::Sounds("amethyst_block".into()), 1.0),
            ]
        );
        for shipped in [OCCLUSION_FILE, REFLECTIVITY_FILE] {
            assert_eq!(parse_blocks(shipped), []);
        }
        assert_eq!(parse_rates(RATES_FILE), []);
        assert_eq!(
            parse_rates("minecraft\\:a.b=4\nc.d=-1\ne=false\nf=true\ng=many\n"),
            [
                ("minecraft:a.b".into(), Some(4)),
                ("minecraft:c.d".into(), None),
                ("minecraft:e".into(), Some(0)),
                ("minecraft:f".into(), None),
            ]
        );
    }

    #[test]
    fn a_block_goes_before_its_tag_and_its_sounds() {
        let lines = parse_blocks("WOOD=1\n\\#minecraft\\:logs=2\nminecraft\\:oak_log=3\n");
        let mut logs = |tag: &str| tag == "minecraft:logs";
        assert_eq!(value_for(&lines, "minecraft:oak_log", "wood", &mut logs), Some(3.0));
        assert_eq!(value_for(&lines, "minecraft:birch_log", "wood", &mut logs), Some(2.0));
        assert_eq!(value_for(&lines, "minecraft:oak_planks", "wood", &mut |_| false), Some(1.0));
        assert_eq!(value_for(&lines, "minecraft:stone", "stone", &mut |_| false), None);
    }
}
