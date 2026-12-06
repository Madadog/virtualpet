//! Fighting eye candy: white slashes over the ground a melee weapon covers,
//! sparks and bits where shots land, rockets' explosions, which leave a
//! scorch mark on the floor that fades, and enemies breaking apart as they
//! die.
//!
//! The art is drawn here, in code, when the game starts ([`FxArt`]).
//! Everything is spawned in a room, in room-local space.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite::Anchor;

use crate::depth::FLOOR_Z;
use crate::gear::{MeleeStyle, ShotStyle};

/// Effects in the air are drawn over the fight (but under anything dragged).
const AIR_Z: f32 = 38.0;
/// How high off the floor a swing passes.
const SWING_LIFT: f32 = 18.0;
/// The crescent's radius in its art, px.
const ARC_RADIUS: f32 = 15.0;
const SLASH_TIME: f32 = 0.24;
const THRUST_TIME: f32 = 0.2;
/// A dagger's jab: quick, and a little flash where it goes in.
const STAB_TIME: f32 = 0.16;
const PUNCTURE_TIME: f32 = 0.2;
const RING_TIME: f32 = 0.3;
const BOOM_TIME: f32 = 0.4;
/// Scorch marks fade over this long.
const SCORCH_TIME: f32 = 12.0;
/// Bits fall at this rate, px/s².
const BIT_GRAVITY: f32 = 260.0;
/// A dead enemy's pieces: about this many, flying apart this fast (px/s),
/// lying on the floor a while, then fading.
const PIECES: f32 = 36.0;
const PIECE_SPEED: f32 = 70.0;
const PIECE_LIFE: f32 = 1.4;
const PIECE_FADE: f32 = 0.5;

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, make_art).add_systems(Update, (animate_fx, fly_bits, fly_pieces));
    }
}

/// The scorch mark's art, px.
const SCORCH_SIZE: UVec2 = UVec2::new(56, 20);

#[derive(Resource)]
pub struct FxArt {
    arc: Handle<Image>,
    thrust: Handle<Image>,
    stab: Handle<Image>,
    puncture: Handle<Image>,
    ring: Handle<Image>,
    bit: Handle<Image>,
    boom: [Handle<Image>; 4],
    scorch: Handle<Image>,
}

/// An effect playing out: how far along it is, and how it moves.
#[derive(Component)]
struct Fx {
    age: f32,
    life: f32,
    kind: FxKind,
}

enum FxKind {
    /// A swing sweeping through `sweep` radians from where it starts.
    Slash { from: f32, sweep: f32, scale: f32 },
    /// A jab shooting out along `dir` from `at`.
    Thrust { at: Vec2, dir: Vec2, length: f32 },
    /// A short blade darting along `dir` into `at` and pulling back out.
    Stab { at: Vec2, dir: Vec2 },
    /// A small star where a stab goes in, popping and fading.
    Puncture,
    /// A shockwave spreading over the floor to `scale`.
    Ring { scale: f32 },
    /// An explosion's frames, from `scale` times their size.
    Boom { scale: f32 },
    /// A scorch mark fading off the floor.
    Scorch,
}

/// A spark or a bit of something, flying and falling.
#[derive(Component)]
struct Bit {
    vel: Vec2,
    age: f32,
    life: f32,
    /// Where it falls to (room-local `y`): the floor under where it started.
    floor: f32,
}

/// A square piece of something broken up, flying, falling, and coming to
/// rest on the floor.
#[derive(Component)]
struct Piece {
    vel: Vec2,
    spin: f32,
    age: f32,
    life: f32,
    /// Where it lands (room-local `y`).
    floor: f32,
}

fn image(w: u32, h: u32, mut px: impl FnMut(u32, u32) -> [u8; 4]) -> Image {
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            data.extend_from_slice(&px(x, y));
        }
    }
    Image::new(
        Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    )
}

/// A little hash for ragged edges, the same every run.
fn noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

