//! The automatic feeder: put one down and hungry pets help themselves.
//!
//! A pet that's hungry and has no food in its room heads for a feeder (in
//! its own room, or the nearest one it can walk to). Any pet next to a
//! feeder with room for a bite, hungry or not, gets served a plate: as much
//! as it can eat, up to a full plate,
//! at the food's usual price, [`FOOD_PRICE`] gold a unit, paid from your
//! gold. It refills an empty plate left in front of it, or puts out a fresh
//! one, so the plates pile up, get tidied away or get smashed as ever (see
//! [`crate::habits`]). With no gold, it serves nothing.

use bevy::prelude::*;
use bevy::sprite::Anchor;

use crate::behavior::{PLATE_FOOD, PetActivity, Plate, SEEK_ENERGY};
use crate::depth::{ShadowCaster, YSort};
use crate::gold::Gold;
use crate::habits::Handled;
use crate::moods::Sulking;
use crate::room::RoomId;
use crate::rts::NavigationDestination;
use crate::tower::{HeadingIn, floor_of};
use crate::travel::{Travel, Ways};
use crate::virtualpet::VirtualPet;
use crate::{Carriable, CarriableKind, CarriedByCursor, nearest_walkable, spawn_item};

/// Gold a unit of food costs from the feeder: the same as from the shop.
pub const FOOD_PRICE: f32 = 5.0;
/// Where it serves, from where it stands: on the floor in front of it.
pub const SERVE: Vec2 = Vec2::new(0.0, -8.0);
/// How close a pet must be to the serving spot to be served.
const REACH: f32 = 24.0;
/// Seconds between plates from one feeder.
const SERVE_EVERY: f32 = 1.5;

/// An automatic feeder; `wait` counts down to when it can serve again.
#[derive(Component, Default)]
pub struct Feeder {
    wait: f32,
}

pub struct FeederPlugin;

impl Plugin for FeederPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                seek_feeder.after(crate::behavior::seek_food).before(crate::behavior::seek_treadmill),
                serve.before(crate::behavior::pet_behavior),
            ),
        );
    }
}

pub fn spawn_feeder(commands: &mut Commands, room: Entity, assets: &AssetServer, room_id: RoomId, at: Vec2) {
    commands.spawn((
        Sprite::from_image(assets.load("obj/feeder.png")),
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(at.x, at.y, 0.45),
        YSort::default(),
        ShadowCaster { width: 24 },
        Carriable { weight: 3 },
        Pickable::default(),
        Feeder::default(),
        CarriableKind::Feeder,
        room_id,
        ChildOf(room),
    ));
}

/// How many units a pet with `appetite` gets with `gold` to pay for them: as
/// much as it can eat (rounded up), up to a full plate, as far as the gold
/// goes.
pub fn portion(appetite: f32, gold: f32) -> u32 {
    let wanted = appetite.ceil().clamp(0.0, PLATE_FOOD) as u32;
    let affordable = (gold.max(0.0) / FOOD_PRICE).floor() as u32;
    wanted.min(affordable)
}

