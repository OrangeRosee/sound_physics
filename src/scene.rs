// SPDX-License-Identifier: GPL-3.0-only
// Part of a port to Horizon of Sound Physics Remastered by henkelmax
// (https://github.com/henkelmax/sound-physics-remastered), GPL-3.0.

//! The blocks around the listener as sound sees them, and rays through them.
//!
//! The sound engine asks for a sound's effects with no world at hand, so the mod keeps its own
//! copy of the nearby blocks (the original clones the level for the same reason). A block here is
//! only what a ray needs: its collision boxes, its fluid, and how it swallows and returns sound.

pub type V3 = [f64; 3];

/// An index into [`Soundscape::materials`]. [`PASSABLE`] is every block a ray doesn't notice.
pub type MaterialId = u16;
pub const PASSABLE: MaterialId = 0;

/// Down, up, north, south, west, east.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Face {
    pub const ALL: [Face; 6] = [Face::Down, Face::Up, Face::North, Face::South, Face::West, Face::East];

    pub fn normal(self) -> V3 {
        match self {
            Face::Down => [0.0, -1.0, 0.0],
            Face::Up => [0.0, 1.0, 0.0],
            Face::North => [0.0, 0.0, -1.0],
            Face::South => [0.0, 0.0, 1.0],
            Face::West => [-1.0, 0.0, 0.0],
            Face::East => [1.0, 0.0, 0.0],
        }
    }

    /// The face nearest to a direction (`Direction.getApproximateNearest`).
    pub fn nearest(dir: V3) -> Face {
        let mut best = (f64::MIN, Face::North);
        for face in Face::ALL {
            let along = dot(dir, face.normal());
            if along > best.0 {
                best = (along, face);
            }
        }
        best.1
    }

    fn of_axis(axis: usize, positive: bool) -> Face {
        match (axis, positive) {
            (0, false) => Face::West,
            (0, true) => Face::East,
            (1, false) => Face::Down,
            (1, true) => Face::Up,
            (2, false) => Face::North,
            _ => Face::South,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Nothing to collide with.
    Empty,
    Full,
    /// Boxes inside the block, `[min_x, min_y, min_z, max_x, max_y, max_z]`.
    Boxes(Box<[[f64; 6]]>),
}

const UNIT: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

impl Shape {
    pub fn from_boxes(boxes: &[[f64; 6]]) -> Shape {
        match boxes {
            [] => Shape::Empty,
            [one] if (0..3).all(|i| one[i] <= 1e-6 && one[i + 3] >= 1.0 - 1e-6) => Shape::Full,
            many => Shape::Boxes(many.into()),
        }
    }
}

/// One kind of block, as sound meets it.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub shape: Shape,
    /// How high its fluid stands, 0 for none.
    pub fluid: f64,
    pub water: bool,
    /// How much of a sound it stops.
    pub occlusion: f32,
    /// How much of a sound it sends back.
    pub reflectivity: f32,
    /// Which faces are whole squares, in [`Face`]'s order.
    pub sturdy: [bool; 6],
}

impl Material {
    pub fn passable() -> Material {
        Material {
            shape: Shape::Empty,
            fluid: 0.0,
            water: false,
            occlusion: 0.0,
            reflectivity: 0.0,
            sturdy: [false; 6],
        }
    }
}

/// 16 x 16 x 16 blocks, `(y << 8) | (z << 4) | x`.
#[derive(Clone, Debug, PartialEq)]
pub enum Section {
    Uniform(MaterialId),
    Blocks(Box<[MaterialId]>),
}

impl Section {
    /// A section from its 4096 blocks, kept small when they are all the same to sound.
    pub fn new(blocks: Vec<MaterialId>) -> Section {
        match blocks.first() {
            Some(first) if blocks.len() == 4096 => {
                if blocks.iter().all(|b| b == first) {
                    Section::Uniform(*first)
                } else {
                    Section::Blocks(blocks.into())
                }
            }
            _ => Section::Uniform(PASSABLE),
        }
    }

