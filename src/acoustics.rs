// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) Sonic Ether, vlad2305m, henkelmax and the contributors of Sound Physics Remastered
// Ported to Rust from SoundPhysics.java and ReflectedAudio.java of Sound Physics Remastered
// (https://github.com/henkelmax/sound-physics-remastered), GPL-3.0.

//! What a place does to a sound: how much the blocks in between swallow, how much echo comes
//! back, and from where the sound seems to come.

use crate::scene::{Face, Strike, Soundscape, V3, add, dot, floor, length, normalize, scale, sub};

/// The settings the maths reads, with the original's names and defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub reverb_attenuation_distance: f32,
    pub reverb_distance: f32,
    pub block_absorption: f32,
    pub occlusion_variation: f64,
    pub underwater_filter: f32,
    pub rays: usize,
    pub bounces: usize,
    pub non_full_block_factor: f32,
    pub max_occlusion_rays: usize,
    pub max_occlusion: f64,
    pub strict_occlusion: bool,
    pub evaluate_direction: bool,
    pub redirect_non_occluded: bool,
    pub max_distance: f64,
    pub default_reflectivity: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            reverb_attenuation_distance: 0.0,
            reverb_distance: 1.5,
            block_absorption: 1.0,
            occlusion_variation: 0.35,
            underwater_filter: 0.9,
            rays: 32,
            bounces: 4,
            non_full_block_factor: 0.25,
            max_occlusion_rays: 16,
            max_occlusion: 64.0,
            strict_occlusion: false,
            evaluate_direction: true,
            redirect_non_occluded: true,
            max_distance: 512.0,
            default_reflectivity: 0.5,
        }
    }
}

/// A sound to work out.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub at: V3,
    /// A block makes it, so it sits inside one: more of the way around it is tried.
    pub block: bool,
    /// How far it carries, in blocks.
    pub range: f64,
}

/// Who hears it.
#[derive(Clone, Copy, Debug)]
pub struct Listener {
    pub at: V3,
    pub under_water: bool,
}

/// What the original gives OpenAL for a sound. A cutoff here is how much of the high notes is
/// left, 1 for all of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Acoustics {
    pub occlusion: f64,
    pub direct_gain: f32,
    pub direct_cutoff: f32,
    /// How much goes to the four echoes, from the shortest to the longest.
    pub sends: [f32; 4],
    pub cutoffs: [f32; 4],
    /// Which way the sound comes from, when that isn't straight from its source.
    pub from: Option<V3>,
}

const PHI: f32 = 1.618_034;
/// How far a ray flies.
const RAY_LENGTH: f64 = 256.0;

