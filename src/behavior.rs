//! Pet livelihood: eating from plates and running on treadmills for gold.
//!
//! Both mechanics are proximity-driven and run every frame. A pet standing on a
//! treadmill hops onto the belt and runs in place, and the treadmill builds up
//! gold that it shoots out as coins (see [`crate::gold`]); a pet that isn't full
//! next to a plate that still holds food nibbles it, restoring its energy. Pets
//! low on energy seek food on their own ([`seek_food`]), walking to the nearest
//! stocked plate in their room, and rested pets go back to a free treadmill
//! ([`seek_treadmill`]). Running and time use up energy, and a worn-out pet
//! can't run (see [`VirtualPet`] for the stats). The current choice is recorded
//! in [`PetActivity`] so the animation can show it (running plays the walk
//! cycle in place).
//!
//! These systems compare room-local positions and only ever pair a pet with a
//! plate/treadmill that shares its [`RoomId`], so rooms stay isolated. A plate
//! or treadmill being dragged by the player is out of play until it's set down.

use bevy::prelude::*;

use crate::CarriedByCursor;
use crate::gear::Perk;
use crate::room::RoomId;
use crate::rts::NavigationDestination;
use crate::virtualpet::VirtualPet;

/// How close (room-local px) a pet must be to a plate to eat or a treadmill to run.
const EAT_RANGE: f32 = 28.0;
const RUN_RANGE: f32 = 28.0;
/// Food units eaten per second.
const EAT_RATE: f32 = 2.0;
/// Gold a treadmill builds up per second while a pet runs on it.
pub const GOLD_PER_SEC: f32 = 5.0;
/// Speed (px/s) at which a running pet steps onto the middle of the belt.
const HOP_ON_SPEED: f32 = 60.0;
/// Seconds per belt frame while a treadmill is running.
const BELT_FRAME_SECS: f32 = 0.08;
/// A pet with less energy than this walks to food on its own, and one with
/// at least `RESTED` goes back to running.
pub const SEEK_ENERGY: f32 = 35.0;
const RESTED: f32 = 90.0;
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
    /// Who's running on it: there's only room for one at a time.
    pub runner: Option<Entity>,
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
/// accrues gold on the treadmill) takes precedence, if the pet is fit to run;
/// otherwise a pet that isn't full eats from a stocked plate next to it. A
/// runner with nowhere else to go steps onto the middle of the belt. Then the
/// pet's stats tick.
/// Food units a pet must be able to eat before it starts a meal, and below
/// which it's had enough (the last crumbs of a meal would never quite fill
/// it, with energy draining all the while).
const PECKISH: f32 = 1.0;
const FULL: f32 = 0.02;