fn make_art(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    // A crescent facing right: thick in the middle, thin at its tips, a
    // bright leading edge.
    let arc = image(34, 34, |x, y| {
        let p = Vec2::new(x as f32 + 0.5 - 17.0, 17.0 - (y as f32 + 0.5));
        let (r, angle) = (p.length(), p.to_angle());
        let spread = 1.2;
        if angle.abs() > spread {
            return [0; 4];
        }
        let t = 1.0 - (angle.abs() / spread);
        let thick = 1.0 + 4.0 * t;
        let edge = ARC_RADIUS + 1.0;
        if r > edge || r < edge - thick {
            return [0; 4];
        }
        let a = if r > edge - 1.5 { 255.0 } else { 140.0 + 90.0 * t };
        [255, 255, 255, a as u8]
    });
    // A jab: a long thin wedge, its point to the right.
    let thrust = image(32, 7, |x, y| {
        let along = x as f32 / 31.0;
        let half = 3.5 * (1.0 - along).max(0.15) * along.min(0.2) / 0.2;
        let d = (y as f32 + 0.5 - 3.5).abs();
        if d > half {
            return [0; 4];
        }
        let a = 110.0 + 145.0 * along;
        [255, 255, 255, a as u8]
    });
    // A dagger's jab: a short, narrow blade of light, its point to the right.
    let stab = image(14, 3, |x, y| {
        let along = x as f32 / 13.0;
        let mid = y == 1;
        if !mid && along > 0.8 {
            return [0; 4];
        }
        let a = if mid { 120.0 + 135.0 * along } else { 60.0 + 100.0 * along };
        [255, 255, 255, a as u8]
    });
    // Where it goes in: a little four-pointed star.
    let puncture = image(9, 9, |x, y| {
        let (dx, dy) = ((x as i32 - 4).abs(), (y as i32 - 4).abs());
        let on = (dx == 0 && dy <= 4) || (dy == 0 && dx <= 4) || (dx == 1 && dy == 1);
        if !on {
            return [0; 4];
        }
        let a = if dx + dy <= 1 { 255 } else if dx.max(dy) <= 2 { 210 } else { 130 };
        [255, 255, 255, a]
    });
    // A ring seen lying on the floor.
    let ring = image(48, 20, |x, y| {
        let p = Vec2::new((x as f32 + 0.5 - 24.0) / 24.0, (y as f32 + 0.5 - 10.0) / 10.0);
        let r = p.length();
        if !(0.78..=1.0).contains(&r) {
            return [0; 4];
        }
        [255, 255, 255, if r > 0.9 { 230 } else { 140 }]
    });
    let bit = image(2, 2, |_, _| [255, 255, 255, 255]);
    // An explosion: a white-hot flash, a fireball, breaking up, smoke.
    let boom = [0u32, 1, 2, 3].map(|frame| {
        images.add(image(32, 32, |x, y| {
            let p = Vec2::new(x as f32 + 0.5 - 16.0, 16.0 - (y as f32 + 0.5));
            let r = p.length() + noise(x, y, frame) * 3.0;
            let n = noise(x, y, frame + 10);
            match frame {
                0 if r < 7.0 => [255, 255, 230, 255],
                0 if r < 9.0 => [255, 220, 90, 255],
                1 if r < 6.0 => [255, 250, 200, 255],
                1 if r < 10.0 => [255, 200, 60, 255],
                1 if r < 13.0 => [240, 110, 30, 255],
                2 if r < 6.0 && n > 0.3 => [255, 190, 70, 255],
                2 if r < 11.0 && n > 0.25 => [230, 100, 30, 255],
                2 if r < 15.0 && n > 0.45 => [120, 90, 80, 230],
                3 if (9.0..15.0).contains(&r) && n > 0.55 => [110, 104, 100, 190],
                3 if r < 9.0 && n > 0.8 => [90, 84, 80, 150],
                _ => [0; 4],
            }
        }))
    });
    // A scorch mark: a dark smudge, darkest in the middle, ragged round the
    // rim (the rim's wobble follows the angle, so it has no holes).
    let scorch = image(SCORCH_SIZE.x, SCORCH_SIZE.y, |x, y| {
        let half = SCORCH_SIZE.as_vec2() / 2.0;
        let p = (Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - half) / half;
        let turn = ((p.y.atan2(p.x) / std::f32::consts::TAU + 0.5) * 24.0) as u32;
        let rim = 0.8 + noise(turn, 0, 99) * 0.2 + (noise(x, y, 98) - 0.5) * 0.08;
        let r = p.length();
        if r > rim {
            return [0; 4];
        }
        let a = if r < rim * 0.45 { 160 } else if r < rim * 0.75 { 120 } else { 80 };
        [30, 24, 22, a]
    });
    commands.insert_resource(FxArt {
        arc: images.add(arc),
        thrust: images.add(thrust),
        stab: images.add(stab),
        puncture: images.add(puncture),
        ring: images.add(ring),
        bit: images.add(bit),
        boom,
        scorch: images.add(scorch),
    });
}

