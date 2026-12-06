//! Moods: how the pets get about on their own, and what cheers them up or
//! gets them down.
//!
//! - Idle pets **wander**: a few steps now and then, and every so often
//!   over to a neighbouring room.
//! - **Outside** cheers pets up while they're there. Except Pochi: give her
//!   a few seconds out there and she's miserable.
//! - **Remains** upset the pets who see them: a pet loses half its happiness
//!   for each set it comes across. Tama takes it hardest and loses all of
//!   it, Biscuit doesn't mind his own, and Mochi doesn't mind at all: she
//!   drags them about (see [`crate::haul`]), and wanders off to other rooms
//!   three times as often while she does.
//! - **Tama** is particular about hats. The first one she's given makes her
//!   as happy as can be, and it's hers from then on: take it off or swap it
//!   and her happiness drops to nothing until she has it back (and getting it
//!   back doesn't make up for losing it). With no happiness left she sits
//!   down and won't budge ([`Sulking`]) until she's cheered up a little.
//!
//! Any of these raises the pet's stat card (see [`crate::petcard`]).

use std::collections::HashMap;

use bevy::prelude::*;

use crate::behavior::PetActivity;
use crate::habits::Remains;
use crate::nearest_walkable;
use crate::petcard::raise;
use crate::room::RoomId;
use crate::rts::NavigationDestination;
use crate::tower::{HeadingIn, floor_of};
use crate::travel::{Travel, Ways};
use crate::virtualpet::{PetLook, STAT_MAX, VirtualPet};

/// Seconds an idle pet stands about before wandering, at least and at most.
const WANDER_WAIT: (f32, f32) = (5.0, 14.0);
/// How far (px) a stroll round the room goes, at least and at most.
const STROLL: (f32, f32) = (20.0, 70.0);
/// One wander in this many is over to another room; three in this many for
/// Mochi dragging remains about (see [`crate::haul`]).
const VENTURE_ODDS: u32 = 5;
const DRAGGING_VENTURES: u32 = 3;
/// Happiness a pet gains per second outside.
const OUTSIDE_JOY: f32 = 0.5;
/// How long Pochi lasts outside before it gets to her, and how fast she
/// sours once it has.
const POCHI_PATIENCE: f32 = 3.0;
const POCHI_GLOOM: f32 = 5.0;
/// Happiness lost on seeing remains, as a share of the most a pet can have.
const GRIEF: f32 = 0.5;
/// Happiness Tama needs before she'll get up again.
const CHEERED_UP: f32 = 5.0;

/// Tama, out of happiness: sitting where she is, refusing to go anywhere.
#[derive(Component)]
pub struct Sulking;

pub struct MoodsPlugin;

impl Plugin for MoodsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(MoodRng(0x5eed_cafe_f00d))
            .add_systems(Update, (tama_and_her_hat, outside, see_remains, sulk).chain())
            .add_systems(FixedUpdate, wander.before(crate::behavior::seek_food));
    }
}

/// A small xorshift, so scenario runs wander the same way each time.
#[derive(Resource)]
struct MoodRng(u64);

impl MoodRng {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, (lo, hi): (f32, f32)) -> f32 {
        lo + (hi - lo) * self.next()
    }

    fn below(&mut self, n: u32) -> u32 {
        ((self.next() * n as f32) as u32).min(n.saturating_sub(1))
    }
}

/// Whether `pet` minds remains of `look`.
fn minds(pet: PetLook, look: PetLook) -> bool {
    match pet {
        PetLook::Scruffy => false,
        PetLook::Retriever => look != PetLook::Retriever,
        PetLook::Girl | PetLook::Bob => true,
    }
}

/// What seeing remains costs `pet` in happiness.
fn grief(pet: PetLook) -> f32 {
    if pet == PetLook::Bob { STAT_MAX } else { STAT_MAX * GRIEF }
}

/// Tama's hat: the first makes her day; without it (or with another) she
/// has no happiness at all. True if that's news.
fn hat_mood(pet: &mut VirtualPet) -> bool {
    if pet.look != PetLook::Bob {
        return false;
    }
    match (pet.beloved_hat, pet.gear.hat) {
        (None, Some(hat)) => {
            pet.beloved_hat = Some(hat);
            pet.happiness = STAT_MAX;
            true
        }
        (Some(beloved), worn) if worn != Some(beloved) && pet.happiness > 0.0 => {
            // Kept at nothing: only news if there was something to lose
            // (not the trickle a rest or a bite would add back).
            let news = pet.happiness > CHEERED_UP;
            pet.happiness = 0.0;
            news
        }
        _ => false,
    }
}

