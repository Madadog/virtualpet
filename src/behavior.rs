//! Pet livelihood: eating from plates and running on treadmills for gold.
//!
//! Both mechanics are proximity-driven and run every frame. A pet standing on a
//! treadmill hops onto the belt and runs in place, and the treadmill builds up
//! gold that it shoots out as coins (see [`crate::gold`]); a hungry pet next to
//! a plate that
//! still holds food nibbles it, lowering its hunger and the plate's food. Hungry
//! pets also seek food on their own ([`seek_food`]), walking to the nearest
//! stocked plate in their room. The current choice is recorded in [`PetActivity`]
//! so the animation can show it (running plays the walk cycle in place).
//!
//! These systems compare room-local positions and only ever pair a pet with a
//! plate/treadmill that shares its [`RoomId`], so rooms stay isolated. A plate
//! or treadmill being dragged by the player is out of play until it's set down.

use bevy::prelude::*;

use crate::CarriedByCursor;
use crate::room::RoomId;
use crate::rts::NavigationDestination;
use crate::virtualpet::VirtualPet;

/// How close (room-local px) a pet must be to a plate to eat or a treadmill to run.
const EAT_RANGE: f32 = 28.0;
const RUN_RANGE: f32 = 28.0;
/// Hunger/food units transferred per second while eating.
const EAT_RATE: f32 = 2.0;
/// Gold a treadmill builds up per second while a pet runs on it.
pub const GOLD_PER_SEC: f32 = 5.0;
/// Speed (px/s) at which a running pet steps onto the middle of the belt.
const HOP_ON_SPEED: f32 = 60.0;
/// Seconds per belt frame while a treadmill is running.
const BELT_FRAME_SECS: f32 = 0.08;
/// A pet hungrier than this will walk to food on its own.
const SEEK_HUNGER: f32 = 6.0;
/// Food a freshly served plate holds.
pub const PLATE_FOOD: f32 = 8.0;

/// A plate of food. `food` is the amount remaining; the pellet sprite child
/// ([`FoodPellets`]) is hidden once it reaches zero.
#[derive(Component, Clone, Copy, Debug)]
pub struct Plate {
    pub food: f32,
}

/// Marks the pellet sprite parented to a [`Plate`], so it can be hidden when the
/// plate is empty.
#[derive(Component)]
pub struct FoodPellets;

/// A treadmill. Its position is the spot on the belt where a runner stands; a
/// pet near it runs there and the treadmill accrues gold for it.
#[derive(Component, Default, Clone, Copy, Debug)]
pub struct Treadmill {
    /// Gold earned but not yet shot out as a coin.
    pub pending: f32,
    /// Whether a pet ran on it this frame (drives the belt animation).
    pub in_use: bool,
}

/// The belt animation frames of a treadmill, cycled while it is in use.
#[derive(Component)]
pub struct BeltFrames {
    pub frames: Vec<Handle<Image>>,
    pub frame: usize,
    pub timer: Timer,
}

impl BeltFrames {
    pub fn new(frames: Vec<Handle<Image>>) -> Self {
        Self { frames, frame: 0, timer: Timer::from_seconds(BELT_FRAME_SECS, TimerMode::Repeating) }
    }
}

/// What a pet is doing this frame, set by [`pet_behavior`] and read by the
/// animation. Recomputed every frame, so it is never saved.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum PetActivity {
    #[default]
    Idle,
    Eating,
    Running,
}

pub struct EconomyPlugin;

impl Plugin for EconomyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (update_plate_visuals, animate_belts));
    }
}