/// The white swing of a melee weapon, over the ground it hits: a short arc
/// at the target for one enemy, a wide sweep round the pet for a cleave, a
/// jab out along the line for a spear and a shockwave round the target for a
/// slam. `pos` is the pet's feet, `at` the target's, `reach` how far it hits.
pub fn swing(commands: &mut Commands, art: &FxArt, room: Entity, style: MeleeStyle, pos: Vec2, at: Vec2, reach: f32) {
    let facing = (at - pos).normalize_or(Vec2::X);
    let angle = facing.to_angle();
    // Swinging down from above, whichever way it faces.
    let down = if facing.x < 0.0 { 1.0 } else { -1.0 };
    let lift = Vec2::new(0.0, SWING_LIFT);
    match style {
        MeleeStyle::Single => {
            let scale = (pos.distance(at).max(10.0) / ARC_RADIUS).clamp(0.6, 1.6);
            spawn(commands, room, art.arc.clone(), pos + lift, angle, scale, FxKind::Slash {
                from: angle - down * 0.5,
                sweep: down * 1.0,
                scale,
            }, SLASH_TIME);
        }
        MeleeStyle::Stab => {
            // Straight in at the target, a hand's height up, and a flash.
            let tip = at + lift * 0.8;
            spawn(commands, room, art.stab.clone(), tip, angle, 1.0, FxKind::Stab { at: tip, dir: facing }, STAB_TIME);
            commands.spawn((
                Sprite::from_image(art.puncture.clone()),
                Transform::from_translation(tip.extend(AIR_Z + 0.1)).with_scale(Vec3::splat(0.4)),
                Pickable::IGNORE,
                Fx { age: 0.0, life: PUNCTURE_TIME, kind: FxKind::Puncture },
                ChildOf(room),
            ));
        }
        MeleeStyle::Cleave => {
            let scale = (reach / ARC_RADIUS).clamp(0.8, 2.6);
            spawn(commands, room, art.arc.clone(), pos + lift, angle, scale, FxKind::Slash {
                from: angle - down * 1.1,
                sweep: down * 2.2,
                scale,
            }, SLASH_TIME * 1.3);
        }
        MeleeStyle::Pierce => {
            let length = reach;
            spawn(commands, room, art.thrust.clone(), pos + lift, angle, 1.0, FxKind::Thrust {
                at: pos + lift,
                dir: facing,
                length,
            }, THRUST_TIME);
        }
        MeleeStyle::Slam => {
            let scale = reach / 24.0;
            commands.spawn((
                Sprite::from_image(art.ring.clone()),
                Transform::from_translation(at.extend(FLOOR_Z + 0.5)).with_scale(Vec3::splat(0.2)),
                Pickable::IGNORE,
                Fx { age: 0.0, life: RING_TIME, kind: FxKind::Ring { scale } },
                ChildOf(room),
            ));
            sparks(commands, art, room, at, Color::srgb(0.85, 0.8, 0.7), 10, 90.0);
        }
    }
}

fn spawn(commands: &mut Commands, room: Entity, image: Handle<Image>, at: Vec2, angle: f32, scale: f32, kind: FxKind, life: f32) {
    let anchor = match kind {
        FxKind::Thrust { .. } => Anchor::CENTER_LEFT,
        FxKind::Stab { .. } => Anchor::CENTER_RIGHT,
        _ => Anchor::CENTER,
    };
    commands.spawn((
        Sprite::from_image(image),
        anchor,
        Transform::from_translation(at.extend(AIR_Z)).with_rotation(Quat::from_rotation_z(angle)).with_scale(Vec3::splat(scale)),
        Pickable::IGNORE,
        Fx { age: 0.0, life, kind },
        ChildOf(room),
    ));
}