fn tama_and_her_hat(mut commands: Commands, mut pets: Query<(Entity, &mut VirtualPet)>) {
    for (entity, mut pet) in &mut pets {
        // Only touch the pet when it changes, so change detection stays useful.
        let before = pet.happiness;
        let news = pet.look == PetLook::Bob && hat_mood(pet.bypass_change_detection());
        if pet.happiness != before {
            pet.set_changed();
        }
        if news {
            info!("{}'s hat: happiness now {:.0}", pet.name, pet.happiness);
            raise(&mut commands, entity);
        }
    }
}

/// Fresh air cheers pets up; Pochi can't stand it after a moment.
fn outside(
    time: Res<Time>,
    mut pets: Query<(Entity, &RoomId, &mut VirtualPet)>,
    mut out_since: Local<HashMap<Entity, f32>>,
) {
    let dt = time.delta_secs();
    out_since.retain(|e, _| pets.contains(*e));
    for (entity, room, mut pet) in &mut pets {
        if *room != crate::ROOM_OUTSIDE {
            out_since.remove(&entity);
            continue;
        }
        let secs = out_since.entry(entity).or_default();
        *secs += dt;
        let change = if pet.look == PetLook::Girl {
            if *secs > POCHI_PATIENCE { -POCHI_GLOOM } else { 0.0 }
        } else {
            OUTSIDE_JOY
        };
        let next = (pet.happiness + change * dt).clamp(0.0, STAT_MAX);
        if next != pet.happiness {
            pet.happiness = next;
        }
    }
}

/// A pet that comes across remains it hasn't seen before takes it to heart.
fn see_remains(
    mut commands: Commands,
    remains: Query<(&Remains, &RoomId)>,
    mut pets: Query<(Entity, &RoomId, &mut VirtualPet)>,
) {
    for (remains, room) in &remains {
        for (entity, pet_room, mut pet) in &mut pets {
            if pet_room != room || pet.seen.contains(&remains.id) {
                continue;
            }
            pet.seen.push(remains.id);
            if !minds(pet.look, remains.look) {
                continue;
            }
            pet.happiness = (pet.happiness - grief(pet.look)).max(0.0);
            info!("{} sees remains: happiness now {:.0}", pet.name, pet.happiness);
            raise(&mut commands, entity);
        }
    }
}

/// Tama with no happiness left sits down; cheered up a little, she gets up.
/// (The tower's no place for a sulk: she's too busy there.)
fn sulk(
    mut commands: Commands,
    pets: Query<(Entity, &VirtualPet, &RoomId, Has<Sulking>)>,
) {
    for (entity, pet, room, sulking) in &pets {
        let fighting = floor_of(*room).is_some();
        let want = pet.look == PetLook::Bob
            && !fighting
            && if sulking { pet.happiness < CHEERED_UP } else { pet.happiness <= 0.0 };
        if want && !sulking {
            info!("{} sits down in a sulk", pet.name);
            commands.entity(entity).try_insert(Sulking);
            raise(&mut commands, entity);
        } else if !want && sulking {
            info!("{} gets up again", pet.name);
            commands.entity(entity).try_remove::<Sulking>();
        }
    }
}

/// A sulking pet goes nowhere, whoever asks. Runs just before pets move.
pub fn stay_put(mut commands: Commands, mut pets: Query<(Entity, &mut NavigationDestination), With<Sulking>>) {
    for (entity, mut nav) in &mut pets {
        if nav.0.is_some() {
            nav.0 = None;
        }
        commands.entity(entity).try_remove::<(Travel, HeadingIn)>();
    }
}

/// Idle pets wander now and then: a stroll round the room, or sometimes over
/// to the next room.
fn wander(
    mut commands: Commands,
    time: Res<Time>,
    mut rng: ResMut<MoodRng>,
    ways: Ways,
    mut pets: Query<(
        Entity,
        &Transform,
        &RoomId,
        &VirtualPet,
        &PetActivity,
        &mut NavigationDestination,
        Has<Travel>,
        Has<HeadingIn>,
        Has<Sulking>,
        Has<crate::haul::Dragging>,
    )>,
    mut waits: Local<HashMap<Entity, f32>>,
) {
    let dt = time.delta_secs();
    waits.retain(|e, _| pets.contains(*e));
    for (entity, tf, &room, pet, activity, mut nav, travelling, heading, sulking, dragging) in &mut pets {
        let busy = nav.0.is_some()
            || travelling
            || heading
            || sulking
            || *activity != PetActivity::Idle
            || floor_of(room).is_some();
        let wait = waits.entry(entity).or_insert(0.0);
        if busy {
            *wait = 0.0;
            continue;
        }
        if *wait <= 0.0 {
            *wait = rng.range(WANDER_WAIT);
        }
        *wait -= dt;
        if *wait > 0.0 {
            continue;
        }
        *wait = rng.range(WANDER_WAIT);
        let pos = tf.translation.truncate();
        let ventures = if dragging { DRAGGING_VENTURES } else { 1 };
        if rng.below(VENTURE_ODDS) < ventures && venture(&mut commands, &mut rng, &ways, entity, &mut nav, room, pet.look) {
            continue;
        }
        // A stroll.
        let Some(map) = ways.map(room) else {
            continue;
        };
        let angle = rng.next() * std::f32::consts::TAU;
        let step = Vec2::from_angle(angle) * rng.range(STROLL) * Vec2::new(1.0, 0.5);
        if let Some(spot) = nearest_walkable(pos + step, map) {
            if spot.distance(pos) > 4.0 {
                nav.0 = Some(spot);
            }
        }
    }
}

