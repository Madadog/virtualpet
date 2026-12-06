//! Pets' own ways, and what they leave behind.
//!
//! - Pochi (the girl in the yellow jumper) is tidy: she carries empty plates
//!   to a pile, which the trash can takes away in one click.
//! - Mochi (scruffy hair, a glare and a grin) throws empty plates: she picks
//!   one up, holds it a moment (you can snatch it off her then), raises it
//!   over her head and hurls it. They shatter into shards that each need
//!   picking up. While she's dragging remains about (see [`crate::haul`]) she
//!   leaves plates alone. While nobody's watching
//!   her room she also pockets any coins lying nearby, and only lets go of
//!   them when she dies.
//! - A pet that dies leaves its remains behind, grey and lying down, and is
//!   back home a moment later (see [`crate::tower::Respawn`]).

use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;

use bevy::asset::AssetId;
use bevy::prelude::*;
use bevy::sprite::Anchor;

use crate::behavior::{PetActivity, Plate};
use crate::depth::{ShadowCaster, YSort};
use crate::gold::{CoinArt, CoinRng, Coin, CoinState, burst, spawn_coin};
use crate::room::{Room, RoomId, Rooms};
use crate::rts::{NavigationDestination, RtsController, SelectionIndicator, deselect};
use crate::tower::{RESPAWN_TIME, Respawn, Tower, floor_of};
use crate::travel::Travel;
use crate::virtualpet::{PetLook, VirtualPet};
use crate::{BaseTint, Carriable, CarriableKind, CarriedByCursor, is_walkable, nearest_walkable};

/// How close a pet gets to pick something up.
const REACH: f32 = 10.0;
/// A plate in a pet's hands, above its feet.
const HAND: Vec3 = Vec3::new(0.0, 14.0, crate::depth::OVER * 0.8);
/// How far a pile's plates sit above each other, and how many show.
const PILE_STEP: f32 = 2.0;
const PILE_SHOWN: u32 = 10;
/// How long Mochi holds a plate before she throws it, and how high she
/// lifts it by then (from her hands, over her head).
const HOLD_TIME: f32 = 2.2;
const HOLD_LIFT: f32 = 34.0;
/// A thrown plate's flight time, and how high it arcs.
const THROW_TIME: f32 = 0.55;
const THROW_ARC: f32 = 28.0;
/// How far away a coin can be for Mochi to go and get it.
const HOARD_RANGE: f32 = 160.0;
/// Coins spilled at once when a hoard drops, at most.
const SPILL_COINS: u32 = 12;

pub struct HabitsPlugin;

impl Plugin for HabitsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                // Chores come before the treadmill: Pochi tidies up first.
                plate_chores.after(crate::behavior::seek_food).before(crate::behavior::seek_treadmill),
                hoard_coins.after(crate::behavior::seek_treadmill).before(crate::sprite_movement),
            ),
        )
        .add_systems(Update, (hold_plates, fly_thrown, fly_flung, stack_piles, grey_remains, starve));
    }
}

/// Who does what, by look.
fn tidies(look: PetLook) -> bool {
    look == PetLook::Girl
}
fn smashes(look: PetLook) -> bool {
    look == PetLook::Scruffy
}
fn hoards(look: PetLook) -> bool {
    look == PetLook::Scruffy
}

/// A stack of empty plates.
#[derive(Component, Clone, Copy, Debug)]
pub struct PlatePile {
    pub count: u32,
}

/// A piece of a smashed plate.
#[derive(Component, Clone, Copy, Debug)]
pub struct Shard(pub u32);

/// What's left of a pet that died: whose, and an id of their own, so pets
/// remember which remains they've seen (see [`crate::moods`]).
#[derive(Component, Clone, Copy, Debug)]
pub struct Remains {
    pub look: PetLook,
    pub id: u32,
}

/// A fresh id for new remains.
pub fn new_remains_id() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() ^ d.as_secs() as u32);
    // Never 0, which old saves' remains have.
    (now.wrapping_add(NEXT.fetch_add(7919, Ordering::Relaxed))).max(1)
}

