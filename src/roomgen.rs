//! Procedural rooms: background art, a collision map and door positions for a
//! room of any size, drawn in the same one-point perspective as the painted
//! rooms (`bg/room1.png`).
//!
//! A [`RoomShape`] is a back wall `back_width` x `wall_height` pixels, seen
//! straight on, with a floor `depth` pixels deep in front of it. The floor's
//! side edges slope at 45 degrees from the back wall's bottom corners to the
//! image's bottom corners, and the side walls stand on them, their tops
//! sloping the same way from the back wall's top corners (like the slanted
//! doors), so the image is
//! `back_width + 2 * depth` wide and `wall_height + depth + 2` tall:
//!
//! ```text
//!  x=0     depth           depth+back_width
//!  |       +----------------+      |  <- y = 0
//!  |     / |   back wall    | \    |
//!  |   /   |                |   \  |
//!  | / side|                |side \|  <- y = depth
//!  | wall  |                |  wall|
//!  |       +----------------+      |  <- y = wall_height (the floor starts)
//!  |      /   floor boards   \     |
//!  |    /                      \   |
//!  +--/--------------------------\-+  <- y = wall_height + depth + 1
//! ```
//!
//! The floorboard lines get further apart toward the front, as in the painted
//! rooms. A [`RoomStyle`] picks the colours and the wall pattern; it can be
//! given or rolled from a seed ([`RoomStyle::from_seed`]).
//!
//! Door helpers ([`RoomShape::back_door`] and friends) give the room-local
//! centre of each door sprite such that it sits on the wall the way the
//! painted doors do and lands on the room's pixel grid.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// Size of the door sprites (`obj/door.png`, `obj/door_diagonal.png`,
/// `obj/door_front.png`).
pub const BACK_DOOR_SIZE: UVec2 = UVec2::new(31, 55);
pub const SIDE_DOOR_SIZE: UVec2 = UVec2::new(19, 73);
pub const FRONT_DOOR_SIZE: UVec2 = UVec2::new(31, 9);

/// A procedurally drawn room. See the module docs for the geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomShape {
    pub back_width: u32,
    pub wall_height: u32,
    /// Depth of the floor, which is also the width of each side wall.
    pub depth: u32,
    pub style: RoomStyle,
}

/// Colours (sRGB bytes) and decoration of a generated room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomStyle {
    pub wall: [u8; 3],
    pub floor: [u8; 3],
    /// Edges, corners and floorboard lines.
    pub line: [u8; 3],
    pub pattern: WallPattern,
    /// A darker lower band on the walls, topped by a trim line.
    pub wainscot: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallPattern {
    Plain,
    /// Vertical wallpaper stripes every `n` px.
    Stripes(u32),
    /// A dot every `n` px, offset on alternate rows.
    Dots(u32),
    /// Brickwork: courses `h` px tall of bricks `w` px long, staggered by half
    /// a brick on alternate courses, with mortar lines between.
    Bricks { w: u32, h: u32 },
}

/// Pastel wall/floor pairs the seeded styles choose from.
const PALETTES: [([u8; 3], [u8; 3]); 6] = [
    ([226, 234, 242], [214, 204, 186]), // pale blue, oak
    ([242, 232, 214], [200, 186, 166]), // cream, walnut
    ([230, 240, 226], [216, 210, 196]), // mint, ash
    ([244, 228, 230], [206, 196, 190]), // blush, grey oak
    ([236, 232, 246], [210, 202, 196]), // lavender, birch
    ([240, 238, 230], [196, 204, 210]), // warm white, slate
];

impl RoomStyle {
    /// A style rolled from `seed`: same seed, same room.
    pub fn from_seed(seed: u64) -> Self {
        let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = |n: u64| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng >> 33) % n
        };
        let (wall, floor) = PALETTES[next(PALETTES.len() as u64) as usize];
        let pattern = match next(3) {
            0 => WallPattern::Plain,
            1 => WallPattern::Stripes(5 + 2 * next(3) as u32),
            _ => WallPattern::Dots(6 + 2 * next(2) as u32),
        };
        Self { wall, floor, line: shade(wall, 0.72), pattern, wainscot: next(2) == 0 }
    }
}

fn shade(c: [u8; 3], k: f32) -> [u8; 3] {
    c.map(|v| (v as f32 * k).round().clamp(0.0, 255.0) as u8)
}

/// What a pixel of a generated room is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    Outside,
    BackWall,
    LeftWall,
    RightWall,
    Floor,
}

