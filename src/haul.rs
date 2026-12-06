//! Mochi and the dead: she drags remains about behind her.
//!
//! Coming into a room with remains in it, she may (one time in five) go and
//! take hold of them; and now and then, with remains lying near her, she
//! may do the same. Then she drags them along wherever she goes, room to
//! room, and enjoys it as much as a pet enjoys being outside. She wanders
//! off to other rooms three times as often meanwhile (see
//! [`crate::moods`]), and leaves plates alone (see [`crate::habits`]).
//! Take them off her (pick them up, put them away, throw them out) and she's
//! put out: 20 happiness gone.

use std::collections::HashMap;

use bevy::prelude::*;

use crate::gold::CoinRng;
use crate::habits::{Flung, Remains};
use crate::petcard::raise;
use crate::room::{Room, RoomId, Rooms};
use crate::rts::NavigationDestination;
use crate::tower::floor_of;
use crate::travel::Travel;
use crate::virtualpet::{PetLook, STAT_MAX, VirtualPet};
use crate::{CarriedByCursor, ROOM_TRASH, is_walkable};

/// The chance she goes for remains in a room she's just come into.
const ON_ENTRY: f32 = 0.2;
/// Every so often (seconds), with remains this close (px), the chance she
/// goes for them.
const NEARBY_EVERY: f32 = 4.0;
const NEARBY_RANGE: f32 = 90.0;
const NEARBY: f32 = 0.15;
/// How close she gets to take hold, and how far behind her they trail.
const REACH: f32 = 14.0;
const TRAIL: f32 = 22.0;
/// How fast (px a second) they swing round behind her.
const SWING: f32 = 90.0;
/// Happiness a second while dragging (the same as outside), and what it
/// costs her to have them taken away.
const DRAG_JOY: f32 = 0.5;
const TAKEN_AWAY: f32 = 20.0;

/// Who drags remains about.
pub fn hauls(look: PetLook) -> bool {
    look == PetLook::Scruffy
}

/// Mochi dragging these remains behind her.
#[derive(Component, Clone, Copy, Debug)]
pub struct Dragging(pub Entity);

/// Mochi on her way to take hold of these remains.
#[derive(Component, Clone, Copy, Debug)]
pub struct GoingFor(pub Entity);

pub struct HaulPlugin;

impl Plugin for HaulPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, haul);
    }
}

/// The remains a pet in `room` could take hold of, nearest `pos` first.
fn free_remains(
    remains: &Query<(Entity, &mut Transform, &RoomId, Has<CarriedByCursor>, Has<Flung>), (With<Remains>, Without<VirtualPet>)>,
    taken: &[Entity],
    room: RoomId,
    pos: Vec2,
) -> Option<(Entity, Vec2)> {
    remains
        .iter()
        .filter(|(e, _, r, carried, flung)| **r == room && !carried && !flung && !taken.contains(e))
        .map(|(e, tf, ..)| (e, tf.translation.truncate()))
        .min_by(|a, b| a.1.distance_squared(pos).total_cmp(&b.1.distance_squared(pos)))
}