/// `n` bits of `color` bursting out from `at` (room-local, where they're
/// seen: a shot's height above the floor included), falling to the floor
/// `drop` px below.
pub fn burst_bits(commands: &mut Commands, art: &FxArt, room: Entity, at: Vec2, drop: f32, color: Color, n: u32, speed: f32) {
    for i in 0..n {
        let turn = i as f32 / n as f32 * std::f32::consts::TAU + noise(i, n, at.x.to_bits()) * 0.8;
        let fast = speed * (0.5 + noise(i, 7, at.y.to_bits()));
        let vel = Vec2::from_angle(turn) * fast + Vec2::new(0.0, speed * 0.4);
        commands.spawn((
            Sprite { image: art.bit.clone(), color, ..default() },
            Transform::from_translation(at.extend(AIR_Z)),
            Pickable::IGNORE,
            Bit { vel, age: 0.0, life: 0.35 + noise(i, 3, n) * 0.3, floor: at.y - drop },
            ChildOf(room),
        ));
    }
}

/// A few sparks at floor level, `at` being where they land.
pub fn sparks(commands: &mut Commands, art: &FxArt, room: Entity, at: Vec2, color: Color, n: u32, speed: f32) {
    burst_bits(commands, art, room, at + Vec2::new(0.0, 2.0), 2.0, color, n, speed);
}

/// Where a pet's shot lands, `lift` above the floor at `at`: chips of rock,
/// splinters, sparks.
pub fn shot_hit(commands: &mut Commands, art: &FxArt, room: Entity, style: ShotStyle, at: Vec2, lift: f32) {
    let (color, n, speed) = match style {
        ShotStyle::Rock => (Color::srgb(0.55, 0.5, 0.45), 6, 70.0),
        ShotStyle::Arrow => (Color::srgb(0.75, 0.6, 0.4), 5, 60.0),
        ShotStyle::Bullet => (Color::srgb(1.0, 0.85, 0.35), 6, 110.0),
        ShotStyle::Rocket => (Color::srgb(1.0, 0.6, 0.2), 10, 120.0),
    };
    burst_bits(commands, art, room, at + Vec2::new(0.0, lift), lift, color, n, speed);
}

/// An orb's shot bursting into bits of itself, `lift` above the floor.
pub fn orb_pop(commands: &mut Commands, art: &FxArt, room: Entity, at: Vec2, lift: f32) {
    burst_bits(commands, art, room, at + Vec2::new(0.0, lift), lift, Color::srgb(0.75, 0.45, 1.0), 9, 80.0);
    burst_bits(commands, art, room, at + Vec2::new(0.0, lift), lift, Color::srgb(0.95, 0.85, 1.0), 4, 50.0);
}

/// A rocket going off at `at` (room-local floor), `lift` above it, `radius`
/// px across: a fireball, flying bits, and a scorch mark left on the floor.
pub fn explode(commands: &mut Commands, art: &FxArt, room: Entity, at: Vec2, lift: f32, radius: f32) {
    let scale = (radius / 14.0).clamp(0.8, 3.0);
    commands.spawn((
        Sprite::from_image(art.boom[0].clone()),
        Transform::from_translation((at + Vec2::new(0.0, lift * 0.6)).extend(AIR_Z)).with_scale(Vec3::splat(scale)),
        Pickable::IGNORE,
        Fx { age: 0.0, life: BOOM_TIME, kind: FxKind::Boom { scale } },
        ChildOf(room),
    ));
    commands.spawn((
        Sprite::from_image(art.scorch.clone()),
        Transform::from_translation(at.extend(FLOOR_Z + 0.2)).with_scale(Vec3::splat((radius * 2.0 / SCORCH_SIZE.x as f32).clamp(0.4, 1.6))),
        Pickable::IGNORE,
        Fx { age: 0.0, life: SCORCH_TIME, kind: FxKind::Scorch },
        ChildOf(room),
    ));
    burst_bits(commands, art, room, at + Vec2::new(0.0, lift), lift, Color::srgb(1.0, 0.7, 0.25), 12, 140.0);
    burst_bits(commands, art, room, at + Vec2::new(0.0, lift), lift, Color::srgb(0.35, 0.32, 0.3), 6, 70.0);
}