impl RoomShape {
    pub fn new(back_width: u32, wall_height: u32, depth: u32, style: RoomStyle) -> Self {
        assert!(wall_height >= BACK_DOOR_SIZE.y + 8, "wall too low for a door");
        assert!(depth >= SIDE_DOOR_SIZE.x + 4, "side walls too narrow for a door");
        Self { back_width, wall_height, depth, style }
    }

    pub fn size(&self) -> UVec2 {
        UVec2::new(self.back_width + 2 * self.depth, self.wall_height + self.depth + 2)
    }

    /// `x + y` along the left floor edge; the right edge mirrors it.
    fn diagonal(&self) -> i32 {
        (self.wall_height + self.depth) as i32
    }

    fn region(&self, x: i32, y: i32) -> Region {
        let size = self.size().as_ivec2();
        let (d, wh) = (self.depth as i32, self.wall_height as i32);
        let mx = size.x - 1 - x; // x measured from the right edge
        if x < 0 || y < 0 || x >= size.x || y >= size.y {
            Region::Outside
        } else if y >= wh && x + y >= self.diagonal() && mx + y >= self.diagonal() {
            Region::Floor
        } else if x < d && x + y < self.diagonal() && x + y >= d {
            Region::LeftWall
        } else if mx < d && mx + y < self.diagonal() && mx + y >= d {
            Region::RightWall
        } else if x < d || mx < d {
            // Above a side wall's sloping top.
            Region::Outside
        } else if y < wh {
            Region::BackWall
        } else {
            Region::Outside
        }
    }