/// `SoundPhysics.evaluateEnvironment`. Without `echo` only the blocks in between count, which is
/// a small part of the work.
pub fn evaluate(scene: &Soundscape, p: &Params, source: Source, listener: Listener, echo: bool) -> Acoustics {
    let absorption = p.block_absorption * 3.0;
    let occlusion = occlusion(scene, p, source, listener.at);
    let through = (-occlusion * f64::from(absorption)).exp() as f32;
    let mut direct_cutoff = through;
    let in_water = listener.under_water || scene.in_water(source.at);
    if in_water {
        direct_cutoff *= 1.0 - p.underwater_filter;
    }
    if !echo {
        return Acoustics {
            occlusion,
            direct_gain: direct_cutoff.powf(0.1),
            direct_cutoff,
            sends: [0.0; 4],
            cutoffs: [1.0; 4],
            from: None,
        };
    }

    let rays = p.rays.clamp(1, 256);
    let bounces = p.bounces.clamp(2, 64);
    let share = 1.0 / (rays * bounces) as f32;
    let mut heard = Reflections::new(p, occlusion);
    heard.direct = open_way(scene, source.at, listener.at);
    let mut sends = [0.0f32; 4];
    let mut returned = vec![0.0f32; bounces];
    let turn = PHI * std::f32::consts::PI * 2.0;
    let source_block = floor(source.at);

    for i in 0..rays {
        let longitude = f64::from(turn * i as f32);
        let latitude = f64::from((i as f32 / rays as f32 * 2.0 - 1.0).asin());
        let mut way = [
            latitude.cos() * longitude.cos(),
            latitude.cos() * longitude.sin(),
            latitude.sin(),
        ];
        let end = add(source.at, scale(way, RAY_LENGTH));
        let Some(mut hit) = scene.cast(source.at, end, Some(source_block)) else { continue };
        let mut travelled = length(sub(hit.at, source.at)) as f32;
        if let Some(open) = open_way_from(scene, &hit, listener.at) {
            heard.reflected(open, travelled);
        }
        for ratio in returned.iter_mut() {
            way = reflect(way, hit.face);
            let end = add(hit.at, scale(way, RAY_LENGTH));
            let reflectivity =
                scene.material(hit.block).map_or(p.default_reflectivity, |m| m.reflectivity);
            let energy = 0.25 * (reflectivity * 0.75 + 0.25);
            let next = scene.cast(hit.at, end, Some(hit.block));
            match next {
                None => travelled += length(sub(listener.at, hit.at)) as f32,
                Some(next) => {
                    *ratio += reflectivity;
                    travelled += length(sub(next.at, hit.at)) as f32;
                    hit = next;
                    if let Some(open) = open_way_from(scene, &next, listener.at) {
                        heard.reflected(open, travelled);
                    }
                }
            }
            if travelled >= p.reverb_attenuation_distance {
                let delay = travelled.max(0.0) * 0.12 * reflectivity;
                let near = |to: f32| 1.0 - (delay - to).abs().clamp(0.0, 1.0);
                sends[0] += near(0.0) * energy * 6.4 * share;
                sends[1] += near(1.0) * energy * 12.8 * share;
                sends[2] += near(2.0) * energy * 12.8 * share;
                sends[3] += (delay - 2.0).clamp(0.0, 1.0) * energy * 12.8 * share;
            }
            if next.is_none() {
                break;
            }
        }
    }
    for ratio in &mut returned {
        *ratio /= rays as f32;
    }

    // Reflections that reach the listener carry the high notes around the blocks in between.
    let shared = heard.count as f32 * 64.0 * share;
    let weights = [20.0, 15.0, 10.0, 10.0].map(|most: f32| (shared / most).clamp(0.0, 1.0));
    let mut cutoffs = weights.map(|w| through * (1.0 - w) + w);
    let average = weights.iter().sum::<f32>() * 0.25;
    let direct_cutoff = direct_cutoff.max(average.sqrt() * 0.2);

    sends[1] *= returned[1];
    if let Some(ratio) = returned.get(2) {
        sends[2] *= ratio.powi(3);
    }
    if let Some(ratio) = returned.get(3) {
        sends[3] *= ratio.powi(4);
    }
    sends[0] = sends[0].clamp(0.0, 1.0);
    sends[1] = sends[1].clamp(0.0, 1.0);
    sends[2] = (sends[2] * 1.05 - 0.05).clamp(0.0, 1.0);
    sends[3] = (sends[3] * 1.05 - 0.05).clamp(0.0, 1.0);

    let distance = length(sub(listener.at, source.at));
    let reach = (source.range * f64::from(p.reverb_distance)).max(1.0e-3);
    let near = 1.0 - (distance / reach).min(1.0) as f32;
    for (send, cutoff) in sends.iter_mut().zip(&mut cutoffs) {
        *send *= cutoff.powf(0.1) * near;
        if in_water {
            *cutoff *= 0.4;
        }
    }
    Acoustics {
        occlusion,
        direct_gain: direct_cutoff.powf(0.1),
        direct_cutoff,
        sends,
        cutoffs,
        from: heard.direction(),
    }
}

/// `calculateOcclusion`: the easiest of nine ways past the blocks in between, so a post doesn't
/// hide what is behind it.
fn occlusion(scene: &Soundscape, p: &Params, source: Source, listener: V3) -> f64 {
    let mut least = occlusion_along(scene, p, source.at, listener);
    let spread = if source.block { p.occlusion_variation.max(0.49) } else { p.occlusion_variation };
    if !p.strict_occlusion && spread > 0.0 {
        for corner in 0..8 {
            if least <= 0.0 {
                break;
            }
            let side = |bit: i32| if corner & bit == 0 { -spread } else { spread };
            let offset = [side(1), side(2), side(4)];
            least = least.min(occlusion_along(scene, p, add(source.at, offset), add(listener, offset)));
        }
    }
    least.min(p.max_occlusion)
}

/// `runOcclusion`: what the blocks on one straight way add up to.
fn occlusion_along(scene: &Soundscape, p: &Params, from: V3, to: V3) -> f64 {
    let mut total = 0.0;
    let mut at = from;
    let mut last = floor(from);
    for _ in 0..p.max_occlusion_rays.clamp(1, 1024) {
        let Some(hit) = scene.cast(at, to, Some(last)) else { break };
        last = hit.block;
        at = hit.at;
        let Some(material) = scene.material(hit.block) else { continue };
        let middle = hit.block.map(|v| f64::from(v) + 0.5);
        let side = Face::nearest(sub(at, middle));
        let whole = material.sturdy[side as usize];
        total += f64::from(material.occlusion * if whole { 1.0 } else { p.non_full_block_factor });
        if total > p.max_occlusion {
            break;
        }
    }
    total
}

/// The way from the listener to a point with nothing in between, or None.
fn open_way(scene: &Soundscape, from: V3, listener: V3) -> Option<V3> {
    scene.cast(from, listener, None).is_none().then(|| sub(from, listener))
}