    fn get(&self, at: usize) -> MaterialId {
        match self {
            Section::Uniform(id) => *id,
            Section::Blocks(blocks) => blocks.get(at).copied().unwrap_or(PASSABLE),
        }
    }

    fn set(&mut self, at: usize, id: MaterialId) {
        if let Section::Uniform(all) = self {
            if *all == id {
                return;
            }
            *self = Section::Blocks(vec![*all; 4096].into());
        }
        if let Section::Blocks(blocks) = self
            && let Some(slot) = blocks.get_mut(at)
        {
            *slot = id;
        }
    }
}

/// A chunk's sections, bottom to top.
#[derive(Clone, Debug)]
pub struct Column {
    /// The y of the lowest section, in sections.
    pub lowest: i32,
    pub sections: Vec<Section>,
}

/// Where a ray met a block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    pub block: [i32; 3],
    pub at: V3,
    pub face: Face,
}

/// The chunks around the listener, `radius` of them each way.
pub struct Soundscape {
    pub materials: Vec<Material>,
    radius: i32,
    centre: [i32; 2],
    columns: Vec<Option<Column>>,
}

impl Default for Soundscape {
    fn default() -> Self {
        Soundscape::new(4)
    }
}

impl Soundscape {
    pub fn new(radius: i32) -> Soundscape {
        let radius = radius.clamp(1, 16);
        let side = (radius * 2 + 1) as usize;
        let mut columns = Vec::new();
        columns.resize_with(side * side, || None);
        Soundscape { materials: vec![Material::passable()], radius, centre: [0, 0], columns }
    }

    pub fn radius(&self) -> i32 {
        self.radius
    }

    /// Forgets every block, and every material with them.
    pub fn clear(&mut self) {
        *self = Soundscape::new(self.radius);
    }

    fn slot(&self, chunk: [i32; 2]) -> Option<usize> {
        let x = i64::from(chunk[0]) - i64::from(self.centre[0]) + i64::from(self.radius);
        let z = i64::from(chunk[1]) - i64::from(self.centre[1]) + i64::from(self.radius);
        let side = i64::from(self.radius) * 2 + 1;
        ((0..side).contains(&x) && (0..side).contains(&z)).then(|| (z * side + x) as usize)
    }

    /// Moves the middle to `chunk`, keeping the columns still in range.
    pub fn recentre(&mut self, chunk: [i32; 2]) {
        if chunk == self.centre {
            return;
        }
        let side = self.radius * 2 + 1;
        let old_centre = self.centre;
        let mut old = std::mem::take(&mut self.columns);
        self.centre = chunk;
        self.columns.resize_with((side * side) as usize, || None);
        for (i, column) in old.iter_mut().enumerate() {
            let i = i as i32;
            let at = [
                old_centre[0] - self.radius + i % side,
                old_centre[1] - self.radius + i / side,
            ];
            if column.is_some()
                && let Some(slot) = self.slot(at)
            {
                self.columns[slot] = column.take();
            }
        }
    }

    pub fn has(&self, chunk: [i32; 2]) -> bool {
        self.slot(chunk).is_some_and(|s| self.columns[s].is_some())
    }

    pub fn put(&mut self, chunk: [i32; 2], column: Column) {
        if let Some(slot) = self.slot(chunk) {
            self.columns[slot] = Some(column);
        }
    }

    pub fn remove(&mut self, chunk: [i32; 2]) {
        if let Some(slot) = self.slot(chunk) {
            self.columns[slot] = None;
        }
    }

    /// The chunks in range that aren't here yet, the nearest first.
    pub fn missing(&self) -> Vec<[i32; 2]> {
        let mut out = Vec::new();
        for dz in -self.radius..=self.radius {
            for dx in -self.radius..=self.radius {
                let chunk = [self.centre[0].wrapping_add(dx), self.centre[1].wrapping_add(dz)];
                if !self.has(chunk) {
                    out.push((dx * dx + dz * dz, chunk));
                }
            }
        }
        out.sort_by_key(|(distance, _)| *distance);
        out.into_iter().map(|(_, chunk)| chunk).collect()
    }

