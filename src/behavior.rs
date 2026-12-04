//! Pet livelihood: eating from plates and running on treadmills for gold.
//!
//! Both mechanics are proximity-driven and run every frame. A pet standing on a
//! treadmill runs in place and earns [`Gold`]; a hungry pet next to a plate that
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
/// Gold earned per second while a pet runs on a treadmill.
const GOLD_PER_SEC: f32 = 5.0;
/// A pet hungrier than this will walk to food on its own.
const SEEK_HUNGER: f32 = 6.0;
/// Food a freshly served plate holds.
pub const PLATE_FOOD: f32 = 8.0;

/// The player's currency, earned by pets running on treadmills.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct Gold(pub f32);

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

/// A treadmill: a pet standing on it runs and generates [`Gold`].
#[derive(Component)]
pub struct Treadmill;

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
        app.init_resource::<Gold>()
            .add_systems(Startup, setup_hud)
            .add_systems(Update, (update_plate_visuals, update_hud));
    }
}

/// Decides each pet's activity by proximity: running on a treadmill (earning
/// gold) takes precedence; otherwise a hungry pet next to a stocked plate eats.
pub fn pet_behavior(
    time: Res<Time>,
    mut gold: ResMut<Gold>,
    mut pets: Query<(&Transform, &RoomId, &mut VirtualPet, &mut PetActivity)>,
    mut plates: Query<(&Transform, &RoomId, &mut Plate), Without<CarriedByCursor>>,
    treadmills: Query<(&Transform, &RoomId), (With<Treadmill>, Without<CarriedByCursor>)>,
) {
    let dt = time.delta_secs();
    for (pet_tf, pet_room, mut pet, mut activity) in &mut pets {
        *activity = PetActivity::Idle;
        let pos = pet_tf.translation.truncate();

        // On a treadmill? Run in place for gold (and don't also eat).
        let running = treadmills
            .iter()
            .any(|(tf, room)| room == pet_room && pos.distance(tf.translation.truncate()) <= RUN_RANGE);
        if running {
            gold.0 += GOLD_PER_SEC * dt;
            *activity = PetActivity::Running;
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

/// Marks the HUD gold readout so [`update_hud`] can find it.
#[derive(Component)]
struct GoldText;

fn setup_hud(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn((
        Text::new("Gold: 0"),
        TextFont {
            font: asset_server.load("fonts/unifont-16.0.03.otf").into(),
            font_size: FontSize::Px(24.0),
            ..default()
        },
        TextColor(Color::srgb(0.95, 0.85, 0.2)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(8.0),
            left: Val::Px(8.0),
            ..default()
        },
        // The readout sits over the play area; never let it eat clicks.
        Pickable::IGNORE,
        GoldText,
    ));
}

fn update_hud(gold: Res<Gold>, mut text: Query<&mut Text, With<GoldText>>) {
    if !gold.is_changed() {
        return;
    }
    for mut t in &mut text {
        t.0 = format!("Gold: {}", gold.0.floor() as u64);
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
        app.init_resource::<Gold>();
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
    fn pet_on_treadmill_earns_gold() {
        let mut app = test_app();
        let pet_e = app
            .world_mut()
            .spawn((Transform::from_xyz(0.0, 0.0, 0.0), RoomId(0), pet(5.0), PetActivity::default()))
            .id();
        app.world_mut()
            .spawn((Transform::from_xyz(5.0, 0.0, 0.0), RoomId(0), Treadmill));
        app.add_systems(Update, pet_behavior);
        app.update();

        assert!(app.world().resource::<Gold>().0 > 0.0, "no gold earned");
        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Running);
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
            .spawn((Transform::from_xyz(3.0, 0.0, 0.0), RoomId(0), Treadmill, carried()));
        let plate_e = app
            .world_mut()
            .spawn((Transform::from_xyz(3.0, 0.0, 0.0), RoomId(0), Plate { food: 4.0 }, carried()))
            .id();
        app.add_systems(Update, pet_behavior);
        app.update();

        assert_eq!(*app.world().get::<PetActivity>(pet_e).unwrap(), PetActivity::Idle);
        assert_eq!(app.world().resource::<Gold>().0, 0.0, "earned gold from a held treadmill");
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
            .spawn((Transform::from_xyz(3.0, 0.0, 0.0), RoomId(0), Treadmill));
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