/// Rooms a pet won't wander into: the trash room, and (for Pochi) outside.
fn shuns(look: PetLook, room: RoomId) -> bool {
    room == crate::ROOM_TRASH || (look == PetLook::Girl && room == crate::ROOM_OUTSIDE)
}

/// Sends a pet off to a random spot in a neighbouring room. False if there's
/// nowhere to go.
fn venture(
    commands: &mut Commands,
    rng: &mut MoodRng,
    ways: &Ways,
    pet: Entity,
    nav: &mut NavigationDestination,
    here: RoomId,
    look: PetLook,
) -> bool {
    let mut next: Vec<RoomId> = ways
        .world
        .links
        .iter()
        .filter_map(|l| {
            if l.a == here {
                Some(l.b)
            } else if l.b == here {
                Some(l.a)
            } else {
                None
            }
        })
        .filter(|r| ways.open(*r) && !shuns(look, *r))
        .collect();
    next.sort_by_key(|r| r.0);
    next.dedup();
    if next.is_empty() {
        return false;
    }
    let to = next[rng.below(next.len() as u32) as usize];
    let (Some(room), Some(map)) = (ways.room(to), ways.map(to)) else {
        return false;
    };
    let guess = Vec2::new(rng.range((-0.6, 0.6)) * room.half_size.x, rng.range((-0.6, 0.0)) * room.half_size.y);
    let Some(goal) = nearest_walkable(guess, map) else {
        return false;
    };
    ways.send(commands, pet, nav, here, to, goal, |r| shuns(look, r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gear::{Gear, GearKind};

    #[test]
    fn mochi_minds_nothing_and_biscuit_not_his_own() {
        for look in PetLook::SEQUENCE {
            assert!(!minds(PetLook::Scruffy, look));
        }
        assert!(!minds(PetLook::Retriever, PetLook::Retriever));
        assert!(minds(PetLook::Retriever, PetLook::Girl));
        assert!(minds(PetLook::Girl, PetLook::Girl));
        assert_eq!(grief(PetLook::Bob), STAT_MAX);
        assert_eq!(grief(PetLook::Girl), STAT_MAX / 2.0);
    }

    #[test]
    fn tama_loves_her_first_hat_and_only_that_one() {
        let cap = Gear::new(GearKind::Cap, 1);
        let crown = Gear::new(GearKind::Crown, 5);
        let mut tama = VirtualPet::new("Tama", PetLook::Bob);
        tama.happiness = 30.0;
        assert!(!hat_mood(&mut tama), "no hat, no change");

        tama.gear.hat = Some(cap);
        assert!(hat_mood(&mut tama));
        assert_eq!((tama.happiness, tama.beloved_hat), (STAT_MAX, Some(cap)));

        // Off, and she's crushed; back on, and she stays crushed.
        tama.gear.hat = None;
        assert!(hat_mood(&mut tama));
        assert_eq!(tama.happiness, 0.0);
        tama.gear.hat = Some(cap);
        assert!(!hat_mood(&mut tama));
        assert_eq!(tama.happiness, 0.0, "putting it back is no reset");

        // She cheers up the usual ways once it's back...
        tama.happiness = 40.0;
        assert!(!hat_mood(&mut tama));
        // ...but a different hat won't do.
        tama.gear.hat = Some(crown);
        assert!(hat_mood(&mut tama));
        assert_eq!((tama.happiness, tama.beloved_hat), (0.0, Some(cap)));

        // Nobody else minds.
        let mut pochi = VirtualPet::new("Pochi", PetLook::Girl);
        pochi.gear.hat = Some(cap);
        assert!(!hat_mood(&mut pochi));
        assert_eq!(pochi.beloved_hat, None);
    }
}