/// Decides each pet's activity by proximity: running on a treadmill (which
/// accrues gold on the treadmill) takes precedence; otherwise a hungry pet next
/// to a stocked plate eats. A runner with nowhere else to go steps onto the
/// middle of the belt.
pub fn pet_behavior(
    time: Res<Time>,
    mut pets: Query<(
        &mut Transform,
        &RoomId,
        &mut VirtualPet,
        &mut PetActivity,
        Option<&NavigationDestination>,
    )>,
    mut plates: Query<
        (&Transform, &RoomId, &mut Plate),
        (Without<CarriedByCursor>, Without<VirtualPet>),
    >,
    mut treadmills: Query<
        (&Transform, &RoomId, &mut Treadmill),
        (Without<CarriedByCursor>, Without<VirtualPet>),
    >,
) {
    let dt = time.delta_secs();
    for (_, _, mut treadmill) in &mut treadmills {
        treadmill.in_use = false;
    }
    for (mut pet_tf, pet_room, mut pet, mut activity, nav) in &mut pets {
        *activity = PetActivity::Idle;
        let pos = pet_tf.translation.truncate();

        // On a treadmill? Run in place for gold (and don't also eat).
        let nearest = treadmills
            .iter_mut()
            .filter(|(tf, room, _)| {
                *room == pet_room && pos.distance(tf.translation.truncate()) <= RUN_RANGE
            })
            .min_by(|(a, _, _), (b, _, _)| {
                let da = pos.distance_squared(a.translation.truncate());
                let db = pos.distance_squared(b.translation.truncate());
                da.total_cmp(&db)
            });
        if let Some((tf, _, mut treadmill)) = nearest {
            treadmill.pending += GOLD_PER_SEC * dt;
            treadmill.in_use = true;
            *activity = PetActivity::Running;
            // Hop onto the belt, unless walking somewhere (e.g. off it).
            if nav.is_none_or(|n| n.0.is_none()) {
                let spot = tf.translation.truncate();
                let step = pos.move_towards(spot, HOP_ON_SPEED * dt);
                pet_tf.translation.x = step.x;
                pet_tf.translation.y = step.y;
            }
            continue;
        }

        // Already full pets leave the food alone.
        if pet.hunger <= 0.0 {
            continue;
        }
        for (tf, room, mut plate) in &mut plates {
            if room != pet_room || plate.food <= 0.0 {
                continue;
            }
            if pos.distance(tf.translation.truncate()) > EAT_RANGE {
                continue;
            }
            // A bite is limited by the elapsed time, what's left, and how hungry
            // the pet still is — so it stops exactly at full.
            let bite = (EAT_RATE * dt).min(plate.food).min(pet.hunger);
            plate.food -= bite;
            pet.hunger = (pet.hunger - bite).max(0.0);
            *activity = PetActivity::Eating;
            break;
        }
    }
}

/// Runs the belt of every treadmill in use.
fn animate_belts(time: Res<Time>, mut belts: Query<(&Treadmill, &mut BeltFrames, &mut Sprite)>) {
    for (treadmill, mut belt, mut sprite) in &mut belts {
        if !treadmill.in_use || belt.frames.is_empty() {
            continue;
        }
        if belt.timer.tick(time.delta()).just_finished() {
            belt.frame = (belt.frame + 1) % belt.frames.len();
            sprite.image = belt.frames[belt.frame].clone();
        }
    }
}

/// Autonomy: a sufficiently hungry pet with nowhere else to be walks to the
/// nearest stocked plate in its room. Leaves pets that already have a
/// destination (a player command, or a goal set last frame) alone.
pub fn seek_food(
    mut pets: Query<(&Transform, &RoomId, &VirtualPet, &mut NavigationDestination)>,
    plates: Query<(&Transform, &RoomId, &Plate), Without<CarriedByCursor>>,
) {
    for (tf, room, pet, mut nav) in &mut pets {
        if nav.0.is_some() || pet.hunger <= SEEK_HUNGER {
            continue;
        }
        let pos = tf.translation.truncate();
        let mut best: Option<(f32, Vec2)> = None;
        for (ptf, proom, plate) in &plates {
            if proom != room || plate.food <= 0.0 {
                continue;
            }
            let target = ptf.translation.truncate();
            let d = pos.distance_squared(target);
            if best.map_or(true, |(bd, _)| d < bd) {
                best = Some((d, target));
            }
        }
        // Only walk over if not already within eating range.
        if let Some((d2, target)) = best {
            if d2 > EAT_RANGE * EAT_RANGE {
                nav.0 = Some(target);
            }
        }
    }
}

