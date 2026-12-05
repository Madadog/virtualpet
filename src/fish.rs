//! The fish in the fish tank: a child entity of the tank that wanders around
//! the water. It swims to a random spot, easing in as it arrives, pauses, picks
//! another, faces the way it's going and flicks its tail (faster while
//! swimming). Its drawn position is snapped to the tank's pixel grid, so it
//! moves in whole art pixels like the rest of the pixel art. The plants and
//! rock are repeated on a layer above it (`obj/fish_tank_front.png`), so it
//! can swim behind them.

use bevy::prelude::*;

/// The water the fish's centre may visit, in tank-local space (the tank is
/// anchored at the middle of its base). Keeps the 5x3 fish inside the glass and
/// above the gravel line.
pub const WATER_MIN: Vec2 = Vec2::new(-11.5, 25.5);
pub const WATER_MAX: Vec2 = Vec2::new(12.5, 31.5);
/// Cruising speed (px/s); it slows down over the last `EASE_DIST` px.
const SPEED: f32 = 9.0;
const EASE_DIST: f32 = 4.0;
/// Seconds per tail frame while swimming and while idling.
const WAG_SWIM: f32 = 0.15;
const WAG_IDLE: f32 = 0.45;
/// Seconds between swims.
const REST: (f32, f32) = (0.4, 2.2);
/// Layers within the tank: fish over the water, plants over the fish.
pub const FISH_Z: f32 = crate::depth::OVER * 0.3;
pub const FRONT_Z: f32 = crate::depth::OVER * 0.6;

pub struct FishPlugin;

impl Plugin for FishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, swim_fish);
    }
}

#[derive(Component, Debug)]
pub struct Fish {
    /// Unsnapped position, tank-local.
    pub pos: Vec2,
    pub target: Vec2,
    /// Seconds left to idle before the next swim.
    pub rest: f32,
    rng: u64,
    wag: f32,
    frame: usize,
    age: f32,
    frames: [Handle<Image>; 2],
}

impl Fish {
    pub fn new(seed: u64, frames: [Handle<Image>; 2]) -> Self {
        let mut fish = Self {
            pos: (WATER_MIN + WATER_MAX) / 2.0,
            target: Vec2::ZERO,
            rest: 0.0,
            rng: seed.max(1),
            wag: 0.0,
            frame: 0,
            age: 0.0,
            frames,
        };
        fish.target = fish.random_spot();
        fish
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x >> 40) as f32 / (1u64 << 24) as f32
    }

    fn random_spot(&mut self) -> Vec2 {
        let (a, b) = (self.rand(), self.rand());
        WATER_MIN + (WATER_MAX - WATER_MIN) * Vec2::new(a, b)
    }
}

/// The fish child of a fish tank, seeded from the tank's position so each tank
/// swims differently but repeatably.
pub fn fish_bundle(asset_server: &AssetServer, seed_from: Vec2) -> impl Bundle + use<> {
    let seed = ((seed_from.x.to_bits() as u64) << 32 | seed_from.y.to_bits() as u64) ^ 0xF15F_15F1;
    let frames = [asset_server.load("obj/fish_0.png"), asset_server.load("obj/fish_1.png")];
    let fish = Fish::new(seed, frames.clone());
    (
        Sprite::from_image(frames[0].clone()),
        Transform::from_translation(snap(fish.pos).extend(FISH_Z)),
        fish,
    )
}

/// Rounds a point to the centre of the tank-pixel it's in (pixel centres sit
/// on half-integers in tank space), so the odd-sized fish lines up with the art.
fn snap(p: Vec2) -> Vec2 {
    (p - 0.5).round() + 0.5
}

fn swim_fish(time: Res<Time>, mut fish: Query<(&mut Fish, &mut Transform, &mut Sprite)>) {
    let dt = time.delta_secs();
    for (mut fish, mut tf, mut sprite) in &mut fish {
        fish.age += dt;
        let swimming = fish.rest <= 0.0;
        if swimming {
            let to = fish.target - fish.pos;
            let dist = to.length();
            if dist < 0.25 {
                fish.rest = REST.0 + (REST.1 - REST.0) * fish.rand();
                fish.target = fish.random_spot();
            } else {
                let speed = SPEED * (dist / EASE_DIST).clamp(0.25, 1.0);
                fish.pos = fish.pos.move_towards(fish.target, speed * dt);
                // The art faces right; only turn on real sideways motion.
                if to.x.abs() > 0.5 {
                    sprite.flip_x = to.x < 0.0;
                }
            }
        } else {
            fish.rest -= dt;
        }
        fish.wag += dt;
        let period = if swimming { WAG_SWIM } else { WAG_IDLE };
        if fish.wag >= period {
            fish.wag = 0.0;
            fish.frame = 1 - fish.frame;
            sprite.image = fish.frames[fish.frame].clone();
        }
        // A gentle bob, kept inside the water.
        let bob = Vec2::Y * (fish.age * 2.4).sin() * 0.6;
        let drawn = (fish.pos + bob).clamp(WATER_MIN, WATER_MAX);
        tf.translation = snap(drawn).extend(FISH_Z);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fish_roams_the_water_and_stays_in_it() {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs_f32(1.0 / 30.0));
        app.insert_resource(time);
        app.add_systems(Update, swim_fish);
        let fish = app
            .world_mut()
            .spawn((Fish::new(42, Default::default()), Transform::default(), Sprite::default()))
            .id();

        let mut xs = vec![];
        let mut turned = false;
        // A minute of swimming.
        for _ in 0..1800 {
            app.update();
            let p = app.world().get::<Transform>(fish).unwrap().translation.truncate();
            assert!(
                p.cmpge(WATER_MIN - 0.5).all() && p.cmple(WATER_MAX + 0.5).all(),
                "fish left the water: {p}"
            );
            assert_eq!(p, snap(p), "fish off the pixel grid: {p}");
            turned |= app.world().get::<Sprite>(fish).unwrap().flip_x;
            xs.push(p.x);
        }
        let span = xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min);
        assert!(span > 10.0, "fish barely moved: {span}");
        assert!(turned, "fish never turned around");
    }
}