pub fn pet_behavior(
    time: Res<Time>,
    mut pets: Query<(
        Entity,
        &mut Transform,
        &RoomId,
        &mut VirtualPet,
        &mut PetActivity,
        Option<&NavigationDestination>,
        Has<crate::moods::Sulking>,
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
    for (entity, mut pet_tf, pet_room, mut pet, mut activity, nav, sulking) in &mut pets {
        let was_eating = *activity == PetActivity::Eating;
        *activity = decide(dt, entity, &mut pet_tf, pet_room, &mut pet, nav, was_eating, sulking, &mut plates, &mut treadmills);
        pet.tick(dt, *activity == PetActivity::Running);
    }
    // A treadmill nobody ran on this frame is free again.
    for (_, _, mut treadmill) in &mut treadmills {
        if !treadmill.in_use && treadmill.runner.is_some() {
            treadmill.runner = None;
        }
    }
}

fn decide(
    dt: f32,
    me: Entity,
    pet_tf: &mut Transform,
    pet_room: &RoomId,
    pet: &mut VirtualPet,
    nav: Option<&NavigationDestination>,
    was_eating: bool,
    // A sulking pet won't run (though it'll eat what's in front of it).
    sulking: bool,
    plates: &mut Query<(&Transform, &RoomId, &mut Plate), (Without<CarriedByCursor>, Without<VirtualPet>)>,
    treadmills: &mut Query<(&Transform, &RoomId, &mut Treadmill), (Without<CarriedByCursor>, Without<VirtualPet>)>,
) -> PetActivity {
    let pos = pet_tf.translation.truncate();

    // On a treadmill? Run in place for gold (and don't also eat).
    if pet.can_run() && !sulking {
        let nearest = treadmills
            .iter_mut()
            .filter(|(tf, room, t)| {
                *room == pet_room
                    && pos.distance(tf.translation.truncate()) <= RUN_RANGE
                    && t.runner.is_none_or(|r| r == me)
            })
            .min_by(|(a, _, _), (b, _, _)| {
                let da = pos.distance_squared(a.translation.truncate());
                let db = pos.distance_squared(b.translation.truncate());
                da.total_cmp(&db)
            });
        if let Some((tf, _, mut treadmill)) = nearest {
            // A brimmed hat earns more.
            treadmill.pending += GOLD_PER_SEC * dt * (1.0 + pet.gear.perk(Perk::Gold));
            treadmill.in_use = true;
            treadmill.runner = Some(me);
            // Hop onto the belt, unless walking somewhere (e.g. off it).
            if nav.is_none_or(|n| n.0.is_none()) {
                let spot = tf.translation.truncate();
                let step = pos.move_towards(spot, HOP_ON_SPEED * dt);
                pet_tf.translation.x = step.x;
                pet_tf.translation.y = step.y;
            }
            return PetActivity::Running;
        }
    }

    // Full pets leave the food alone, and one that's only a little peckish
    // doesn't start a meal (but finishes one it's started).
    let appetite = pet.appetite();
    if appetite <= FULL || (!was_eating && appetite < PECKISH) {
        return PetActivity::Idle;
    }
    for (tf, room, mut plate) in plates.iter_mut() {
        if room != pet_room || plate.food <= 0.0 || pos.distance(tf.translation.truncate()) > EAT_RANGE {
            continue;
        }
        // A bite is limited by the elapsed time, what's left, and how much
        // the pet can still eat — so it stops exactly at full.
        let bite = (EAT_RATE * dt).min(plate.food).min(appetite);
        plate.food -= bite;
        pet.eat(bite);
        return PetActivity::Eating;
    }
    PetActivity::Idle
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

/// Autonomy: a pet low on energy with nowhere else to be walks to the
/// nearest stocked plate in its room. Leaves pets that already have a
/// destination (a player command, or a goal set last frame) alone.
pub fn seek_food(
    mut pets: Query<(&Transform, &RoomId, &VirtualPet, &mut NavigationDestination)>,
    plates: Query<(&Transform, &RoomId, &Plate), Without<CarriedByCursor>>,
) {
    for (tf, room, pet, mut nav) in &mut pets {
        if nav.0.is_some() || pet.energy >= SEEK_ENERGY {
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

/// Autonomy: a rested pet that's idle goes back to work on the nearest
/// treadmill in its room that nobody else is on.
pub fn seek_treadmill(
    mut pets: Query<(Entity, &Transform, &RoomId, &VirtualPet, &PetActivity, &mut NavigationDestination)>,
    treadmills: Query<(&Transform, &RoomId), (With<Treadmill>, Without<CarriedByCursor>, Without<VirtualPet>)>,
) {
    let spots: Vec<(Entity, Vec2, RoomId, Option<Vec2>)> = pets
        .iter()
        .map(|(e, tf, room, _, _, nav)| (e, tf.translation.truncate(), *room, nav.0))
        .collect();
    for (entity, tf, room, pet, activity, mut nav) in &mut pets {
        // Pets in the tower have fighting to do.
        if nav.0.is_some()
            || *activity != PetActivity::Idle
            || pet.energy < RESTED
            || !pet.can_run()
            || crate::tower::floor_of(*room).is_some()
        {
            continue;
        }
        let pos = tf.translation.truncate();
        let free = |spot: Vec2| {
            spots.iter().all(|(other, at, r, goal)| {
                *other == entity
                    || *r != *room
                    || (at.distance(spot) > RUN_RANGE && goal.is_none_or(|g| g.distance(spot) > RUN_RANGE))
            })
        };
        let best = treadmills
            .iter()
            .filter(|(_, r)| *r == room)
            .map(|(t, _)| t.translation.truncate())
            .filter(|&spot| free(spot))
            .min_by(|a, b| pos.distance_squared(*a).total_cmp(&pos.distance_squared(*b)));
        if let Some(spot) = best {
            nav.0 = Some(spot);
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

    /// A pet whose energy is `100 - 10 * hunger` (so 0 is full, 9 is starving).
    fn pet(hunger: f32) -> VirtualPet {
        let mut p = VirtualPet::new("Test", crate::virtualpet::PetLook::Girl);
        p.energy = 100.0 - 10.0 * hunger;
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

        assert!(app.world().get::<VirtualPet>(pet_e).unwrap().energy > 50.0, "energy did not rise");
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
        let carried = || CarriedByCursor::new(0.4, Vec2::ZERO, Vec2::ZERO);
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
        assert!(app.world().get::<VirtualPet>(pet_e).unwrap().energy > 10.0, "pet stayed hungry");
        assert!(app.world().get::<Plate>(plate_e).unwrap().food < 8.0, "plate not eaten");
    }

    #[test]
    fn a_treadmill_has_room_for_one_runner() {
        let mut app = test_app();
        let a = app.world_mut().spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(5.0), PetActivity::default())).id();
        let b = app.world_mut().spawn((Transform::from_xyz(2.0, 0.0, 0.0), RoomId(0), pet(5.0), PetActivity::default())).id();
        let mill = app.world_mut().spawn((Transform::from_xyz(5.0, 0.0, 0.0), RoomId(0), Treadmill::default())).id();
        app.add_systems(Update, pet_behavior);
        for _ in 0..3 {
            app.update();
        }
        let running = [a, b].map(|p| *app.world().get::<PetActivity>(p).unwrap() == PetActivity::Running);
        assert_eq!(running.iter().filter(|r| **r).count(), 1, "{running:?}");
        let runner = app.world().get::<Treadmill>(mill).unwrap().runner;
        assert!(runner == Some(a) || runner == Some(b));
        // Only one runner's worth of gold.
        assert!(app.world().get::<Treadmill>(mill).unwrap().pending <= GOLD_PER_SEC * 3.0 + 1e-3);
    }

    #[test]
    fn exhausted_pet_doesnt_run() {
        let mut app = test_app();
        let mut tired = pet(0.0);
        tired.energy = 1.0;
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), tired, PetActivity::default()))
            .id();
        let mill = app
            .world_mut()
            .spawn((Transform::from_xyz(5.0, 0.0, 0.0), RoomId(0), Treadmill::default()))
            .id();
        app.add_systems(Update, pet_behavior);
        app.update();
        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Idle);
        assert_eq!(app.world().get::<Treadmill>(mill).unwrap().pending, 0.0);
    }

    #[test]
    fn rested_pet_goes_to_a_free_treadmill() {
        let mut app = App::new();
        let rested = || (RoomId(0), pet(0.0), PetActivity::Idle, NavigationDestination(None));
        let a = app.world_mut().spawn((Transform::from_xyz(0.0, 0.0, 0.0), rested())).id();
        // Someone is already on the near treadmill; the far one is free.
        app.world_mut().spawn((Transform::from_xyz(50.0, 0.0, 0.0), rested()));
        app.world_mut().spawn((Transform::from_xyz(50.0, 0.0, 0.0), RoomId(0), Treadmill::default()));
        app.world_mut().spawn((Transform::from_xyz(-120.0, 0.0, 0.0), RoomId(0), Treadmill::default()));
        app.add_systems(Update, seek_treadmill);
        app.update();
        assert_eq!(app.world().get::<NavigationDestination>(a).unwrap().0, Some(Vec2::new(-120.0, 0.0)));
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