fn open_way_from(scene: &Soundscape, hit: &Strike, listener: V3) -> Option<V3> {
    open_way(scene, add(hit.at, scale(hit.face.normal(), 0.001)), listener)
}

fn reflect(way: V3, face: Face) -> V3 {
    let normal = face.normal();
    sub(way, scale(normal, 2.0 * dot(way, normal)))
}

/// `ReflectedAudio`: the reflections the listener has an open way to.
struct Reflections {
    direct: Option<V3>,
    evaluate: bool,
    farthest: f64,
    count: u32,
    sum: V3,
}

impl Reflections {
    fn new(p: &Params, occlusion: f64) -> Self {
        Reflections {
            direct: None,
            evaluate: p.evaluate_direction && (occlusion > 0.0 || !p.redirect_non_occluded),
            farthest: p.max_distance,
            count: 0,
            sum: [0.0; 3],
        }
    }

    fn reflected(&mut self, way: V3, travelled: f32) {
        let whole = f64::from(travelled) + length(way);
        if whole <= 0.0 || whole > self.farthest {
            return;
        }
        self.count += 1;
        if self.evaluate {
            self.sum = add(self.sum, scale(normalize(way), 1.0 / (whole * whole)));
        }
    }

    /// The average way the reflections came, the shorter ones counting for more.
    fn direction(&self) -> Option<V3> {
        if !self.evaluate || self.count == 0 {
            return None;
        }
        let way = normalize(add(self.sum, self.direct.map_or([0.0; 3], normalize)));
        (length(way) >= 0.5).then_some(way)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::PASSABLE;
    use crate::scene::tests::{STONE, WATER, WOOL, fill, open};

    fn source(at: V3) -> Source {
        Source { at, block: false, range: 16.0 }
    }

    fn listener(at: V3) -> Listener {
        Listener { at, under_water: false }
    }

    /// Walls of `id` around `size` blocks from (0, 64, 0) up.
    fn room(id: u16, size: [i32; 3]) -> Soundscape {
        let mut scene = open(4);
        fill(&mut scene, [-1, 63, -1], [size[0], 64 + size[1], size[2]], id);
        fill(&mut scene, [0, 64, 0], [size[0] - 1, 63 + size[1], size[2] - 1], PASSABLE);
        scene
    }

    #[test]
    fn open_air_leaves_a_sound_alone() {
        let a = evaluate(&open(4), &Params::default(), source([0.5, 90.0, 0.5]), listener([8.5, 91.0, 0.5]), true);
        assert_eq!((a.occlusion, a.sends, a.from), (0.0, [0.0; 4], None));
        assert_eq!((a.direct_cutoff, a.direct_gain), (1.0, 1.0));
    }

    #[test]
    fn a_wall_muffles_and_a_thicker_wall_muffles_more() {
        let p = Params::default();
        let mut last = 1.0;
        for thick in 1..=3 {
            let mut scene = open(4);
            fill(&mut scene, [5, 40, -40], [4 + thick, 110, 40], STONE);
            let a = evaluate(&scene, &p, source([0.5, 66.0, 0.5]), listener([12.5, 65.6, 0.5]), true);
            assert_eq!(a.occlusion, f64::from(thick));
            assert!(a.direct_cutoff < last && a.direct_gain < 1.0, "{a:?}");
            last = a.direct_cutoff;
        }
    }

    #[test]
    fn a_post_hides_nothing_unless_strict() {
        let mut scene = open(4);
        fill(&mut scene, [5, 60, 0], [5, 70, 0], STONE);
        let mut p = Params { occlusion_variation: 0.6, ..Params::default() };
        let from = source([0.5, 66.0, 0.5]);
        assert_eq!(evaluate(&scene, &p, from, listener([10.5, 66.0, 0.5]), false).occlusion, 0.0);
        p.strict_occlusion = true;
        assert_eq!(evaluate(&scene, &p, from, listener([10.5, 66.0, 0.5]), false).occlusion, 1.0);
    }

    #[test]
    fn stone_rings_and_wool_does_not() {
        let p = Params::default();
        let total = |id| {
            let scene = room(id, [12, 6, 12]);
            let a = evaluate(&scene, &p, source([2.5, 65.0, 2.5]), listener([8.5, 65.6, 8.5]), true);
            assert_eq!(a.occlusion, 0.0);
            a.sends[1] + a.sends[2] + a.sends[3]
        };
        let (stone, wool) = (total(STONE), total(WOOL));
        assert!(stone > 0.2, "{stone}");
        assert!(wool < stone * 0.1, "{wool} of {stone}");
    }

    #[test]
    fn a_bigger_cave_rings_longer() {
        let p = Params::default();
        let sends = |size: [i32; 3]| {
            let at = [f64::from(size[0]) * 0.5, 65.0, f64::from(size[2]) * 0.5];
            let to = [at[0] + 1.5, 65.6, at[2] + 0.3];
            evaluate(&room(STONE, size), &p, source(at), listener(to), true).sends
        };
        let (small, large) = (sends([4, 3, 4]), sends([40, 20, 40]));
        println!("small {small:?} large {large:?}");
        assert!(small[1] > small[3], "{small:?}");
        assert!(large[3] > large[1] && large[3] > small[3], "{large:?}");
    }

    #[test]
    fn a_sound_around_a_corner_comes_through_the_opening() {
        // A wall along x = 5 with a doorway to the south of both.
        let mut scene = room(STONE, [11, 5, 20]);
        fill(&mut scene, [5, 64, 0], [5, 68, 19], STONE);
        fill(&mut scene, [5, 64, 12], [5, 66, 14], PASSABLE);
        let p = Params { rays: 64, bounces: 6, ..Params::default() };
        let (from, to) = ([2.5, 65.5, 8.5], [8.5, 65.5, 8.5]);
        let a = evaluate(&scene, &p, source(from), listener(to), true);
        assert!(a.occlusion > 0.0);
        let way = a.from.expect("heard through the doorway");
        // Straight to the source is -x; the doorway is at +z.
        assert!(way[2] > 0.2, "{way:?}");
        assert!((length(way) - 1.0).abs() < 1e-6);
        let still = Params { evaluate_direction: false, ..p };
        assert_eq!(evaluate(&scene, &still, source(from), listener(to), true).from, None);
    }

    #[test]
    fn water_takes_the_high_notes() {
        let mut scene = open(4);
        fill(&mut scene, [-20, 40, -20], [20, 70, 20], WATER);
        let p = Params::default();
        let under = Listener { at: [4.5, 60.0, 0.5], under_water: true };
        let a = evaluate(&scene, &p, source([0.5, 60.0, 0.5]), under, true);
        assert!(a.direct_cutoff < 0.21, "{a:?}");
        // Four blocks of water on the way, and water has no whole faces.
        assert!((a.occlusion - 0.25).abs() < 1e-6, "{}", a.occlusion);
    }

    #[test]
    fn echo_fades_with_distance_and_can_be_turned_down() {
        let scene = room(STONE, [40, 10, 40]);
        let p = Params::default();
        let sum = |x: f64, p: &Params| -> f32 {
            evaluate(&scene, p, source([1.5, 66.0, 20.5]), listener([x, 66.0, 20.5]), true).sends.iter().sum()
        };
        assert!(sum(5.5, &p) > sum(18.5, &p));
        assert_eq!(sum(30.5, &p), 0.0, "past range x reverb distance");
        let far = Params { reverb_attenuation_distance: 5000.0, ..p.clone() };
        assert_eq!(sum(5.5, &far), 0.0);
    }

    #[test]
    fn nothing_is_ever_out_of_range() {
        let mut scene = room(STONE, [9, 4, 7]);
        fill(&mut scene, [3, 64, 2], [3, 66, 3], WATER);
        let p = Params { block_absorption: 4.0, max_occlusion: 1024.0, ..Params::default() };
        for i in 0..200 {
            let t = f64::from(i) * 0.37;
            let at = [t.sin() * 14.0 + 4.0, 65.0 + (t * 1.7).cos() * 4.0, (t * 0.6).cos() * 14.0 + 3.0];
            let to = [(t * 1.3).cos() * 6.0 + 4.0, 65.6, (t * 0.9).sin() * 6.0 + 3.0];
            let a = evaluate(&scene, &p, source(at), listener(to), true);
            let unit = |v: f32| (0.0..=1.0).contains(&v);
            assert!(unit(a.direct_cutoff) && unit(a.direct_gain), "{a:?}");
            assert!(a.sends.iter().chain(&a.cutoffs).all(|v| unit(*v)), "{a:?}");
            assert!(a.from.is_none_or(|w| (length(w) - 1.0).abs() < 1e-6));
        }
        // On the very spot.
        let at = [6.5, 65.5, 3.5];
        assert!(evaluate(&scene, &p, source(at), listener(at), true).direct_cutoff > 0.9);
    }

    #[test]
    fn a_sound_is_worked_out_fast_enough() {
        let scene = room(STONE, [40, 20, 40]);
        let p = Params::default();
        let start = std::time::Instant::now();
        let mut sum = 0.0;
        for i in 0..200 {
            let at = [2.5 + f64::from(i % 30), 66.0, 5.5];
            sum += evaluate(&scene, &p, source(at), listener([20.5, 65.6, 20.5]), true).sends[3];
        }
        let each = start.elapsed().as_micros() / 200;
        println!("{each} us a sound in a large cave ({sum})");
        assert!(each < 20_000);
    }
}