    pub fn set_block(&mut self, at: [i32; 3], id: MaterialId) {
        let Some(slot) = self.slot([at[0] >> 4, at[2] >> 4]) else { return };
        let Some(column) = self.columns[slot].as_mut() else { return };
        let index = (at[1] >> 4) - column.lowest;
        if let Ok(index) = usize::try_from(index)
            && let Some(section) = column.sections.get_mut(index)
        {
            section.set(cell(at), id);
        }
    }

    /// Whether the block's chunk is here, whatever stands in it.
    pub fn knows(&self, at: V3) -> bool {
        let block = floor(at);
        self.has([block[0] >> 4, block[2] >> 4])
    }

    pub fn block(&self, at: [i32; 3]) -> MaterialId {
        let Some(slot) = self.slot([at[0] >> 4, at[2] >> 4]) else { return PASSABLE };
        let Some(column) = &self.columns[slot] else { return PASSABLE };
        let index = (at[1] >> 4) - column.lowest;
        usize::try_from(index)
            .ok()
            .and_then(|i| column.sections.get(i))
            .map_or(PASSABLE, |section| section.get(cell(at)))
    }

    pub fn material(&self, at: [i32; 3]) -> Option<&Material> {
        match self.block(at) {
            PASSABLE => None,
            id => self.materials.get(usize::from(id)),
        }
    }

    /// Whether a ray going this way from `block` can no longer come over a chunk in range.
    fn leaves(&self, block: [i32; 3], step: [i32; 3]) -> bool {
        [(0usize, 0usize), (2, 1)].iter().any(|&(axis, centre)| {
            let low = (self.centre[centre] - self.radius) * 16;
            let high = (self.centre[centre] + self.radius + 1) * 16;
            (block[axis] < low && step[axis] <= 0) || (block[axis] >= high && step[axis] >= 0)
        })
    }

    /// The first block between two points, collision boxes and fluids alike, passing `ignore` by.
    /// Unknown chunks are open air.
    pub fn cast(&self, from: V3, to: V3, ignore: Option<[i32; 3]>) -> Option<Strike> {
        if !from.iter().chain(&to).all(|v| v.is_finite() && v.abs() < 3.0e7) {
            return None;
        }
        let delta = sub(to, from);
        if dot(delta, delta) < 1.0e-14 {
            return None;
        }
        // `BlockGetter.traverseBlocks` starts a hair before the ray and ends a hair after it.
        let start = add(from, scale(delta, -1.0e-7));
        let end = add(to, scale(delta, 1.0e-7));
        let way = sub(end, start);
        let mut block = floor(start);
        let mut step = [0i32; 3];
        let mut next = [f64::INFINITY; 3];
        let mut stride = [f64::INFINITY; 3];
        for i in 0..3 {
            if way[i] > 0.0 {
                step[i] = 1;
                stride[i] = 1.0 / way[i];
                next[i] = stride[i] * (f64::from(block[i]) + 1.0 - start[i]);
            } else if way[i] < 0.0 {
                step[i] = -1;
                stride[i] = -1.0 / way[i];
                next[i] = stride[i] * (start[i] - f64::from(block[i]));
            }
        }
        // At most one step for each block the ray can cross.
        let most = (way[0].abs() + way[1].abs() + way[2].abs()) as i64 + 4;
        for _ in 0..most {
            if Some(block) != ignore
                && let Some(hit) = self.clip(block, from, delta)
            {
                return Some(hit);
            }
            let axis = if next[0] < next[1] {
                if next[0] < next[2] { 0 } else { 2 }
            } else if next[1] < next[2] {
                1
            } else {
                2
            };
            if next[axis] > 1.0 || self.leaves(block, step) {
                return None;
            }
            block[axis] += step[axis];
            next[axis] += stride[axis];
        }
        None
    }