fn animate_fx(
    mut commands: Commands,
    time: Res<Time>,
    art: Option<Res<FxArt>>,
    mut fx: Query<(Entity, &mut Fx, &mut Transform, &mut Sprite)>,
) {
    let Some(art) = art else {
        return;
    };
    let dt = time.delta_secs();
    for (e, mut f, mut tf, mut sprite) in &mut fx {
        f.age += dt;
        let t = (f.age / f.life).min(1.0);
        if t >= 1.0 {
            commands.entity(e).try_despawn();
            continue;
        }
        let ease = 1.0 - (1.0 - t) * (1.0 - t);
        match f.kind {
            FxKind::Slash { from, sweep, scale } => {
                tf.rotation = Quat::from_rotation_z(from + sweep * ease);
                tf.scale = Vec3::splat(scale * (0.85 + 0.15 * ease));
                sprite.color = Color::WHITE.with_alpha(1.0 - t * t);
            }
            FxKind::Thrust { at, dir, length } => {
                // Out to its full length, and fading as it gets there.
                let reach = length * ease;
                tf.translation = (at + dir * (reach - 32.0).max(0.0)).extend(AIR_Z);
                tf.scale = Vec3::new((reach / 32.0).clamp(0.3, 1.5), 1.0, 1.0);
                sprite.color = Color::WHITE.with_alpha(1.0 - t);
            }
            FxKind::Stab { at, dir } => {
                // In fast, its point just past the target, then back out.
                let depth = if t < 0.4 { t / 0.4 } else { 1.0 - (t - 0.4) / 0.6 };
                tf.translation = (at - dir * 12.0 + dir * 16.0 * depth).extend(AIR_Z);
                sprite.color = Color::WHITE.with_alpha(1.0 - t * t);
            }
            FxKind::Puncture => {
                // It pops a moment after the blade goes in.
                let pop = ((t - 0.25) / 0.3).clamp(0.0, 1.0);
                tf.scale = Vec3::splat(0.4 + 0.9 * pop);
                sprite.color = Color::WHITE.with_alpha(if t < 0.25 { 0.0 } else { 1.0 - (t - 0.25) / 0.75 });
            }
            FxKind::Ring { scale } => {
                tf.scale = Vec3::splat(scale * (0.2 + 0.8 * ease));
                sprite.color = Color::WHITE.with_alpha(0.9 * (1.0 - t));
            }
            FxKind::Boom { scale } => {
                // Swelling a little as it burns out.
                tf.scale = Vec3::splat(scale * (1.0 + 0.25 * ease));
                let frame = ((t * 4.0) as usize).min(3);
                if sprite.image != art.boom[frame] {
                    sprite.image = art.boom[frame].clone();
                }
            }
            FxKind::Scorch => {
                // Fully there for a while, then fading away.
                sprite.color = Color::WHITE.with_alpha(((1.0 - t) * 3.0).min(1.0));
            }
        }
    }
}

fn fly_bits(mut commands: Commands, time: Res<Time>, mut bits: Query<(Entity, &mut Bit, &mut Transform, &mut Sprite)>) {
    let dt = time.delta_secs();
    for (e, mut bit, mut tf, mut sprite) in &mut bits {
        bit.age += dt;
        if bit.age >= bit.life {
            commands.entity(e).try_despawn();
            continue;
        }
        bit.vel.y -= BIT_GRAVITY * dt;
        let mut at = tf.translation.truncate() + bit.vel * dt;
        // They stop where they hit the floor.
        if at.y < bit.floor {
            at.y = bit.floor;
            bit.vel = Vec2::ZERO;
        }
        tf.translation = at.extend(AIR_Z);
        let fade = 1.0 - bit.age / bit.life;
        sprite.color.set_alpha(fade.min(1.0));
    }
}

/// The cells (in px of art `size`) a sprite breaks into: about [`PIECES`]
/// squares, the last ones in a row or column cut short.
fn cells(size: Vec2) -> Vec<Rect> {
    let side = (size.x * size.y / PIECES).sqrt().round().max(3.0);
    let mut out = Vec::new();
    let mut y = 0.0;
    while y < size.y {
        let mut x = 0.0;
        while x < size.x {
            out.push(Rect::new(x, y, (x + side).min(size.x), (y + side).min(size.y)));
            x += side;
        }
        y += side;
    }
    out
}