/// Remains already drawn in grey.
#[derive(Component)]
struct Greyed;

/// A plate in a pet's hands or in the air. It's saved lying at `rest`.
#[derive(Component, Clone, Copy, Debug)]
pub struct Handled {
    pub rest: Vec2,
}

/// A pet seeing to an empty plate: walking to it, or (Pochi) carrying it
/// to the pile.
#[derive(Component)]
struct Chore {
    plate: Entity,
    carrying: bool,
}

/// Let go of faster than this (px/s), remains fly on.
pub const FLING_SPEED: f32 = 140.0;
/// Pull down on flung remains (px/s²), and what's left of their speed after a
/// bounce off the floor or a wall.
const FLING_GRAVITY: f32 = 420.0;
const FLOOR_BOUNCE: f32 = 0.45;
const WALL_BOUNCE: f32 = 0.6;
/// Sliding along the floor slows them this much per second.
const FLOOR_DRAG: f32 = 5.0;
/// The most a fling carries over, px/s.
const FLING_MAX: f32 = 600.0;

/// Remains let go of at speed: flying over the floor at `ground`, `height`
/// above it, bouncing off the floor and walls until they settle.
#[derive(Component, Clone, Copy, Debug)]
pub struct Flung {
    pub ground: Vec2,
    vel: Vec2,
    height: f32,
    vz: f32,
}

impl Flung {
    /// Off from `at` at `vel`, tossed up a little with the speed of it.
    pub fn new(at: Vec2, vel: Vec2) -> Self {
        let vel = vel.clamp_length_max(FLING_MAX);
        Self { ground: at, vel, height: 2.0, vz: 40.0 + vel.length() * 0.25 }
    }
}

/// A plate flying through the air, to break where it lands.
#[derive(Component)]
struct Thrown {
    from: Vec2,
    to: Vec2,
    t: f32,
}

/// A plate in Mochi's hands, `t` seconds since she picked it up. It stays an
/// item like any other meanwhile, so it can be taken off her.
#[derive(Component)]
struct HeldBy {
    pet: Entity,
    t: f32,
}

/// Mochi on her way to a coin.
#[derive(Component)]
struct Fetching(Entity);

/// The pile's plates: the bottom one is the pile itself. Like a plate, it
/// stands on its bottom edge.
fn pile_sprite(assets: &AssetServer) -> (Sprite, Anchor) {
    (Sprite::from_image(assets.load("obj/plate.png")), Anchor::BOTTOM_CENTER)
}

/// Spawns a pile of `count` empty plates.
pub fn spawn_pile(commands: &mut Commands, room: Entity, assets: &AssetServer, id: RoomId, at: Vec2, count: u32) {
    commands.spawn((
        pile_sprite(assets),
        Transform::from_xyz(at.x, at.y, 0.5),
        YSort::default(),
        ShadowCaster { width: 18 },
        Carriable { weight: 2 },
        Pickable::default(),
        CarriableKind::PlatePile,
        PlatePile { count: count.max(1) },
        id,
        ChildOf(room),
    ));
}

/// Spawns one of the shards of a smashed plate.
pub fn spawn_shard(commands: &mut Commands, room: Entity, assets: &AssetServer, id: RoomId, at: Vec2, which: u32) {
    let which = which % 3;
    commands.spawn((
        Sprite::from_image(assets.load(format!("obj/plate_shard_{which}.png"))),
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(at.x, at.y, 0.3),
        YSort::default(),
        Carriable { weight: 1 },
        Pickable::default(),
        CarriableKind::Shard,
        Shard(which),
        id,
        ChildOf(room),
    ));
}