/// Mochi going for remains, dragging them about, and having them taken off
/// her.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn haul(
    mut commands: Commands,
    time: Res<Time>,
    mut rng: ResMut<CoinRng>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    mut pets: Query<(
        Entity,
        &Transform,
        &RoomId,
        &mut VirtualPet,
        &mut NavigationDestination,
        Option<&Dragging>,
        Option<&GoingFor>,
        Has<Travel>,
    )>,
    mut remains: Query<(Entity, &mut Transform, &RoomId, Has<CarriedByCursor>, Has<Flung>), (With<Remains>, Without<VirtualPet>)>,
    mut last_room: Local<HashMap<Entity, RoomId>>,
    mut since_look: Local<HashMap<Entity, f32>>,
    mut was: Local<HashMap<Entity, Vec2>>,
) {
    let dt = time.delta_secs();
    last_room.retain(|e, _| pets.contains(*e));
    since_look.retain(|e, _| pets.contains(*e));
    was.retain(|e, _| pets.contains(*e));
    // Remains someone has hold of already.
    let taken: Vec<Entity> = pets.iter().filter_map(|p| p.5.map(|d| d.0).or(p.6.map(|g| g.0))).collect();
    for (pet_e, tf, &room, mut pet, mut nav, dragging, going, travelling) in &mut pets {
        if !hauls(pet.look) {
            continue;
        }
        let pos = tf.translation.truncate();
        // Where she was last frame (in this room), for which way she's going.
        let came_from = was.insert(pet_e, pos);
        let came_in = last_room.insert(pet_e, room).is_some_and(|was| was != room);
        let room_entity = rooms.by_id.get(&room).copied();
        let map = room_entity.and_then(|e| room_q.get(e).ok()).and_then(|r| images.get(&r.collision));

        if let Some(&Dragging(body)) = dragging {
            let Ok((_, mut body_tf, &body_room, carried, flung)) = remains.get_mut(body) else {
                // Gone for good (thrown away from the trash room).
                taken_away(&mut commands, pet_e, &mut pet);
                continue;
            };
            if floor_of(room).is_some() {
                // Into the tower: she lets go at the door.
                commands.entity(pet_e).remove::<Dragging>();
                continue;
            }
            if carried || flung || (body_room == ROOM_TRASH && room != ROOM_TRASH) {
                taken_away(&mut commands, pet_e, &mut pet);
                continue;
            }
            if body_room != room {
                // She's gone through a door: they come through after her,
                // on the floor just by her.
                if let Some(room_e) = room_entity {
                    commands.entity(body).insert((ChildOf(room_e), room));
                }
                let next = map.and_then(|m| crate::nearest_walkable(pos + Vec2::new(TRAIL, 0.0), m)).unwrap_or(pos);
                body_tf.translation.x = next.x;
                body_tf.translation.y = next.y;
                continue;
            }
            // Trailing behind her at arm's length: pulled along when she
            // walks off, and swung round behind her when she walks their way.
            let at = body_tf.translation.truncate();
            let off = at - pos;
            let moving = (pos - came_from.unwrap_or(pos)).try_normalize();
            let next = if off.length() > TRAIL {
                Some(pos + off.normalize() * TRAIL)
            } else if let Some(dir) = moving.filter(|_| off.length() < TRAIL - 1.0) {
                let behind = pos - dir * TRAIL;
                Some(at + (behind - at).clamp_length_max(SWING * dt))
            } else {
                None
            };
            if let Some(next) = next.map(Vec2::round)
                && map.is_none_or(|m| is_walkable(next, m))
            {
                body_tf.translation.x = next.x;
                body_tf.translation.y = next.y;
            }
            let joy = (pet.happiness + DRAG_JOY * dt).min(STAT_MAX);
            if joy != pet.happiness {
                pet.happiness = joy;
            }
            continue;
        }

        if let Some(&GoingFor(body)) = going {
            let here = remains.get(body).ok().filter(|(_, _, r, carried, flung)| **r == room && !carried && !flung);
            match here {
                Some((_, body_tf, ..)) if body_tf.translation.truncate().distance(pos) <= REACH => {
                    info!("{} takes hold of some remains", pet.name);
                    commands.entity(pet_e).remove::<GoingFor>().insert(Dragging(body));
                    nav.0 = None;
                }
                Some(_) if nav.0.is_some() => {}
                _ => {
                    commands.entity(pet_e).remove::<GoingFor>();
                }
            }
            continue;
        }

        if floor_of(room).is_some() || room == ROOM_TRASH {
            continue;
        }
        // Just come in, or every so often with remains close by.
        let look = since_look.entry(pet_e).or_insert(0.0);
        *look += dt;
        let Some((body, at)) = free_remains(&remains, &taken, room, pos) else {
            continue;
        };
        let wants = if came_in {
            rng.range(0.0, 1.0) < ON_ENTRY
        } else if *look >= NEARBY_EVERY && !travelling && at.distance(pos) <= NEARBY_RANGE {
            *look = 0.0;
            rng.range(0.0, 1.0) < NEARBY
        } else {
            false
        };
        if wants {
            commands.entity(pet_e).remove::<Travel>().insert(GoingFor(body));
            nav.0 = Some(at);
        }
    }
}

/// Mochi's remains taken off her: she's put out.
fn taken_away(commands: &mut Commands, pet_e: Entity, pet: &mut VirtualPet) {
    pet.happiness = (pet.happiness - TAKEN_AWAY).max(0.0);
    info!("{}'s remains are taken away: happiness now {:.0}", pet.name, pet.happiness);
    commands.entity(pet_e).remove::<Dragging>();
    raise(commands, pet_e);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mochi_hauls() {
        assert!(hauls(PetLook::Scruffy));
        for look in [PetLook::Girl, PetLook::Bob, PetLook::Retriever] {
            assert!(!hauls(look));
        }
    }
}