    /// The ray against one block: the nearer of its collision and its fluid.
    fn clip(&self, block: [i32; 3], from: V3, delta: V3) -> Option<Strike> {
        let material = self.material(block)?;
        let corner = [f64::from(block[0]), f64::from(block[1]), f64::from(block[2])];
        let local = sub(from, corner);
        let mut best = match &material.shape {
            Shape::Empty => None,
            Shape::Full => clip_boxes(&[UNIT], local, delta),
            Shape::Boxes(boxes) => clip_boxes(boxes, local, delta),
        };
        if material.fluid > 0.0 {
            // Fluid under more fluid fills its block.
            let above = self.material([block[0], block[1] + 1, block[2]]);
            let top = if above.is_some_and(|m| m.fluid > 0.0) { 1.0 } else { material.fluid };
            if let Some(hit) = clip_boxes(&[[0.0, 0.0, 0.0, 1.0, top, 1.0]], local, delta)
                && best.is_none_or(|(t, _)| hit.0 < t)
            {
                best = Some(hit);
            }
        }
        best.map(|(t, face)| Strike { block, at: add(from, scale(delta, t)), face })
    }

    /// Whether a point is in a block of water.
    pub fn in_water(&self, at: V3) -> bool {
        self.material(floor(at)).is_some_and(|m| m.water)
    }
}

fn cell(at: [i32; 3]) -> usize {
    (((at[1] & 15) << 8) | ((at[2] & 15) << 4) | (at[0] & 15)) as usize
}

/// A ray against boxes in the same space (`VoxelShape.clip`): how far along it, and which face.
fn clip_boxes(boxes: &[[f64; 6]], from: V3, delta: V3) -> Option<(f64, Face)> {
    // A ray that begins inside is stopped at once, facing back the way it came.
    let probe = add(from, scale(delta, 0.001));
    if boxes.iter().any(|b| (0..3).all(|i| probe[i] >= b[i] && probe[i] < b[i + 3])) {
        // A long ray's probe can jump into a block it only comes to: then its face is what counts.
        let inside = boxes.iter().any(|b| (0..3).all(|i| from[i] >= b[i] && from[i] <= b[i + 3]));
        if inside {
            return Some((0.001, Face::nearest(scale(delta, -1.0))));
        }
    }
    let mut best: Option<(f64, Face)> = None;
    for b in boxes {
        let mut enter = (f64::NEG_INFINITY, 0usize);
        let mut leave = f64::INFINITY;
        let mut misses = false;
        for i in 0..3 {
            if delta[i].abs() < 1.0e-12 {
                misses |= from[i] < b[i] || from[i] > b[i + 3];
                continue;
            }
            let a = (b[i] - from[i]) / delta[i];
            let c = (b[i + 3] - from[i]) / delta[i];
            if a.min(c) > enter.0 {
                enter = (a.min(c), i);
            }
            leave = leave.min(a.max(c));
        }
        if misses || enter.0 > leave || enter.0 <= 0.0 || enter.0 >= 1.0 {
            continue;
        }
        if best.is_none_or(|(t, _)| enter.0 < t) {
            best = Some((enter.0, Face::of_axis(enter.1, delta[enter.1] < 0.0)));
        }
    }
    best
}