/// Spawns a pet's remains: its sprite lying on its side (the dog on its
/// back), turned grey once the art is in (see [`grey_remains`]).
pub fn spawn_remains(
    commands: &mut Commands,
    room: Entity,
    assets: &AssetServer,
    room_id: RoomId,
    at: Vec2,
    look: PetLook,
    id: u32,
) {
    let image = assets.load(format!("obj/{}_idle1.png", look.sprite_prefix()));
    let dog = look == PetLook::Retriever;
    let (anchor, turn) = if dog {
        (Vec2::new(0.0, -0.5), Quat::IDENTITY)
    } else {
        // Turned a quarter, the sprite's left side is underneath: the point
        // a little in from it rests on the floor, under the body.
        (Vec2::new(-0.3, 0.0), Quat::from_rotation_z(FRAC_PI_2))
    };
    commands.spawn((
        Sprite { image, flip_y: dog, ..default() },
        Anchor(anchor),
        Transform::from_xyz(at.x, at.y, 0.6).with_rotation(turn),
        YSort::default(),
        ShadowCaster { width: 30 },
        Carriable { weight: 3 },
        Pickable::default(),
        CarriableKind::Remains,
        Remains { look, id },
        room_id,
        ChildOf(room),
    ));
}

/// Coins worth `value` spilling from a spot, as loose coins on the floor.
pub fn spill_hoard(
    commands: &mut Commands,
    art: &CoinArt,
    rng: &mut CoinRng,
    room: Entity,
    id: RoomId,
    at: Vec2,
    value: f32,
) {
    if value <= 0.0 {
        return;
    }
    let n = (value / crate::gold::COIN_VALUE).ceil().clamp(1.0, SPILL_COINS as f32) as u32;
    for _ in 0..n {
        let coin = Coin {
            value: value / n as f32,
            ground: at,
            height: 10.0,
            vel: Vec2::new(rng.range(-60.0, 60.0), rng.range(-30.0, 30.0)),
            vz: rng.range(60.0, 110.0),
            state: CoinState::Loose,
        };
        spawn_coin(commands, art, room, id, coin);
    }
}

type FreePlates<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Transform, &'static RoomId, &'static Plate),
    (Without<CarriedByCursor>, Without<VirtualPet>, Without<Thrown>, Without<Handled>),