/// Shows a plate's pellet sprite only while it still has food.
fn update_plate_visuals(
    plates: Query<(&Plate, &Children)>,
    mut pellets: Query<&mut Visibility, With<FoodPellets>>,
) {
    for (plate, children) in &plates {
        for child in children.iter() {
            if let Ok(mut visibility) = pellets.get_mut(child) {
                *visibility = if plate.food > 0.0 {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// An `App` with a 1-second-per-update clock, so rate-based behaviour is
    /// observable after a single `update()`.
    fn test_app() -> App {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs_f32(1.0));
        app.insert_resource(time);
        app
    }

    fn pet(hunger: f32) -> VirtualPet {
        let mut p = VirtualPet::new("Test".to_string());
        p.hunger = hunger;
        p
    }

    #[test]
    fn hungry_pet_eats_nearby_food() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(5.0), PetActivity::default()))
            .id();
        let plate_e = app
            .world_mut()
            .spawn((Transform::from_xyz(5.0, 0.0, 0.0), RoomId(0), Plate { food: 4.0 }))
            .id();
        app.add_systems(Update, pet_behavior);
        app.update();

        assert!(app.world().get::<VirtualPet>(pet_e).unwrap().hunger < 5.0, "hunger did not drop");
        assert!(app.world().get::<Plate>(plate_e).unwrap().food < 4.0, "plate did not deplete");
        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Eating);
    }

    #[test]
    fn full_pet_ignores_food() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(0.0), PetActivity::default()))
            .id();
        let plate_e = app
            .world_mut()
            .spawn((Transform::from_xyz(5.0, 0.0, 0.0), RoomId(0), Plate { food: 4.0 }))
            .id();
        app.add_systems(Update, pet_behavior);
        app.update();

        assert_eq!(app.world().get::<Plate>(plate_e).unwrap().food, 4.0, "full pet ate anyway");
        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Idle);
    }

    #[test]
    fn pet_in_other_room_does_not_eat() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(5.0), PetActivity::default()))
            .id();
        let plate_e = app
            .world_mut()
            .spawn((Transform::from_xyz(5.0, 0.0, 0.0), RoomId(1), Plate { food: 4.0 }))
            .id();
        app.add_systems(Update, pet_behavior);
        app.update();

        assert_eq!(app.world().get::<Plate>(plate_e).unwrap().food, 4.0);
        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Idle);
    }

    #[test]
    fn pet_on_treadmill_earns_gold_and_hops_on() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(5.0), PetActivity::default()))
            .id();
        let mill = app
            .world_mut()
            .spawn((Transform::from_xyz(5.0, 0.0, 0.0), RoomId(0), Treadmill::default()))
            .id();
        app.add_systems(Update, pet_behavior);
        app.update();

        let treadmill = app.world().get::<Treadmill>(mill).unwrap();
        assert!((treadmill.pending - GOLD_PER_SEC).abs() < 1e-4, "gold not accrued: {treadmill:?}");
        assert!(treadmill.in_use);
        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Running);
        // 1s at HOP_ON_SPEED easily covers the 5px to the belt spot.
        let x = app.world().get::<Transform>(pet_e).unwrap().translation.x;
        assert_eq!(x, 5.0, "pet did not step onto the belt");
    }

    #[test]
    fn pet_walking_off_treadmill_is_not_pulled_back() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((
                Transform::from_xyz(0.0, 0.0, 0.0),
                RoomId(0),
                pet(5.0),
                PetActivity::default(),
                NavigationDestination(Some(Vec2::new(-100.0, 0.0))),
            ))
            .id();
        app.world_mut()
            .spawn((Transform::from_xyz(5.0, 0.0, 0.0), RoomId(0), Treadmill::default()));
        app.add_systems(Update, pet_behavior);
        app.update();

        assert_eq!(app.world().get::<Transform>(pet_e).unwrap().translation.x, 0.0);
    }

    #[test]
    fn carried_treadmill_and_plate_are_out_of_play() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(9.0), PetActivity::default()))
            .id();
        let carried = || CarriedByCursor {
            ground_z: 0.4,
            origin: Vec2::ZERO,
            grab_offset: Vec2::ZERO,
            color: Color::WHITE,
        };
        // Both are being dragged right past the pet.
        app.world_mut()
            .spawn((Transform::from_xyz(3.0, 0.0, 0.0), RoomId(0), Treadmill::default(), carried()));
        let plate_e = app
            .world_mut()
            .spawn((Transform::from_xyz(3.0, 0.0, 0.0), RoomId(0), Plate { food: 4.0 }, carried()))
            .id();
        app.add_systems(Update, pet_behavior);
        app.update();

        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Idle);
        let pending: f32 = app.world_mut().query::<&Treadmill>().iter(app.world()).map(|t| t.pending).sum();
        assert_eq!(pending, 0.0, "earned gold from a held treadmill");
        assert_eq!(app.world().get::<Plate>(plate_e).unwrap().food, 4.0, "ate from a held plate");
    }

    #[test]
    fn running_takes_precedence_over_eating() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(9.0), PetActivity::default()))
            .id();
        // Plate and treadmill both within range of the pet.
        let plate_e = app
            .world_mut()
            .spawn((Transform::from_xyz(3.0, 0.0, 0.0), RoomId(0), Plate { food: 4.0 }))
            .id();
        app.world_mut()
            .spawn((Transform::from_xyz(3.0, 0.0, 0.0), RoomId(0), Treadmill::default()));
        app.add_systems(Update, pet_behavior);
        app.update();

        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Running);
        assert_eq!(app.world().get::<Plate>(plate_e).unwrap().food, 4.0, "ate while running");
    }

    #[test]
    fn hungry_pet_seeks_distant_food() {
        let mut app = App::new();
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(9.0), NavigationDestination(None)))
            .id();
        app.world_mut()
            .spawn((Transform::from_xyz(100.0, 0.0, 0.0), RoomId(0), Plate { food: 4.0 }));
        app.add_systems(Update, seek_food);
        app.update();

        let nav = app.world().get::<NavigationDestination>(pet_e).unwrap();
        assert_eq!(nav.0, Some(Vec2::new(100.0, 0.0)), "did not target the plate");
    }

    /// End-to-end (render-free): a hungry pet with no goal seeks the plate,
    /// crosses the room, and once in range eats it down. `seek_food` and
    /// `pet_behavior` share a schedule here, so this also proves they compose
    /// without ECS access conflicts. Movement is simulated in the test (a step
    /// toward the nav target each frame) to avoid the render/asset dependencies
    /// of the real `sprite_movement`.
    #[test]
    fn pet_autonomously_walks_to_food_and_eats() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((
                Transform::from_xyz(0.0, 0.0, 0.0),
                RoomId(0),
                pet(9.0),
                PetActivity::default(),
                NavigationDestination(None),
            ))
            .id();
        let plate_e = app
            .world_mut()
            .spawn((Transform::from_xyz(60.0, 0.0, 0.0), RoomId(0), Plate { food: 8.0 }))
            .id();
        app.add_systems(Update, (seek_food, pet_behavior).chain());

        let mut ever_ate = false;
        for _ in 0..40 {
            app.update();
            if *app.world().get::<PetActivity>(pet_e).unwrap() == PetActivity::Eating {
                ever_ate = true;
            }
            // Stand in for sprite_movement: step toward the nav target, clearing
            // it on arrival just as the real mover does.
            let nav = app.world().get::<NavigationDestination>(pet_e).unwrap().0;
            if let Some(dest) = nav {
                let mut tf = app.world_mut().get_mut::<Transform>(pet_e).unwrap();
                let cur = tf.translation.truncate();
                let next = cur.move_towards(dest, 20.0);
                tf.translation.x = next.x;
                tf.translation.y = next.y;
                if next.distance(dest) < 1.0 {
                    app.world_mut().get_mut::<NavigationDestination>(pet_e).unwrap().0 = None;
                }
            }
        }

        assert!(ever_ate, "pet never reached the plate to eat");
        assert!(app.world().get::<VirtualPet>(pet_e).unwrap().hunger < 9.0, "pet stayed hungry");
        assert!(app.world().get::<Plate>(plate_e).unwrap().food < 8.0, "plate not eaten");
    }

    #[test]
    fn seek_ignores_empty_plates_and_existing_goals() {
        let mut app = App::new();
        // Hungry, but its plate is empty -> stays put.
        let empty = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(9.0), NavigationDestination(None)))
            .id();
        app.world_mut()
            .spawn((Transform::from_xyz(100.0, 0.0, 0.0), RoomId(0), Plate { food: 0.0 }));
        // Hungry, with a stocked plate it could reach, but already has a
        // destination -> the goal guard must leave it unchanged. Kept in its own
        // room so it can't be lured by the empty pet's plate.
        let busy = app
            .world_mut()
            .spawn((
                Transform::from_xyz(0.0, 0.0, 0.0),
                RoomId(1),
                pet(9.0),
                NavigationDestination(Some(Vec2::new(7.0, 7.0))),
            ))
            .id();
        app.world_mut()
            .spawn((Transform::from_xyz(100.0, 0.0, 0.0), RoomId(1), Plate { food: 4.0 }));
        app.add_systems(Update, seek_food);
        app.update();

        assert_eq!(app.world().get::<NavigationDestination>(empty).unwrap().0, None);
        assert_eq!(
            app.world().get::<NavigationDestination>(busy).unwrap().0,
            Some(Vec2::new(7.0, 7.0))
        );
    }
}
