# Sound Physics for Horizon

Walls muffle sounds, caves echo, and a sound around a corner comes from the opening. This is a
Horizon port of [Sound Physics Remastered](https://modrinth.com/mod/sound-physics-remastered) by
henkelmax ([source](https://github.com/henkelmax/sound-physics-remastered)), under the same
license, GPL-3.0. That mod continues
[Sound Physics Fabric](https://github.com/vlad2305m/Sound-Physics-Fabric) by vlad2305m, from
[Sound Physics](https://github.com/sonicether/Sound-Physics) by Sonic Ether. The acoustics, the
values of the blocks and the settings are theirs; this is the Rust code that brings them to
Horizon.

## What it does

- **Muffling.** Blocks between you and a sound take away its high notes and some of its volume.
  Wool stops more than stone, glass and snow stop little, slabs and fences stop less than whole
  blocks. A thin post doesn't hide a sound: nine lines are tried, and the clearest one counts.
- **Echo.** Rays fly from each sound and bounce off the blocks around it. Stone and metal ring,
  wool and moss don't; a small room answers at once, a large cave rings for seconds.
- **Direction.** A sound behind a wall is heard from the doorway or tunnel it reaches you through.
- **Water** muffles what you hear while you or the sound are in it, and air takes the high notes
  of far sounds.
- Only the client needs the mod. It works on any server.

The settings are on **Options > Mods > Sound Physics**, in English and Russian, with the
original's defaults.

## Values for single blocks and sounds

After the first world you join, the folder `horizon-mod-data/sound_physics/` holds three files in
the original's format. Each explains its lines; join a world again to apply a change.

- `occlusion.properties`: how much a block muffles, by its sounds (`WOOL=1.5`), by tag
  (`\#minecraft\:logs=1.0`) or by id (`minecraft\:oak_log=1.0`).
- `reflectivity.properties`: how much sound a block returns, in the same way.
- `sound_rates.properties`: how many of a sound are worked out in a tick; 0 leaves that sound as
  it is. Rain, thunder and goat horns are left alone, as in the original.

## Differences from the original

- **The echo's own sound.** The original tunes four echoes in OpenAL. Horizon has three fixed
  ones: a room, a hall and a cavern. The mod sends each sound to the nearest of them at a matched
  volume, so the echo is close to the original's but not the same.
- **Muffling** is a cutoff frequency here and a share of the high notes in OpenAL. The cutoffs are
  fitted to OpenAL Soft's filter, so it sounds close, not identical.
- **Music discs are left alone.** Horizon doesn't ask about them again as you walk away.
- A sound that starts behind a wall keeps the direction it started with; "Follow moving sounds"
  updates its muffling and echo, not its direction.
- Past a number of sounds in one tick (24, a setting), the rest are muffled without an echo.
- No "attenuation factor" and "sound distance allowance", which change how far sounds carry.
- No Simple Voice Chat support, no drawing of rays and no debug logs. "Show the numbers" lists the
  last sounds on screen instead.

## License

GPL-3.0-only, as the original. See LICENSE. The icon is the original's, resized. The changes from
the original: rewritten in Rust for Horizon in December 2026, with the differences above.