/// Serves a pet next to a feeder a plate of food, if none's there already.
#[allow(clippy::type_complexity)]
fn serve(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut gold: ResMut<Gold>,
    mut feeders: Query<(&Transform, &RoomId, &ChildOf, &mut Feeder), Without<CarriedByCursor>>,
    pets: Query<(&Transform, &RoomId, &VirtualPet, &PetActivity)>,
    mut plates: Query<(&Transform, &RoomId, &mut Plate), (Without<CarriedByCursor>, Without<Handled>)>,
) {
    let dt = time.delta_secs();
    for (tf, room, parent, mut feeder) in &mut feeders {
        feeder.wait = (feeder.wait - dt).max(0.0);
        if feeder.wait > 0.0 {
            continue;
        }
        let spot = tf.translation.truncate() + SERVE;
        // Someone next to it with room for a bite, and not already eating?
        let Some(pet) = pets
            .iter()
            .filter(|(p, r, pet, activity)| {
                *r == room
                    && p.translation.truncate().distance(spot) <= REACH
                    && **activity != PetActivity::Eating
                    && pet.appetite() >= 1.0
            })
            .map(|(.., pet, _)| pet)
            .next()
        else {
            continue;
        };
        // Food's already out.
        let near = |p: &Transform| p.translation.truncate().distance(spot) <= REACH;
        if plates.iter().any(|(p, r, plate)| r == room && plate.food > 0.0 && near(p)) {
            continue;
        }
        let units = portion(pet.appetite(), gold.0);
        feeder.wait = SERVE_EVERY;
        if units == 0 {
            // Out of gold: nothing to serve.
            continue;
        }
        gold.0 -= units as f32 * FOOD_PRICE;
        match plates.iter_mut().find(|(p, r, plate)| *r == room && plate.food <= 0.0 && near(p)) {
            Some((_, _, mut plate)) => plate.food = units as f32,
            None => spawn_item(&mut commands, parent.parent(), &assets, *room, CarriableKind::Plate, spot, units as f32),
        }
        commands.spawn((AudioPlayer::new(assets.load("sfx/take.ogg")), PlaybackSettings::DESPAWN));
        info!("the feeder serves {} {units} food for {} gold", pet.name, units as f32 * FOOD_PRICE);
    }
}

/// A hungry pet with no food in its room goes to a feeder: in its room, or
/// else the nearest it can get to. Not while there's no gold to pay for it.
#[allow(clippy::type_complexity)]
fn seek_feeder(
    mut commands: Commands,
    gold: Res<Gold>,
    ways: Ways,
    feeders: Query<(&Transform, &RoomId), (With<Feeder>, Without<CarriedByCursor>)>,
    plates: Query<(&RoomId, &Plate), Without<CarriedByCursor>>,
    mut pets: Query<
        (Entity, &Transform, &RoomId, &VirtualPet, &PetActivity, &mut NavigationDestination),
        (Without<Travel>, Without<HeadingIn>, Without<Sulking>),
    >,
) {
    if gold.0 < FOOD_PRICE || feeders.is_empty() {
        return;
    }
    for (entity, tf, &room, pet, activity, mut nav) in &mut pets {
        if nav.0.is_some()
            || *activity != PetActivity::Idle
            || pet.energy >= SEEK_ENERGY
            || pet.appetite() < 1.0
            || floor_of(room).is_some()
            || plates.iter().any(|(r, p)| *r == room && p.food > 0.0)
        {
            continue;
        }
        let pos = tf.translation.truncate();
        // Feeders here first (nearest), then elsewhere (fewest doors, roughly
        // by how far the room is).
        let here_first = |(ftf, froom): &(&Transform, &RoomId)| {
            let at = ftf.translation.truncate();
            let far = if **froom == room {
                at.distance(pos)
            } else {
                let (a, b) = (ways.room(room).map(|r| r.center), ways.room(**froom).map(|r| r.center));
                10_000.0 + a.zip(b).map_or(f32::MAX / 2.0, |(a, b)| a.distance(b))
            };
            far
        };
        let mut options: Vec<_> = feeders.iter().collect();
        options.sort_by(|a, b| here_first(a).total_cmp(&here_first(b)));
        for (ftf, &froom) in options {
            let spot = ftf.translation.truncate() + SERVE;
            if froom == room && pos.distance(spot) <= REACH * 0.75 {
                // Already there: wait to be served.
                break;
            }
            let goal = ways.map(froom).and_then(|m| nearest_walkable(spot, m)).unwrap_or(spot);
            if ways.send(&mut commands, entity, &mut nav, room, froom, goal, |_| false) {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portion_is_what_the_pet_can_eat_and_you_can_pay_for() {
        assert_eq!(portion(3.2, 1000.0), 4, "rounded up");
        assert_eq!(portion(20.0, 1000.0), PLATE_FOOD as u32, "a plate at most");
        assert_eq!(portion(6.0, 12.0), 2, "as far as the gold goes");
        assert_eq!(portion(6.0, 4.0), 0, "nothing for nothing");
        assert_eq!(portion(0.0, 1000.0), 0);
    }
}