pub fn floor(at: V3) -> [i32; 3] {
    [at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32]
}

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: V3, by: f64) -> V3 {
    [a[0] * by, a[1] * by, a[2] * by]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// `Vec3.normalize`: zero when there is no direction to speak of.
pub fn normalize(a: V3) -> V3 {
    let l = length(a);
    if l < 1.0e-5 { [0.0; 3] } else { scale(a, 1.0 / l) }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const STONE: MaterialId = 1;
    pub const WATER: MaterialId = 2;
    pub const SLAB: MaterialId = 3;
    pub const WOOL: MaterialId = 4;

    fn solid(occlusion: f32, reflectivity: f32) -> Material {
        Material {
            shape: Shape::Full,
            fluid: 0.0,
            water: false,
            occlusion,
            reflectivity,
            sturdy: [true; 6],
        }
    }

    /// Known, empty chunks from y -64 to 320 around the origin.
    pub fn open(radius: i32) -> Soundscape {
        let mut scene = Soundscape::new(radius);
        scene.materials.push(solid(1.0, 1.5));
        scene.materials.push(Material {
            shape: Shape::Empty,
            fluid: 8.0 / 9.0,
            water: true,
            occlusion: 0.25,
            reflectivity: 0.5,
            sturdy: [false; 6],
        });
        scene.materials.push(Material {
            shape: Shape::from_boxes(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]),
            sturdy: [true, false, false, false, false, false],
            ..solid(1.0, 1.5)
        });
        scene.materials.push(solid(1.5, 0.1));
        for z in -radius..=radius {
            for x in -radius..=radius {
                let sections = vec![Section::Uniform(PASSABLE); 24];
                scene.put([x, z], Column { lowest: -4, sections });
            }
        }
        scene
    }

    pub fn fill(scene: &mut Soundscape, min: [i32; 3], max: [i32; 3], id: MaterialId) {
        for y in min[1]..=max[1] {
            for z in min[2]..=max[2] {
                for x in min[0]..=max[0] {
                    scene.set_block([x, y, z], id);
                }
            }
        }
    }

    #[test]
    fn a_ray_stops_at_the_near_face() {
        let mut scene = open(1);
        scene.set_block([5, 64, 0], STONE);
        let hit = scene.cast([0.5, 64.5, 0.5], [10.5, 64.5, 0.5], None).unwrap();
        assert_eq!((hit.block, hit.face), ([5, 64, 0], Face::West));
        assert!((hit.at[0] - 5.0).abs() < 1e-9);
        let back = scene.cast([10.5, 64.5, 0.5], [0.5, 64.5, 0.5], None).unwrap();
        assert_eq!((back.block, back.face), ([5, 64, 0], Face::East));
        assert!((back.at[0] - 6.0).abs() < 1e-9);
        assert_eq!(scene.cast([0.5, 64.5, 0.5], [4.5, 64.5, 0.5], None), None);
        assert_eq!(scene.cast([0.5, 65.5, 0.5], [10.5, 65.5, 0.5], None), None);
    }

    #[test]
    fn a_ray_goes_on_from_the_block_it_hit() {
        let mut scene = open(1);
        fill(&mut scene, [5, 64, 0], [7, 64, 0], STONE);
        let to = [12.5, 64.5, 0.5];
        let first = scene.cast([0.5, 64.5, 0.5], to, None).unwrap();
        let second = scene.cast(first.at, to, Some(first.block)).unwrap();
        let third = scene.cast(second.at, to, Some(second.block)).unwrap();
        assert_eq!((second.block[0], third.block[0]), (6, 7));
        assert_eq!(scene.cast(third.at, to, Some(third.block)), None);
    }

    #[test]
    fn a_ray_works_in_negative_blocks_and_diagonally() {
        let mut scene = open(1);
        scene.set_block([-4, 60, -4], STONE);
        let hit = scene.cast([0.5, 64.5, 0.5], [-6.5, 57.5, -6.5], None).unwrap();
        assert_eq!(hit.block, [-4, 60, -4]);
        assert!(hit.at.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn a_long_ray_finds_the_true_face_of_a_near_block() {
        let mut scene = open(2);
        scene.set_block([1, 64, 0], STONE);
        // 256 blocks long, so its first thousandth already reaches a quarter of a block in.
        let hit = scene.cast([0.9, 64.5, 0.5], [256.9, 64.5, 0.5], None).unwrap();
        assert_eq!(hit.face, Face::West);
        assert!((hit.at[0] - 1.0).abs() < 1e-9, "{hit:?}");
    }

    #[test]
    fn slabs_and_water_have_their_height() {
        let mut scene = open(1);
        scene.set_block([5, 64, 0], SLAB);
        assert!(scene.cast([0.5, 64.25, 0.5], [9.5, 64.25, 0.5], None).is_some());
        assert_eq!(scene.cast([0.5, 64.75, 0.5], [9.5, 64.75, 0.5], None), None);
        scene.set_block([5, 64, 0], WATER);
        assert_eq!(scene.cast([0.5, 64.95, 0.5], [9.5, 64.95, 0.5], None), None);
        // More water above fills the block.
        scene.set_block([5, 65, 0], WATER);
        assert!(scene.cast([0.5, 64.95, 0.5], [9.5, 64.95, 0.5], None).is_some());
        assert!(scene.in_water([5.5, 64.5, 0.5]) && !scene.in_water([4.5, 64.5, 0.5]));
    }

    #[test]
    fn a_ray_that_starts_inside_stops_at_once() {
        let mut scene = open(1);
        scene.set_block([0, 64, 0], STONE);
        let hit = scene.cast([0.5, 64.5, 0.5], [8.5, 64.5, 0.5], None).unwrap();
        assert_eq!((hit.block, hit.face), ([0, 64, 0], Face::West));
        assert_eq!(scene.cast([0.5, 64.5, 0.5], [8.5, 64.5, 0.5], Some([0, 64, 0])), None);
    }

    #[test]
    fn unknown_chunks_are_air_and_bad_numbers_are_refused() {
        let mut scene = open(1);
        assert!(!scene.knows([500.0, 64.0, 0.0]) && scene.knows([-16.0, 64.0, 31.9]));
        assert_eq!(scene.cast([0.5, 64.5, 0.5], [400.5, 64.5, 0.5], None), None);
        scene.set_block([5, 64, 0], STONE);
        // From outside the known chunks back into them.
        assert!(scene.cast([200.5, 64.5, 0.5], [0.5, 64.5, 0.5], None).is_some());
        assert_eq!(scene.cast([f64::NAN, 64.5, 0.5], [0.5, 64.5, 0.5], None), None);
        assert_eq!(scene.cast([0.5, 64.5, 0.5], [0.5, f64::INFINITY, 0.5], None), None);
        assert_eq!(scene.cast([0.5, 64.5, 0.5], [0.5, 64.5, 0.5], None), None);
        // Above the world.
        assert_eq!(scene.cast([0.5, 900.5, 0.5], [0.5, 640.5, 0.5], None), None);
    }

    #[test]
    fn moving_keeps_the_chunks_in_range() {
        let mut scene = open(2);
        scene.set_block([20, 64, 0], STONE);
        scene.recentre([1, 0]);
        assert_eq!(scene.block([20, 64, 0]), STONE);
        assert_eq!(scene.missing().len(), 5);
        assert!(scene.missing().iter().all(|c| c[0] == 3));
        scene.recentre([50, 50]);
        assert_eq!(scene.missing().len(), 25);
        assert_eq!(scene.missing()[0], [50, 50]);
        scene.recentre([1, 0]);
        assert_eq!(scene.block([20, 64, 0]), PASSABLE);
    }

    #[test]
    fn sections_stay_small_and_take_edits() {
        let mut section = Section::new(vec![STONE; 4096]);
        assert_eq!(section, Section::Uniform(STONE));
        section.set(17, STONE);
        assert_eq!(section, Section::Uniform(STONE));
        section.set(17, PASSABLE);
        assert_eq!((section.get(17), section.get(18)), (PASSABLE, STONE));
        assert_eq!(Section::new(vec![STONE; 3]), Section::Uniform(PASSABLE));
        assert_eq!(Shape::from_boxes(&[UNIT]), Shape::Full);
        assert_eq!(Shape::from_boxes(&[]), Shape::Empty);
    }
}