    /// Rows of the floorboard lines, back to front: the first is the foot of
    /// the back wall and the last the image's bottom edge. The gaps widen
    /// toward the viewer.
    fn board_rows(&self) -> Vec<i32> {
        let span = self.depth as f32 + 1.0;
        let n = (span / 8.5).round().max(2.0) as i32;
        (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let g = (t + 0.15 * t * t) / 1.15;
                self.wall_height as i32 + (span * g).round() as i32
            })
            .collect()
    }

    fn is_line(&self, x: i32, y: i32, boards: &[i32]) -> bool {
        let size = self.size().as_ivec2();
        let (d, wh, bw) = (self.depth as i32, self.wall_height as i32, self.back_width as i32);
        let mx = size.x - 1 - x;
        let on_floor_edge = y >= wh && (x + y == self.diagonal() || mx + y == self.diagonal());
        let back_outline = (x == d || x == d + bw - 1 || y == 0) && x >= d && x < d + bw && y <= wh;
        // The side walls' tops slope with the floor's edges below them, so a
        // side wall is as tall all along as the back wall; their outer edges
        // run down the image's sides.
        let side_top = (x < d && x + y == d) || (mx < d && mx + y == d);
        let side_edge = (x == 0 || mx == 0) && y >= d && y < self.diagonal();
        let back_outline = back_outline || side_top || side_edge;
        let board = y >= wh && boards.contains(&y) && self.region(x, y) == Region::Floor;
        on_floor_edge || back_outline || board
    }

    fn wall_pixel(&self, x: i32, y: i32, region: Region) -> [u8; 3] {
        let s = &self.style;
        let wh = self.wall_height as i32;
        // Height above the floor, following the slope on the side walls.
        let up = match region {
            Region::LeftWall => self.diagonal() - x - y,
            Region::RightWall => self.diagonal() - (self.size().x as i32 - 1 - x) - y,
            _ => wh - y,
        };
        let panel = (wh / 7).clamp(8, 16);
        let mut c = s.wall;
        if s.wainscot && up <= panel {
            c = if up == panel { s.line } else { shade(s.wall, 0.93) };
        } else {
            let marked = match s.pattern {
                WallPattern::Plain => false,
                WallPattern::Stripes(n) => x.rem_euclid(n as i32) == 0,
                WallPattern::Dots(n) => {
                    let n = n as i32;
                    let row = y.div_euclid(n);
                    y.rem_euclid(n) == n / 2 && (x + row * (n / 2)).rem_euclid(n) == 0
                }
                WallPattern::Bricks { .. } => false,
            };
            if marked {
                c = shade(s.wall, 0.94);
            }
            if let WallPattern::Bricks { w, h } = s.pattern {
                let (w, h) = (w as i32, h as i32);
                // Courses count down from the floor, so the bottom one is whole.
                let course = (up - 1).div_euclid(h);
                let in_course = (up - 1).rem_euclid(h);
                let stagger = if course % 2 == 0 { 0 } else { w / 2 };
                if in_course == h - 1 || (x + stagger).rem_euclid(w) == 0 {
                    c = s.line;
                } else {
                    // A little variation brick to brick.
                    let brick = (x + stagger).div_euclid(w) * 31 + course * 17;
                    let k = [1.0, 0.96, 1.03, 0.98, 0.94][brick.rem_euclid(5) as usize];
                    c = shade(s.wall, k);
                }
            }
        }
        // Side walls are a touch darker than the back wall: they face away
        // from the light.
        if matches!(region, Region::LeftWall | Region::RightWall) {
            c = shade(c, 0.95);
        }
        c
    }

    /// The room's background art.
    pub fn background(&self) -> Image {
        let size = self.size();
        let boards = self.board_rows();
        let mut data = Vec::with_capacity((size.x * size.y * 4) as usize);
        for y in 0..size.y as i32 {
            for x in 0..size.x as i32 {
                let region = self.region(x, y);
                let rgba = if self.is_line(x, y, &boards) {
                    let [r, g, b] = self.style.line;
                    [r, g, b, 255]
                } else {
                    match region {
                        Region::Outside => [0, 0, 0, 0],
                        Region::Floor => {
                            let [r, g, b] = self.style.floor;
                            [r, g, b, 255]
                        }
                        wall => {
                            let [r, g, b] = self.wall_pixel(x, y, wall);
                            [r, g, b, 255]
                        }
                    }
                };
                data.extend_from_slice(&rgba);
            }
        }
        image(size, data)
    }

    /// The walkable map: the floor, kept a few pixels clear of the walls (pets
    /// stand on their feet, so this is where a foot may go).
    pub fn collision(&self) -> Image {
        let size = self.size();
        let wh = self.wall_height as i32;
        let mut data = Vec::with_capacity((size.x * size.y * 4) as usize);
        for y in 0..size.y as i32 {
            for x in 0..size.x as i32 {
                let mx = size.x as i32 - 1 - x;
                let walkable = y >= wh + 3
                    && y <= self.diagonal() - 2
                    && x + y > self.diagonal()
                    && mx + y > self.diagonal();
                data.extend_from_slice(if walkable { &[255, 0, 0, 255] } else { &[0, 0, 0, 0] });
            }
        }
        image(size, data)
    }

    /// Room-local centre of a sprite of `sprite` size whose top-left pixel is
    /// at image pixel `(left, top)`.
    pub fn sprite_center(&self, left: i32, top: i32, sprite: UVec2) -> Vec2 {
        let size = self.size().as_vec2();
        let s = sprite.as_vec2();
        Vec2::new(left as f32 + s.x / 2.0 - size.x / 2.0, size.y / 2.0 - top as f32 - s.y / 2.0)
    }

    /// A door in the back wall, standing on the floor, centred as near `x`
    /// (room-local) as the pixel grid allows. Clamped onto the wall.
    pub fn back_door(&self, x: f32) -> Vec2 {
        let size = self.size().as_vec2();
        let w = BACK_DOOR_SIZE.x as i32;
        let lo = self.depth as i32 + 2;
        let hi = (self.depth + self.back_width) as i32 - 2 - w;
        let left = ((x + size.x / 2.0 - w as f32 / 2.0).round() as i32).clamp(lo, hi);
        let top = self.wall_height as i32 - BACK_DOOR_SIZE.y as i32;
        self.sprite_center(left, top, BACK_DOOR_SIZE)
    }

    /// The slanted door halfway along the left wall (unflipped art), its foot
    /// 3px above the floor edge like the painted rooms' side doors.
    pub fn left_door(&self) -> Vec2 {
        let left = (self.depth - SIDE_DOOR_SIZE.x) as i32 / 2;
        // The art's bottom edge has x + y = left + top + 72.
        let top = self.diagonal() - 3 - (SIDE_DOOR_SIZE.y as i32 - 1) - left;
        self.sprite_center(left, top, SIDE_DOOR_SIZE)
    }

    /// The mirror image of [`Self::left_door`] on the right wall.
    pub fn right_door(&self) -> Vec2 {
        let l = self.left_door();
        Vec2::new(-l.x, l.y)
    }

    /// The way out toward the viewer: a doormat on the front edge of the
    /// floor, centred as near `x` as the pixel grid allows.
    pub fn front_door(&self, x: f32) -> Vec2 {
        let size = self.size().as_vec2();
        let w = FRONT_DOOR_SIZE.x as i32;
        let half_floor = (self.back_width / 2 + self.depth) as f32 - w as f32;
        let x = x.clamp(-half_floor, half_floor);
        let left = (x + size.x / 2.0 - w as f32 / 2.0).round() as i32;
        let top = size.y as i32 - 1 - FRONT_DOOR_SIZE.y as i32;
        self.sprite_center(left, top, FRONT_DOOR_SIZE)
    }
}