>;
type Piles<'w, 's> =
    Query<'w, 's, (Entity, &'static Transform, &'static RoomId, &'static mut PlatePile), (Without<CarriedByCursor>, Without<VirtualPet>)>;

/// The pile in `room` nearest `pos`, and where it is.
fn nearest_pile(piles: &Piles, room: RoomId, pos: Vec2) -> Option<(Entity, Vec2)> {
    piles
        .iter()
        .filter(|(_, _, r, _)| **r == room)
        .map(|(e, t, _, _)| (e, t.translation.truncate()))
        .min_by(|a, b| a.1.distance_squared(pos).total_cmp(&b.1.distance_squared(pos)))
}

/// Pochi and Mochi seeing to empty plates in their room, whenever they've
/// nothing better to do.
fn plate_chores(
    mut commands: Commands,
    assets: Res<AssetServer>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    mut pets: Query<
        (Entity, &Transform, &RoomId, &VirtualPet, &PetActivity, &mut NavigationDestination, Option<&mut Chore>),
        (Without<Travel>, Without<Plate>, Without<PlatePile>, Without<crate::haul::Dragging>, Without<crate::haul::GoingFor>),
    >,
    plates: FreePlates,
    mut piles: Piles,
) {
    let claimed: HashSet<Entity> = pets.iter().filter_map(|p| p.6.map(|c| c.plate)).collect();
    for (pet_e, tf, &room, pet, activity, mut nav, chore) in &mut pets {
        if floor_of(room).is_some() || !(tidies(pet.look) || smashes(pet.look)) {
            continue;
        }
        let pos = tf.translation.truncate();
        let room_e = rooms.by_id.get(&room).copied();
        let map = room_e.and_then(|e| room_q.get(e).ok()).and_then(|r| images.get(&r.collision));
        let Some(mut chore) = chore else {
            // Free: the nearest empty plate in the room nobody's seeing to.
            // Pochi gets off the treadmill for it.
            let free = *activity == PetActivity::Idle || (tidies(pet.look) && *activity == PetActivity::Running);
            if nav.0.is_some() || !free {
                continue;
            }
            let target = plates
                .iter()
                .filter(|(e, _, r, p)| **r == room && p.food <= 0.0 && !claimed.contains(e))
                .map(|(e, t, _, _)| (e, t.translation.truncate()))
                .min_by(|a, b| a.1.distance_squared(pos).total_cmp(&b.1.distance_squared(pos)));
            if let Some((plate, at)) = target {
                commands.entity(pet_e).insert(Chore { plate, carrying: false });
                nav.0 = Some(at);
            }
            continue;
        };
        if nav.0.is_some() {
            continue;
        }
        if chore.carrying && smashes(pet.look) {
            // In Mochi's hands: see `hold_plates`.
            continue;
        }
        if chore.carrying {
            // Arrived at the pile (or gave up on the way): put it on, or down.
            match nearest_pile(&piles, room, pos).filter(|(_, at)| at.distance(pos) <= REACH * 2.0) {
                Some((pile, _)) => {
                    if let Ok((_, _, _, mut p)) = piles.get_mut(pile) {
                        p.count += 1;
                    }
                    commands.entity(chore.plate).despawn();
                }
                None => {
                    if let Some(room_e) = room_e {
                        let at = map.and_then(|m| nearest_walkable(pos, m)).unwrap_or(pos);
                        commands.entity(chore.plate).remove::<Handled>().insert((
                            ChildOf(room_e),
                            room,
                            Transform::from_translation(at.extend(0.5)),
                            Pickable::default(),
                        ));
                    }
                }
            }
            commands.entity(pet_e).remove::<Chore>();
            continue;
        }
        let Ok((_, plate_tf, &plate_room, plate)) = plates.get(chore.plate) else {
            commands.entity(pet_e).remove::<Chore>();
            continue;
        };
        let at = plate_tf.translation.truncate();
        if plate_room != room || plate.food > 0.0 || at.distance(pos) > REACH {
            // Gone, refilled, or out of reach.
            commands.entity(pet_e).remove::<Chore>();
            continue;
        }
        if smashes(pet.look) {
            // Up into her hands, for a moment (see `hold_plates`).
            info!("{} holds up a plate", pet.name);
            commands.entity(chore.plate).insert((HeldBy { pet: pet_e, t: 0.0 }, Handled { rest: at }));
            chore.carrying = true;
            continue;
        }
        // Pochi: onto the pile, or the start of one right here.
        match nearest_pile(&piles, room, pos) {
            Some((_, pile_at)) => {
                commands.entity(chore.plate).insert((
                    ChildOf(pet_e),
                    Transform::from_translation(HAND),
                    Pickable::IGNORE,
                    Handled { rest: at },
                ));
                chore.carrying = true;
                // Stand beside the pile, not on it.
                let side = if pos.x < pile_at.x { -8.0 } else { 8.0 };
                let beside = pile_at + Vec2::new(side, -2.0);
                nav.0 = Some(map.and_then(|m| nearest_walkable(beside, m)).unwrap_or(beside));
            }
            None => {
                if let Some(room_e) = room_e {
                    commands.entity(chore.plate).despawn();
                    spawn_pile(&mut commands, room_e, &assets, room, at, 1);
                }
                commands.entity(pet_e).remove::<Chore>();
            }
        }
    }
}

/// Where a plate thrown from `pos` lands: somewhere on the floor nearby.
fn throw_target(pos: Vec2, map: Option<&Image>, rng: &mut CoinRng) -> Vec2 {
    let Some(m) = map else {
        return pos;
    };
    for _ in 0..24 {
        let angle = rng.range(0.0, std::f32::consts::TAU);
        let p = (pos + Vec2::from_angle(angle) * rng.range(30.0, 70.0)).round();
        if is_walkable(p, m) {
            return p;
        }
    }
    pos
}

/// How high over Mochi's feet a plate she's held for `t` seconds is, and how
/// far to the side it shakes: in her hands at first, then up over her head,
/// shaking as she winds up.
fn hold_pose(t: f32) -> Vec2 {
    let f = (t / HOLD_TIME).clamp(0.0, 1.0);
    let up = ((f - 0.45) / 0.45).clamp(0.0, 1.0);
    let up = up * up * (3.0 - 2.0 * up);
    let shake = if f > 0.75 { (t * 45.0).sin().signum() } else { 0.0 };
    Vec2::new(shake, HAND.y + HOLD_LIFT * up)
}

/// Mochi holding a plate: it stays in her hands while she winds up, then
/// she throws it. Taken off her first (picked up, or thrown away), it's
/// just a plate again, and she gives up on it.
fn hold_plates(
    mut commands: Commands,
    time: Res<Time>,
    mut rng: ResMut<CoinRng>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    mut plates: Query<(Entity, &mut HeldBy, &mut Transform, &mut YSort, &RoomId, Has<CarriedByCursor>), Without<VirtualPet>>,
    pets: Query<(&Transform, &RoomId), With<VirtualPet>>,
) {
    let dt = time.delta_secs();
    for (plate, mut held, mut tf, mut sort, &room, carried) in &mut plates {
        let pet = pets.get(held.pet).ok().filter(|(_, r)| **r == room && !carried);
        let Some((pet_tf, _)) = pet else {
            // Snatched, thrown away, or she's gone: it's left where it is.
            commands.entity(plate).try_remove::<(HeldBy, Handled)>();
            commands.entity(held.pet).try_remove::<Chore>();
            *sort = YSort::default();
            continue;
        };
        held.t += dt;
        let feet = pet_tf.translation.truncate();
        let pose = hold_pose(held.t);
        let at = feet + pose;
        tf.translation.x = at.x;
        tf.translation.y = at.y;
        // Drawn over her, as if it stood where she does.
        sort.bias = crate::depth::sort_z(feet.y) - crate::depth::sort_z(at.y) + crate::depth::OVER * 2.0;
        if held.t < HOLD_TIME {
            continue;
        }
        // Up, and away: it lands somewhere on the floor nearby.
        info!("Mochi throws a plate");
        let map = rooms.by_id.get(&room).and_then(|e| room_q.get(*e).ok()).and_then(|r| images.get(&r.collision));
        let to = throw_target(feet, map, &mut rng);
        commands
            .entity(plate)
            .remove::<(Carriable, HeldBy)>()
            .insert((Thrown { from: at, to, t: 0.0 }, Handled { rest: to }, Pickable::IGNORE));
        *sort = YSort::default();
        commands.entity(held.pet).try_remove::<Chore>();
    }
}

/// Flies thrown plates along their arc, spinning; where one lands it
/// shatters.
fn fly_thrown(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut rng: ResMut<CoinRng>,
    mut thrown: Query<(Entity, &mut Thrown, &mut Transform, &RoomId, &ChildOf)>,
) {
    for (e, mut throw, mut tf, &room, parent) in &mut thrown {
        throw.t = (throw.t + time.delta_secs() / THROW_TIME).min(1.0);
        let t = throw.t;
        let at = throw.from.lerp(throw.to, t) + Vec2::Y * THROW_ARC * 4.0 * t * (1.0 - t);
        tf.translation = at.extend(5.0);
        tf.rotation = Quat::from_rotation_z(-t * 9.0);
        if t < 1.0 {
            continue;
        }
        commands.entity(e).despawn();
        for i in 0..3 {
            let off = Vec2::new(rng.range(-9.0, 9.0), rng.range(-5.0, 5.0)).round();
            spawn_shard(&mut commands, parent.parent(), &assets, room, throw.to + off, i);
        }
        commands.spawn((AudioPlayer::new(assets.load("sfx/crush.ogg")), PlaybackSettings::DESPAWN));
    }
}

/// Flies flung remains over the floor: they bounce off it, and off the
/// walls, slide to a stop, and lie where they end up.
fn fly_flung(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    mut flung: Query<(Entity, &mut Flung, &mut Transform, &RoomId, Option<&Children>), Without<CarriedByCursor>>,
    mut shadows: Query<&mut Transform, (With<crate::depth::Shadow>, Without<Flung>)>,
) {
    let dt = time.delta_secs().min(0.05);
    for (e, mut f, mut tf, room, children) in &mut flung {
        let map = rooms.by_id.get(room).and_then(|r| room_q.get(*r).ok()).and_then(|r| images.get(&r.collision));
        f.vz -= FLING_GRAVITY * dt;
        f.height += f.vz * dt;
        let mut thud = false;
        if f.height <= 0.0 {
            f.height = 0.0;
            if f.vz < -60.0 {
                f.vz = -f.vz * FLOOR_BOUNCE;
                f.vel *= 0.8;
                thud = true;
            } else {
                f.vz = 0.0;
            }
        }
        if f.height == 0.0 && f.vz == 0.0 {
            f.vel *= (1.0 - FLOOR_DRAG * dt).max(0.0);
        }
        // Off the walls: whichever way is blocked turns back.
        let step = f.vel * dt;
        if let Some(m) = map {
            if !is_walkable(f.ground + Vec2::new(step.x, 0.0), m) {
                f.vel.x = -f.vel.x * WALL_BOUNCE;
                thud = true;
            }
            if !is_walkable(f.ground + Vec2::new(0.0, step.y), m) {
                f.vel.y = -f.vel.y * WALL_BOUNCE;
                thud = true;
            }
            let next = f.ground + f.vel * dt;
            if is_walkable(next, m) {
                f.ground = next;
            }
        } else {
            f.ground += step;
        }
        if thud && f.vel.length() + f.vz.abs() > 80.0 {
            commands.spawn((
                AudioPlayer::new(assets.load("sfx/thwack.ogg")),
                PlaybackSettings::DESPAWN.with_volume(bevy::audio::Volume::Linear(0.25)),
            ));
        }
        tf.translation.x = f.ground.x;
        tf.translation.y = f.ground.y + f.height;
        // The shadow stays on the floor below.
        let below = tf.rotation.inverse() * Vec3::new(0.0, -f.height, 0.0);
        for child in children.into_iter().flatten() {
            if let Ok(mut s) = shadows.get_mut(*child) {
                s.translation.x = below.x;
                s.translation.y = below.y;
            }
        }
        if f.height == 0.0 && f.vz == 0.0 && f.vel.length() < 4.0 {
            commands.entity(e).remove::<Flung>();
        }
    }
}

/// Draws each pile's plates above its bottom one.
fn stack_piles(
    mut commands: Commands,
    assets: Res<AssetServer>,
    piles: Query<(Entity, &PlatePile, Option<&Children>), Changed<PlatePile>>,
    layers: Query<(), With<PileLayer>>,
) {
    for (e, pile, children) in &piles {
        for child in children.into_iter().flatten() {
            if layers.contains(*child) {
                commands.entity(*child).despawn();
            }
        }
        for i in 1..pile.count.min(PILE_SHOWN) {
            commands.spawn((
                pile_sprite(&assets),
                Transform::from_xyz(0.0, i as f32 * PILE_STEP, i as f32 * crate::depth::OVER * 0.1),
                // Picking the upper plates picks up the pile.
                Pickable::default(),
                PileLayer,
                crate::outline::OutlineWithParent,
                ChildOf(e),
            ));
        }
    }
}

/// One of the plates drawn above a pile's bottom one.
#[derive(Component)]
struct PileLayer;

/// Swaps each pet's remains to a grey copy of its art, once that's loaded.
fn grey_remains(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut done: Local<HashMap<AssetId<Image>, Handle<Image>>>,
    mut remains: Query<(Entity, &mut Sprite), (With<Remains>, Without<Greyed>)>,
) {
    for (e, mut sprite) in &mut remains {
        let source = sprite.image.id();
        if let Some(grey) = done.get(&source) {
            sprite.image = grey.clone();
            commands.entity(e).insert(Greyed);
            continue;
        }
        let Some(image) = images.get(&sprite.image) else {
            continue;
        };
        let mut grey = image.clone();
        let size = grey.size();
        for y in 0..size.y {
            for x in 0..size.x {
                let Ok(c) = grey.get_color_at(x, y) else {
                    continue;
                };
                let c = c.to_srgba();
                let l = 0.3 * c.red + 0.59 * c.green + 0.11 * c.blue;
                let v = 0.25 + l * 0.6;
                let _ = grey.set_color_at(x, y, Color::srgba(v, v, v * 1.02, c.alpha));
            }
        }
        let handle = images.add(grey);
        done.insert(source, handle.clone());
        sprite.image = handle;
        commands.entity(e).insert(Greyed);
    }
}

/// While nobody's looking at her room, Mochi goes for coins lying nearby
/// and keeps them.
fn hoard_coins(
    mut commands: Commands,
    rooms: Res<Rooms>,
    mut pets: Query<
        (Entity, &Transform, &RoomId, &mut VirtualPet, &PetActivity, &mut NavigationDestination, Option<&Fetching>),
        (Without<Travel>, Without<Chore>, Without<crate::haul::GoingFor>),
    >,
    coins: Query<(Entity, &Coin, &RoomId)>,
) {
    for (pet_e, tf, &room, mut pet, activity, mut nav, fetching) in &mut pets {
        if !hoards(pet.look) || floor_of(room).is_some() {
            continue;
        }
        let pos = tf.translation.truncate();
        let watched = room == rooms.current;
        if let Some(&Fetching(coin)) = fetching {
            let here = coins.get(coin).ok().filter(|(_, c, r)| **r == room && c.state == CoinState::Loose);
            match here {
                Some((_, c, _)) if c.ground.distance(pos) <= REACH => {
                    pet.hoard += c.value;
                    commands.entity(coin).despawn();
                    commands.entity(pet_e).remove::<Fetching>();
                }
                // Still on her way (unless someone's started watching).
                Some(_) if nav.0.is_some() && !watched => {}
                _ => {
                    commands.entity(pet_e).remove::<Fetching>();
                }
            }
            continue;
        }
        if watched || nav.0.is_some() || *activity != PetActivity::Idle {
            continue;
        }
        let target = coins
            .iter()
            .filter(|(_, c, r)| **r == room && c.state == CoinState::Loose && c.height <= 0.0 && c.vel == Vec2::ZERO)
            .map(|(e, c, _)| (e, c.ground))
            .filter(|(_, at)| at.distance(pos) <= HOARD_RANGE)
            .min_by(|a, b| a.1.distance_squared(pos).total_cmp(&b.1.distance_squared(pos)));
        if let Some((coin, at)) = target {
            commands.entity(pet_e).insert(Fetching(coin));
            nav.0 = Some(at);
        }
    }
}

/// A pet that has starved to death outside the tower: its remains stay,
/// any coins it had spill, and it's back home in a moment.
fn starve(
    mut commands: Commands,
    assets: Res<AssetServer>,
    coin_art: Res<CoinArt>,
    mut rng: ResMut<CoinRng>,
    tower: Option<ResMut<Tower>>,
    pets: Query<(Entity, &Transform, &GlobalTransform, &RoomId, &ChildOf, &VirtualPet, &BaseTint)>,
    mut controller: ResMut<RtsController>,
    children: Query<&Children>,
    indicators: Query<(), With<SelectionIndicator>>,
) {
    let Some(mut tower) = tower else {
        return;
    };
    for (e, tf, global, &room, parent, pet, tint) in &pets {
        if pet.health > 0.0 || floor_of(room).is_some() {
            continue;
        }
        info!("{} starved", pet.name);
        let at = tf.translation.truncate();
        spawn_remains(&mut commands, parent.parent(), &assets, room, at, pet.look, new_remains_id());
        spill_hoard(&mut commands, &coin_art, &mut rng, parent.parent(), room, at, pet.hoard);
        burst(&mut commands, &coin_art, global.translation().truncate() + Vec2::new(0.0, 12.0), 0.8);
        tower.respawns.push(Respawn { left: RESPAWN_TIME, pet: pet.clone(), tint: tint.0 });
        if controller.selected_entity == Some(e) {
            deselect(&mut commands, &mut controller, &children, &indicators);
        }
        commands.entity(e).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn habits_go_by_look() {
        assert!(tidies(PetLook::Girl) && !smashes(PetLook::Girl));
        assert!(smashes(PetLook::Scruffy) && hoards(PetLook::Scruffy));
        assert!(!tidies(PetLook::Retriever) && !hoards(PetLook::Bob));
    }
}