/// A sprite breaking apart where it stands: its art (`size` px, drawn with
/// `anchor`, maybe flipped) cut into squares that burst outwards from its
/// middle, fall to the floor under `at` (room-local, `z` kept), and fade.
#[allow(clippy::too_many_arguments)]
pub fn shatter(commands: &mut Commands, room: Entity, image: Handle<Image>, size: Vec2, anchor: Vec2, flip_x: bool, at: Vec3, seed: u32) {
    // Its art's top-left corner, from `at`.
    let corner = Vec2::new(-size.x * (0.5 + anchor.x), size.y * (0.5 - anchor.y));
    let middle = corner + Vec2::new(size.x, -size.y) / 2.0;
    for (i, cell) in cells(size).into_iter().enumerate() {
        let i = i as u32;
        let mut off = corner + Vec2::new(cell.center().x, -cell.center().y);
        if flip_x {
            off.x = -off.x;
        }
        let out = (off - Vec2::new(if flip_x { -middle.x } else { middle.x }, middle.y)).try_normalize().unwrap_or(Vec2::Y);
        let fast = PIECE_SPEED * (0.4 + noise(i, 11, seed));
        let vel = out * fast + Vec2::new((noise(i, 5, seed) - 0.5) * 30.0, 40.0 + noise(i, 9, seed) * 50.0);
        commands.spawn((
            Sprite { image: image.clone(), rect: Some(cell), flip_x, ..default() },
            Transform::from_translation((at.truncate() + off).extend(at.z)),
            Pickable::IGNORE,
            Piece {
                vel,
                spin: (noise(i, 13, seed) - 0.5) * 14.0,
                age: 0.0,
                life: PIECE_LIFE * (0.8 + noise(i, 17, seed) * 0.4),
                // Scattered a little in depth, so they don't land in a line.
                floor: at.y + (noise(i, 19, seed) - 0.5) * 8.0,
            },
            ChildOf(room),
        ));
    }
}

fn fly_pieces(mut commands: Commands, time: Res<Time>, mut pieces: Query<(Entity, &mut Piece, &mut Transform, &mut Sprite)>) {
    let dt = time.delta_secs();
    for (e, mut piece, mut tf, mut sprite) in &mut pieces {
        piece.age += dt;
        if piece.age >= piece.life {
            commands.entity(e).try_despawn();
            continue;
        }
        if piece.vel != Vec2::ZERO {
            piece.vel.y -= BIT_GRAVITY * dt;
            let mut at = tf.translation.truncate() + piece.vel * dt;
            if at.y < piece.floor && piece.vel.y < 0.0 {
                // A little bounce, then it lies there.
                at.y = piece.floor;
                piece.vel = if piece.vel.y < -60.0 { Vec2::new(piece.vel.x * 0.4, -piece.vel.y * 0.3) } else { Vec2::ZERO };
                piece.spin *= 0.3;
            }
            tf.translation.x = at.x;
            tf.translation.y = at.y;
            tf.rotate_z(piece.spin * dt);
        }
        let left = piece.life - piece.age;
        sprite.color.set_alpha((left / PIECE_FADE).min(1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sprite_breaks_into_cells_that_cover_it() {
        for size in [Vec2::new(22.0, 50.0), Vec2::new(18.0, 88.0), Vec2::new(28.0, 10.0)] {
            let cells = cells(size);
            assert!((20..=60).contains(&cells.len()), "{size}: {}", cells.len());
            let area: f32 = cells.iter().map(|c| c.width() * c.height()).sum();
            assert_eq!(area, size.x * size.y);
            assert!(cells.iter().all(|c| c.max.x <= size.x && c.max.y <= size.y));
        }
    }

    #[test]
    fn noise_is_steady_and_in_range() {
        for i in 0..100 {
            let n = noise(i, i * 3, 7);
            assert!((0.0..=1.0).contains(&n));
            assert_eq!(n, noise(i, i * 3, 7));
        }
    }
}