fn image(size: UVec2, data: Vec<u8>) -> Image {
    Image::new(
        Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::all(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opaque(img: &Image, x: u32, y: u32) -> bool {
        img.get_color_at(x, y).unwrap().alpha() > 0.5
    }

    fn plain() -> RoomStyle {
        RoomStyle {
            wall: [230, 230, 230],
            floor: [200, 200, 200],
            line: [191, 191, 191],
            pattern: WallPattern::Plain,
            wainscot: false,
        }
    }

    #[test]
    fn matches_the_painted_room_geometry() {
        // room1.png is a 160x123 back wall with a 50px floor: 260x175, floor
        // edges on x + y = 173 and x - y = 86, boards at these rows.
        let shape = RoomShape::new(160, 123, 50, plain());
        assert_eq!(shape.size(), UVec2::new(260, 175));
        assert_eq!(shape.board_rows(), vec![123, 131, 139, 147, 156, 165, 174]);
        let boards = shape.board_rows();
        assert!(shape.is_line(0, 173, &boards) && shape.is_line(50, 123, &boards));
        assert!(shape.is_line(259, 173, &boards) && shape.is_line(209, 123, &boards));
        assert!(!shape.is_line(130, 60, &boards));
    }

    #[test]
    fn rooms_of_any_size_have_floor_walls_and_bounds() {
        for (bw, wh, d) in [(60, 70, 24), (140, 100, 44), (480, 90, 30)] {
            let shape = RoomShape::new(bw, wh, d, RoomStyle::from_seed(bw as u64));
            let size = shape.size();
            let bg = shape.background();
            let map = shape.collision();
            assert_eq!(bg.size(), size);
            assert_eq!(map.size(), size);
            // The middle of the floor is walkable; the back wall and the
            // floor's sloping edges aren't.
            let floor_y = wh + d / 2;
            assert!(opaque(&map, size.x / 2, floor_y));
            assert!(!opaque(&map, size.x / 2, wh / 2));
            assert!(!opaque(&map, 0, size.y - 2));
            assert!(shape.is_line(0, (wh + d) as i32, &shape.board_rows()), "floor edge missing");
            assert!(opaque(&bg, size.x / 2, 1));
            assert!(opaque(&bg, 1, d + 1), "side wall missing");
            assert!(opaque(&bg, size.x - 2, d + 1), "side wall missing");
            // Above a side wall's sloping top there's nothing.
            assert!(!opaque(&bg, 1, 1) && !opaque(&bg, size.x - 2, 1), "side wall too tall");
        }
    }

    #[test]
    fn doors_sit_on_their_walls_on_the_pixel_grid() {
        let shape = RoomShape::new(140, 100, 44, plain());
        let size = shape.size().as_vec2();
        // A pixel-grid point: sprite edge at whole pixels of the room image.
        let on_grid = |c: Vec2, s: UVec2| {
            let edge = c + size / 2.0 - s.as_vec2() / 2.0;
            edge == edge.round()
        };
        let back = shape.back_door(0.0);
        assert!(on_grid(back, BACK_DOOR_SIZE));
        // Its foot is on the last wall row, just above the floor line.
        assert_eq!(size.y / 2.0 - (back.y - 27.5), 100.0);
        let left = shape.left_door();
        assert!(on_grid(left, SIDE_DOOR_SIZE));
        assert!(left.x < -size.x / 2.0 + 44.0, "left door not on the left wall");
        assert_eq!(shape.right_door().x, -left.x);
        let front = shape.front_door(0.0);
        assert!(on_grid(front, FRONT_DOOR_SIZE));
        assert!(front.y < -size.y / 2.0 + 10.0, "doormat not at the front");
        // Doors asked for off the wall are pulled back onto it.
        assert!(shape.back_door(1000.0).x + 15.5 < 70.0);
    }

    #[test]
    fn seeds_are_repeatable_and_vary() {
        assert_eq!(RoomStyle::from_seed(7), RoomStyle::from_seed(7));
        let styles: Vec<_> = (0..12).map(RoomStyle::from_seed).collect();
        assert!(styles.windows(2).any(|w| w[0] != w[1]));
    }
}
