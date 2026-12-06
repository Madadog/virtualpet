//! The tower: a hundred floors of enemies stacked over the West Hall.
//!
//! The West Hall ([`ROOM_HALL2`]) opens with the hallway, and with it the
//! tower's first floor. Select a pet and click the tower's door to send it in;
//! the door then stays locked behind it until it comes out (only one pet at a
//! time, and no leaving early).
//!
//! - Each floor is a room of its own, stacked above the last. Enemies are only
//!   ever on the **frontier**, the highest open floor, and are spawned when it
//!   opens, so 99 floors of enemies never idle in the background.
//! - The pet fights on its own: it walks up to the nearest enemy and hits it,
//!   each hit costing energy (with none left it hits half as hard, see
//!   [`crate::virtualpet`]). A hungry pet eats from a plate on its floor, if
//!   the player put one there.
//! - Clearing the frontier opens the floor above; the pet climbs to it,
//!   catching its breath on the way. Clearing the hundredth floor sends it
//!   home in triumph.
//! - Kills give XP, scaled by the floor ([`VirtualPet::gain_xp`]). Levels and
//!   XP are the pet's to keep.
//! - A pet that falls is carried out: the tower resets (every floor above the
//!   first locks again and loses its enemies) and the pet wakes up in the
//!   start room a few seconds later.
//!
//! Enemy kinds come in one by one ([`EnemyKind::introduced`]) and the weakest
//! stop turning up higher up ([`EnemyKind::retired`]); see [`roster`].

use crate::depth::{OVER, ShadowCaster, YSort};
use crate::fx::{self, FxArt};
use std::collections::HashSet;
use std::sync::LazyLock;

use bevy::audio::Volume;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::sprite::Anchor;

use crate::behavior::Plate;
use crate::equip::Wielding;
use crate::gear::{MeleeStyle, Perk, ShotStyle, loot};
use crate::inventory::{Inventory, Item};
use crate::gold::{CoinArt, burst};
use crate::room::{
    CameraController, Door, DoorLink, Room, RoomArt, RoomDef, RoomId, Rooms, Wall, WorldDefs, focus_room,
};
use crate::roomgen::{BACK_DOOR_SIZE, RoomShape, RoomStyle, WallPattern};
use crate::rts::{NavigationDestination, RtsController, SelectionIndicator, deselect};
use crate::save::PendingLoad;
use crate::unlock::{DoorNotes, ScriptedDoor, UnlockedRooms};
use crate::virtualpet::VirtualPet;
use crate::{BaseTint, ROOM_HOME, is_walkable, spawn_character};

/// The West Hall, between the hallway and the trash room.
pub const ROOM_HALL2: RoomId = RoomId(9);
/// How many floors the tower has, and the room id of the first.
pub const FLOORS: u32 = 100;
const FIRST_FLOOR_ID: u32 = 100;

/// The room of floor `n` (1-based).
pub fn floor_room(n: u32) -> RoomId {
    RoomId(FIRST_FLOOR_ID + n - 1)
}

/// Which floor room `id` is, if it's in the tower.
pub fn floor_of(id: RoomId) -> Option<u32> {
    (FIRST_FLOOR_ID..FIRST_FLOOR_ID + FLOORS).contains(&id.0).then(|| id.0 - FIRST_FLOOR_ID + 1)
}

// --- Geometry ------------------------------------------------------------

/// The tower art (`obj/tower.png`): `2 * TOWER_R` wide, from the top of the
/// West Hall's back wall down to where its base curves out onto the floor.
const TOWER_R: i32 = 42;
const TOWER_BULGE: i32 = 14;
const TOWER_SIZE: UVec2 = UVec2::new(84, 125);
/// The arched door at the foot of the tower (`obj/tower_door.png`).
const TOWER_DOOR_SIZE: UVec2 = UVec2::new(22, 36);
const TOWER_Z: f32 = 0.1;

pub fn hall2_shape() -> RoomShape {
    RoomShape::new(
        200,
        110,
        32,
        RoomStyle {
            wall: [214, 208, 196],
            floor: [170, 160, 146],
            line: [150, 144, 134],
            pattern: WallPattern::Bricks { w: 16, h: 8 },
            wainscot: false,
        },
    )
}

/// Image column of the tower's middle, in the West Hall's art.
fn tower_mid_x() -> i32 {
    (hall2_shape().size().x / 2) as i32
}

/// Room-local centre of the tower door, standing on the lowest point of the
/// tower's curved base.
pub fn tower_door_anchor() -> Vec2 {
    let shape = hall2_shape();
    let left = tower_mid_x() - TOWER_DOOR_SIZE.x as i32 / 2;
    let top = shape.wall_height as i32 + TOWER_BULGE - TOWER_DOOR_SIZE.y as i32;
    shape.sprite_center(left, top, TOWER_DOOR_SIZE)
}

/// Every floor has the same shape; the walls get darker and stranger every
/// twenty floors.
pub fn floor_shape(n: u32) -> RoomShape {
    const TIERS: [([u8; 3], [u8; 3]); 5] = [
        ([150, 150, 158], [122, 118, 112]), // grey stone
        ([128, 138, 156], [100, 104, 114]), // cold blue
        ([124, 138, 116], [96, 104, 90]),   // moss
        ([150, 116, 102], [110, 90, 80]),   // rust
        ([96, 86, 112], [70, 64, 80]),      // dusk
    ];
    let (wall, floor) = TIERS[((n.max(1) - 1) / 20).min(4) as usize];
    RoomShape::new(
        180,
        90,
        48,
        RoomStyle {
            wall,
            floor,
            line: wall.map(|v| (v as f32 * 0.7) as u8),
            pattern: WallPattern::Bricks { w: 12, h: 6 },
            wainscot: false,
        },
    )
}

/// Where a pet steps in on a floor: just inside its doorway from below.
fn entry_spot() -> Vec2 {
    floor_shape(1).front_door(0.0) + Vec2::new(0.0, 10.0)
}

/// Where a pet heads to climb: the foot of the door up.
fn stairs_spot() -> Vec2 {
    let door = floor_shape(1).back_door(0.0);
    Vec2::new(door.x, door.y - BACK_DOOR_SIZE.y as f32 / 2.0 - 4.0)
}

/// Where fallen (and triumphant) pets come back, in the start room.
const HOME_SPOT: Vec2 = Vec2::new(0.0, -55.0);

// --- Authoring -------------------------------------------------------------

static FLOOR_NAMES: LazyLock<Vec<String>> =
    LazyLock::new(|| (1..=FLOORS).map(|n| format!("Tower · Floor {n}")).collect());
static FLOOR_DESCRIPTIONS: LazyLock<Vec<String>> = LazyLock::new(|| {
    (1..=FLOORS)
        .map(|n| {
            let kinds: Vec<&str> = EnemyKind::ALL.iter().filter(|k| k.appears_on(n)).map(|k| k.plural()).collect();
            let lurk = match kinds.as_slice() {
                [] => String::new(),
                [one] => one.to_string(),
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            };
            let lurk = lurk[..1].to_uppercase() + &lurk[1..];
            if n == FLOORS {
                format!("The top of the tower. {lurk} guard it.")
            } else {
                format!("{lurk} lurk here.")
            }
        })
        .collect()
});

/// The West Hall and the tower's floors.
pub fn tower_rooms() -> Vec<RoomDef> {
    let mut defs = vec![RoomDef {
        id: ROOM_HALL2,
        name: "West Hall",
        description: "A stone hall, with a tower set into its wall.",
        price: 500,
        starts_unlocked: false,
        unlocked_with: None,
        earned: false,
        art: RoomArt::Generated(hall2_shape()),
        populate: None,
        decorate: Some(decorate_hall2),
    }];
    for n in 1..=FLOORS {
        let i = (n - 1) as usize;
        defs.push(RoomDef {
            id: floor_room(n),
            name: FLOOR_NAMES[i].as_str(),
            description: FLOOR_DESCRIPTIONS[i].as_str(),
            price: 0,
            starts_unlocked: false,
            // The first floor opens when a pet walks in; the rest are won.
            unlocked_with: None,
            earned: true,
            art: RoomArt::Generated(floor_shape(n)),
            populate: None,
            decorate: None,
        });
    }
    defs
}

/// The tower's door in the West Hall, and the stairs between floors.
pub fn tower_links() -> Vec<DoorLink> {
    let mut links = vec![DoorLink {
        a: ROOM_HALL2,
        a_anchor: tower_door_anchor(),
        a_wall: Wall::Back,
        b: floor_room(1),
        b_anchor: floor_shape(1).front_door(0.0),
        b_wall: Wall::Front,
    }];
    for n in 1..FLOORS {
        links.push(DoorLink {
            a: floor_room(n),
            a_anchor: floor_shape(n).back_door(0.0),
            a_wall: Wall::Back,
            b: floor_room(n + 1),
            b_anchor: floor_shape(n + 1).front_door(0.0),
            b_wall: Wall::Front,
        });
    }
    links
}

/// The tower itself, set into the middle of the West Hall's back wall.
fn decorate_hall2(commands: &mut Commands, assets: &AssetServer, room: Entity, _: RoomId) {
    let shape = hall2_shape();
    let pos = shape.sprite_center(tower_mid_x() - TOWER_R, 0, TOWER_SIZE);
    commands.spawn((
        Sprite::from_image(assets.load("obj/tower.png")),
        Transform::from_translation(pos.extend(TOWER_Z)),
        Pickable::IGNORE,
        ChildOf(room),
    ));
}

// --- Enemies ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EnemyKind {
    /// Small and slow; nibbles whatever's next to it.
    Maggot,
    /// A person-shaped shadow: average at everything.
    Shadow,
    /// Floats about out of reach and shoots.
    Orb,
    /// A big horned shadow: slow, but charges hard.
    Brute,
    /// Extremely tall and slow, and hits very hard.
    Walker,
}

/// An enemy kind's numbers on the first floor.
#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub hp: f32,
    pub damage: f32,
    /// Walking speed, px/s.
    pub speed: f32,
    /// How close (feet to feet) it must be to hit.
    pub reach: f32,
    /// Seconds between hits (or shots).
    pub cooldown: f32,
    pub xp: f32,
}

/// Enemy health and damage grow by these factors per floor.
const HP_GROWTH: f32 = 1.08;
const DAMAGE_GROWTH: f32 = 1.06;
const XP_GROWTH: f32 = 1.07;

/// Orbs keep between these distances from the pet.
const ORB_NEAR: f32 = 55.0;
const ORB_FAR: f32 = 90.0;
const ORB_LIFT: f32 = 16.0;
const SHOT_SPEED: f32 = 90.0;
const SHOT_LIFE: f32 = 3.0;
const SHOT_LIFT: f32 = 20.0;
/// A shot this close to the pet's feet hits it.
const SHOT_HIT: f32 = 9.0;
/// Brutes: charge from this far, after a wind-up, this fast, for this long.
const CHARGE_FROM: f32 = 110.0;
const CHARGE_WINDUP: f32 = 0.6;
const CHARGE_SPEED: f32 = 165.0;
const CHARGE_TIME: f32 = 0.8;
const CHARGE_DAMAGE: f32 = 25.0;
const CHARGE_COOLDOWN: f32 = 3.5;
const CHARGE_RECOVER: f32 = 1.0;
/// Enemies keep about this far apart.
const ENEMY_SPACING: f32 = 16.0;

impl EnemyKind {
    pub const ALL: [EnemyKind; 5] =
        [EnemyKind::Maggot, EnemyKind::Shadow, EnemyKind::Orb, EnemyKind::Brute, EnemyKind::Walker];

    pub fn stats(self) -> Stats {
        let s = |hp, damage, speed, reach, cooldown, xp| Stats { hp, damage, speed, reach, cooldown, xp };
        match self {
            EnemyKind::Maggot => s(12.0, 2.0, 12.0, 16.0, 1.2, 2.0),
            EnemyKind::Shadow => s(30.0, 5.0, 35.0, 16.0, 1.0, 5.0),
            EnemyKind::Orb => s(22.0, 4.0, 30.0, 0.0, 2.0, 7.0),
            EnemyKind::Brute => s(90.0, 14.0, 18.0, 24.0, 2.0, 18.0),
            EnemyKind::Walker => s(140.0, 22.0, 12.0, 26.0, 2.5, 25.0),
        }
    }

    /// The first floor it turns up on.
    pub fn introduced(self) -> u32 {
        match self {
            EnemyKind::Maggot => 1,
            EnemyKind::Shadow => 4,
            EnemyKind::Orb => 8,
            EnemyKind::Brute => 13,
            EnemyKind::Walker => 20,
        }
    }

    /// The first floor it no longer turns up on.
    pub fn retired(self) -> Option<u32> {
        match self {
            EnemyKind::Maggot => Some(25),
            EnemyKind::Shadow => Some(45),
            EnemyKind::Orb => Some(70),
            EnemyKind::Brute | EnemyKind::Walker => None,
        }
    }

    pub fn appears_on(self, floor: u32) -> bool {
        floor >= self.introduced() && self.retired().is_none_or(|r| floor < r)
    }

    /// How often it's picked, against the others on the floor.
    fn weight(self) -> f32 {
        match self {
            EnemyKind::Maggot => 4.0,
            EnemyKind::Shadow => 3.0,
            EnemyKind::Orb => 2.0,
            EnemyKind::Brute => 1.4,
            EnemyKind::Walker => 1.0,
        }
    }

    fn art(self) -> &'static str {
        match self {
            EnemyKind::Maggot => "maggot",
            EnemyKind::Shadow => "shadow",
            EnemyKind::Orb => "orb",
            EnemyKind::Brute => "brute",
            EnemyKind::Walker => "walker",
        }
    }

    fn plural(self) -> &'static str {
        match self {
            EnemyKind::Maggot => "maggots",
            EnemyKind::Shadow => "shadows",
            EnemyKind::Orb => "orbs",
            EnemyKind::Brute => "brutes",
            EnemyKind::Walker => "walkers",
        }
    }

    /// Size of its art (the person-shaped ones are traced from the pets).
    fn size(self) -> Vec2 {
        match self {
            EnemyKind::Maggot => Vec2::new(28.0, 10.0),
            EnemyKind::Shadow => Vec2::new(22.0, 50.0),
            EnemyKind::Orb => Vec2::new(24.0, 28.0),
            EnemyKind::Brute => Vec2::new(36.0, 67.0),
            EnemyKind::Walker => Vec2::new(18.0, 88.0),
        }
    }

    /// How high its top is off the floor, for its health bar.
    fn height(self) -> f32 {
        self.size().y + if self == EnemyKind::Orb { ORB_LIFT } else { 0.0 }
    }

    /// How close the pet must stand to hit it.
    fn pet_reach(self) -> f32 {
        PET_REACH + self.size().x / 2.0
    }

    /// The chance one drops a piece of gear.
    pub fn loot_chance(self) -> f32 {
        match self {
            EnemyKind::Maggot => 0.03,
            EnemyKind::Shadow => 0.06,
            EnemyKind::Orb => 0.07,
            EnemyKind::Brute => 0.15,
            EnemyKind::Walker => 0.2,
        }
    }
}

/// How many enemies floor `n` has.
pub fn floor_count(n: u32) -> usize {
    (3 + n / 4).min(12) as usize
}

/// The enemies of floor `n`, the same every time. A kind's first floor
/// always has at least one of it.
pub fn roster(n: u32) -> Vec<EnemyKind> {
    let kinds: Vec<EnemyKind> = EnemyKind::ALL.into_iter().filter(|k| k.appears_on(n)).collect();
    let total: f32 = kinds.iter().map(|k| k.weight()).sum();
    let mut rng = Rng::new(n as u64 * 7919 + 17);
    let mut out: Vec<EnemyKind> = (0..floor_count(n))
        .map(|_| {
            let mut pick = rng.unit() * total;
            for &k in &kinds {
                pick -= k.weight();
                if pick < 0.0 {
                    return k;
                }
            }
            *kinds.last().unwrap()
        })
        .collect();
    if let Some(new) = kinds.iter().find(|k| k.introduced() == n) {
        if !out.contains(new) {
            out[0] = *new;
        }
    }
    out
}

/// A tiny seeded generator, so a floor is the same every visit.
struct Rng(u64);

impl Default for Rng {
    fn default() -> Self {
        Self::new(0x5EED)
    }
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// What a brute is up to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Brain {
    Hunt,
    Windup(f32),
    Charge { dir: Vec2, left: f32, hit: bool },
    Recover(f32),
}

#[derive(Component, Debug)]
pub struct Enemy {
    pub kind: EnemyKind,
    pub hp: f32,
    pub max_hp: f32,
    damage: f32,
    xp: u32,
    cooldown: f32,
    /// Brutes: until the next charge.
    special: f32,
    brain: Brain,
    /// Orbs: which way round the pet they drift.
    drift: f32,
    moving: bool,
    /// Animation clock, and the hit blink.
    clock: f32,
    flash: f32,
    /// Dazed by a hammer: does nothing until this runs out.
    stun: f32,
    /// Knocked back: sliding this way (px/s), slowing down.
    knock: Vec2,
}

impl Enemy {
    pub fn new(kind: EnemyKind, floor: u32, seed: f32) -> Self {
        let s = kind.stats();
        let f = floor.saturating_sub(1) as i32;
        let hp = (s.hp * HP_GROWTH.powi(f)).round();
        Self {
            kind,
            hp,
            max_hp: hp,
            damage: s.damage * DAMAGE_GROWTH.powi(f),
            xp: (s.xp * XP_GROWTH.powi(f)).round().max(1.0) as u32,
            cooldown: s.cooldown * seed,
            special: CHARGE_COOLDOWN * seed,
            brain: Brain::Hunt,
            drift: if seed < 0.5 { -1.0 } else { 1.0 },
            moving: false,
            clock: seed * 3.0,
            flash: 0.0,
            stun: 0.0,
            knock: Vec2::ZERO,
        }
    }
}

/// A projectile from an orb, flying along the floor (drawn a little above it).
#[derive(Component)]
struct Shot {
    dir: Vec2,
    damage: f32,
    left: f32,
}

/// A pet's shot, flying along the floor (its sprite, a child, drawn at hand
/// height).
#[derive(Component)]
struct PetShot {
    dir: Vec2,
    speed: f32,
    damage: f32,
    left: f32,
    /// Enemies it can still go through.
    pierce: u32,
    blast: f32,
    /// Enemies it's been through already.
    hit: Vec<Entity>,
    style: ShotStyle,
}

/// On a floor's room once its enemies have been spawned.
#[derive(Component)]
pub struct FloorSpawned;

/// Health bar parts over an enemy; the fill is `width` wide when full.
#[derive(Component)]
struct HpBar;
#[derive(Component)]
struct HpFill(f32);

/// Floating text (level-ups, floor numbers) that drifts up and fades.
#[derive(Component)]
struct Popup(f32);
const POPUP_TIME: f32 = 1.6;

#[derive(Resource)]
struct EnemyArt {
    frames: Vec<(EnemyKind, [Handle<Image>; 2])>,
    shot: Handle<Image>,
    font: Handle<Font>,
}

impl EnemyArt {
    fn frame(&self, kind: EnemyKind, i: usize) -> Handle<Image> {
        self.frames.iter().find(|(k, _)| *k == kind).map(|(_, f)| f[i % 2].clone()).unwrap_or_default()
    }
}

// --- The pet's side --------------------------------------------------------

/// How high above the floor a pet's shots fly.
const PET_SHOT_LIFT: f32 = 16.0;
/// A hammer's slam: everything this close to where it lands is hit, knocked
/// back and dazed.
const SLAM_RADIUS: f32 = 22.0;
const SLAM_KNOCK: f32 = 90.0;
const SLAM_STUN: f32 = 0.6;
/// How far past its reach a spear runs through enemies, and how wide.
const PIERCE_LENGTH: f32 = 20.0;
const PIERCE_WIDTH: f32 = 9.0;
/// A rocket's blast pushes enemies away this hard.
const BLAST_KNOCK: f32 = 70.0;

/// Feet-to-feet distance from which the pet can hit.
const PET_REACH: f32 = 6.0;
const ATTACK_COOLDOWN: f32 = 0.8;
/// Energy each hit costs.
pub const ATTACK_ENERGY: f32 = 1.5;
/// A hungry pet (less energy than this) goes to eat if there's food.
const HUNGRY: f32 = 35.0;
/// Within this of a plate a pet is eating (see `behavior::EAT_RANGE`).
const AT_PLATE: f32 = 14.0;
/// Share of max health a pet gets back climbing to the next floor.
const CLIMB_HEAL: f32 = 0.15;
/// Seconds after falling before a pet wakes up at home.
pub const RESPAWN_TIME: f32 = 4.0;
/// How long a hit pet glows red.
const HURT_TIME: f32 = 0.2;

/// Who's in the tower, and pets on their way home after falling.
#[derive(Resource, Default)]
pub struct Tower {
    /// The pet inside, if any. Worked out afresh every tick from where pets
    /// are, so a loaded game picks it up again.
    pub occupant: Option<Entity>,
    pub respawns: Vec<Respawn>,
    attack_cd: f32,
    /// Seconds spent walking to the stairs, while climbing.
    climbing: Option<f32>,
    hurt: f32,
}

pub struct Respawn {
    pub left: f32,
    pub pet: VirtualPet,
    pub tint: Color,
}

impl Respawn {
    /// How it comes back: rested and healed.
    pub fn revived(&self) -> VirtualPet {
        let mut pet = self.pet.clone();
        pet.health = pet.max_health();
        pet.energy = pet.energy.max(40.0);
        // Whatever it was hoarding stayed where it fell.
        pet.hoard = 0.0;
        pet
    }
}

/// Where pets come back, for saving pets mid-respawn.
pub const RESPAWN_SPOT: Vec2 = HOME_SPOT;

/// The tower's door in the West Hall.
#[derive(Component)]
pub struct TowerEntrance;
/// The padlock shown on the tower's door while a pet is inside.
#[derive(Component)]
struct EntranceLock;

/// A pet on its way to the tower door, to go in once it gets there.
#[derive(Component)]
pub struct HeadingIn;

/// How close to the door's foot a pet must get to go in (the tower's base
/// can keep it a little off to one side).
const AT_ENTRANCE: f32 = 24.0;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct TowerSet;

pub struct TowerPlugin;

impl Plugin for TowerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Tower>()
            .add_systems(Startup, load_art)
            .add_systems(
                FixedUpdate,
                (walk_in, track_occupant, spawn_frontier, pet_fight, fly_pet_shots, enemy_ai, fly_shots, settle_fights, climb, respawn)
                    .chain()
                    .in_set(TowerSet),
            )
            .add_systems(
                Update,
                (mark_entrance, entrance_notes, carve_tower_base, animate_enemies, hp_bars, hurt_tint, popups),
            )
            .add_observer(entrance_clicked);
    }
}

fn load_art(mut commands: Commands, assets: Res<AssetServer>) {
    let frames = EnemyKind::ALL
        .into_iter()
        .map(|k| (k, [0, 1].map(|i| assets.load(format!("obj/enemy_{}_{i}.png", k.art())))))
        .collect();
    commands.insert_resource(EnemyArt {
        frames,
        shot: assets.load("obj/enemy_shot.png"),
        font: assets.load("fonts/unifont-16.0.03.otf"),
    });
}

fn play(commands: &mut Commands, assets: &AssetServer, sound: &'static str, volume: f32) {
    commands.spawn((
        AudioPlayer::new(assets.load(sound)),
        PlaybackSettings::DESPAWN.with_volume(Volume::Linear(volume)),
    ));
}

/// The highest open floor, counting up from the first without gaps.
pub fn frontier(unlocked: &UnlockedRooms) -> Option<u32> {
    (1..=FLOORS).take_while(|&n| unlocked.contains(floor_room(n))).last()
}

/// Everything needed to put the tower back as it was: every floor locked, no
/// enemies or shots, and the camera off any floor that closed (back at the
/// tower door).
#[derive(SystemParam)]
struct Reset<'w, 's> {
    commands: Commands<'w, 's>,
    unlocked: ResMut<'w, UnlockedRooms>,
    rooms: ResMut<'w, Rooms>,
    room_q: Query<'w, 's, &'static Room>,
    cam: Query<'w, 's, &'static mut CameraController>,
    fighting: Query<'w, 's, Entity, Or<(With<Enemy>, With<Shot>, With<PetShot>)>>,
    spawned: Query<'w, 's, Entity, With<FloorSpawned>>,
}

impl Reset<'_, '_> {
    fn reset_tower(&mut self) {
        self.unlocked.0.retain(|id| floor_of(*id).is_none());
        for e in &self.fighting {
            self.commands.entity(e).despawn();
        }
        for e in &self.spawned {
            self.commands.entity(e).remove::<FloorSpawned>();
        }
        // Watching a floor that closed: back out to the tower door, where
        // the run ended (and where a fallen pet's remains are left).
        if !self.unlocked.contains(self.rooms.current) {
            self.focus(ROOM_HALL2, tower_door_anchor() + Vec2::new(17.0, -30.0));
        }
    }

    fn room(&self, id: RoomId) -> Option<(Entity, &Room)> {
        self.rooms.by_id.get(&id).and_then(|e| self.room_q.get(*e).ok().map(|r| (*e, r)))
    }

    fn focus(&mut self, id: RoomId, local: Vec2) {
        let Some(center) = self.room(id).map(|(_, r)| r.center) else {
            return;
        };
        focus_room(&mut self.rooms, &mut self.cam, id, center + local);
    }
}

/// Works out who's in the tower. A pet that left without falling (thrown in
/// the trash) resets it all the same.
fn track_occupant(
    mut tower: ResMut<Tower>,
    pending: Option<Res<PendingLoad>>,
    pets: Query<(Entity, &RoomId), With<VirtualPet>>,
    mut reset: Reset,
) {
    if pending.is_some() {
        // A load is under way: the world is about to be replaced.
        *tower = Tower::default();
        return;
    }
    let now = pets.iter().find(|(_, room)| floor_of(**room).is_some()).map(|(e, _)| e);
    // Nobody inside: no floor stays open (older saves kept the first one).
    if now.is_none() && (tower.occupant.is_some() || reset.unlocked.0.iter().any(|id| floor_of(*id).is_some())) {
        reset.reset_tower();
    }
    if now != tower.occupant {
        tower.attack_cd = 0.0;
        tower.climbing = None;
        tower.hurt = 0.0;
    }
    tower.occupant = now;
}

/// Spawns the frontier floor's enemies, once it's open.
fn spawn_frontier(
    mut commands: Commands,
    pending: Option<Res<PendingLoad>>,
    unlocked: Res<UnlockedRooms>,
    rooms: Res<Rooms>,
    room_q: Query<(&Room, Has<FloorSpawned>)>,
    images: Res<Assets<Image>>,
    art: Res<EnemyArt>,
) {
    let Some(n) = frontier(&unlocked) else {
        return;
    };
    if pending.is_some() {
        return;
    }
    let Some((&entity, (room, false))) = rooms.by_id.get(&floor_room(n)).and_then(|e| room_q.get(*e).ok().map(|r| (e, r)))
    else {
        return;
    };
    let Some(map) = images.get(&room.collision) else {
        return;
    };
    let mut rng = Rng::new(n as u64 * 104_729 + 3);
    let half = map.size_f32() / 2.0;
    let entry = entry_spot();
    let mut placed: Vec<Vec2> = Vec::new();
    for (i, kind) in roster(n).into_iter().enumerate() {
        // Somewhere on the floor, well away from the doorway, not on top of
        // another enemy if it can be helped.
        let mut spot = Vec2::new(0.0, stairs_spot().y - 6.0);
        for attempt in 0..200 {
            let p = Vec2::new(rng.range(-half.x, half.x), rng.range(-half.y, half.y)).round();
            let roomy = [Vec2::ZERO, Vec2::new(-6.0, 0.0), Vec2::new(6.0, 0.0), Vec2::new(0.0, 4.0), Vec2::new(0.0, -4.0)]
                .iter()
                .all(|d| is_walkable(p + *d, map));
            let apart = attempt > 150 || placed.iter().all(|q| q.distance(p) > 16.0);
            if roomy && apart && p.distance(entry) > 70.0 {
                spot = p;
                break;
            }
        }
        placed.push(spot);
        let enemy = Enemy::new(kind, n, (i as f32 * 0.37 + rng.unit()).fract());
        spawn_enemy(&mut commands, &art, entity, floor_room(n), enemy, spot);
    }
    commands.entity(entity).insert(FloorSpawned);
}

fn enemy_anchor(kind: EnemyKind, lift: f32) -> Anchor {
    // Feet on the floor; orbs hover above their spot.
    Anchor(Vec2::new(0.0, -0.5 - lift / kind.size().y))
}

fn spawn_enemy(commands: &mut Commands, art: &EnemyArt, room: Entity, room_id: RoomId, enemy: Enemy, at: Vec2) {
    let kind = enemy.kind;
    let lift = if kind == EnemyKind::Orb { ORB_LIFT } else { 0.0 };
    let bar_w = if matches!(kind, EnemyKind::Brute | EnemyKind::Walker) { 20.0 } else { 14.0 };
    let bar_y = kind.height() + 4.0;
    commands.spawn((
        Sprite::from_image(art.frame(kind, 0)),
        enemy_anchor(kind, lift),
        Transform::from_translation(at.extend(0.9)),
        YSort::default(),
        ShadowCaster { width: (kind.size().x * 0.75) as u32 },
        Pickable::IGNORE,
        enemy,
        room_id,
        ChildOf(room),
        children![
            (
                Sprite { color: Color::srgb(0.15, 0.05, 0.05), custom_size: Some(Vec2::new(bar_w + 2.0, 4.0)), ..default() },
                Transform::from_xyz(0.0, bar_y, 0.5),
                Visibility::Hidden,
                Pickable::IGNORE,
                HpBar,
            ),
            (
                Sprite { color: Color::srgb(0.9, 0.2, 0.25), custom_size: Some(Vec2::new(bar_w, 2.0)), ..default() },
                Anchor(Vec2::new(-0.5, 0.0)),
                Transform::from_xyz(-bar_w / 2.0, bar_y, 0.6),
                Visibility::Hidden,
                Pickable::IGNORE,
                HpBar,
                HpFill(bar_w),
            ),
        ],
    ));
}

/// The pet picks the nearest enemy on its floor, walks up to it and hits it.
/// Hungry, it eats first if there's food on the floor.
fn pet_fight(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut tower: ResMut<Tower>,
    mut rng: Local<Rng>,
    mut pets: Query<(&Transform, &RoomId, &ChildOf, &mut VirtualPet, &mut NavigationDestination, Option<&mut Wielding>)>,
    mut enemies: Query<(Entity, &Transform, &RoomId, &mut Enemy), Without<VirtualPet>>,
    plates: Query<(&Transform, &RoomId, &Plate), Without<VirtualPet>>,
    fx_art: Res<FxArt>,
) {
    let dt = time.delta_secs();
    tower.attack_cd = (tower.attack_cd - dt).max(0.0);
    let Some((pet_tf, room, parent, mut pet, mut nav, mut wielding)) = tower.occupant.and_then(|e| pets.get_mut(e).ok())
    else {
        return;
    };
    if let Some(w) = wielding.as_mut() {
        w.swing += dt;
    }
    // Hair baubles: health back over time.
    let regen = pet.gear.perk(Perk::Regen);
    if regen > 0.0 && pet.health > 0.0 {
        pet.health = (pet.health + pet.max_health() * regen * dt).min(pet.max_health());
    }
    if tower.climbing.is_some() {
        return;
    }
    let pos = pet_tf.translation.truncate();

    // Hungry with food about: eat, and keep eating until fairly full.
    let plate = plates
        .iter()
        .filter(|(_, r, p)| *r == room && p.food > 0.0)
        .map(|(tf, ..)| tf.translation.truncate())
        .min_by(|a, b| a.distance_squared(pos).total_cmp(&b.distance_squared(pos)));
    if let Some(plate) = plate {
        let eating = pos.distance(plate) < AT_PLATE && pet.energy < pet.max_energy() * 0.8;
        if pet.energy < HUNGRY || eating {
            if !eating {
                nav.0 = Some(plate);
            }
            return;
        }
    }

    let Some((target, at, kind)) = enemies
        .iter()
        .filter(|(_, _, r, e)| *r == room && e.hp > 0.0)
        .map(|(e, tf, _, enemy)| (e, tf.translation.truncate(), enemy.kind))
        .min_by(|(_, a, _), (_, b, _)| a.distance_squared(pos).total_cmp(&b.distance_squared(pos)))
    else {
        return;
    };
    let gear = pet.gear;
    let melee = gear.melee();
    let ranged = gear.ranged();
    let reach = kind.pet_reach() + melee.reach;
    let dist = pos.distance(at);
    let in_reach = dist <= reach;
    // Out of reach, the ranged weapon's out (if there is one); in reach, the
    // melee one. Switching is instant, but not mid-swing.
    if let Some(w) = wielding.as_mut()
        && w.progress() >= 1.0
    {
        w.ranged = !in_reach && ranged.is_some();
    }
    // Cap: quicker attacks. Beanie: cheaper ones. Sunglasses: critical hits.
    let quick = 1.0 + gear.perk(Perk::AttackSpeed);
    let thrift = 1.0 - gear.perk(Perk::Thrift);
    let crit = if rng.unit() < gear.perk(Perk::Crit) { 2.0 } else { 1.0 };
    let facing = (at - pos).normalize_or(Vec2::X);

    if !in_reach {
        // Stand beside it, on the near side.
        let goal = at - facing * (reach - 4.0).max(4.0);
        if nav.0.is_none_or(|g| g.distance(goal) > 3.0) {
            nav.0 = Some(goal);
        }
        // Shoot on the way.
        let Some(r) = ranged.filter(|r| dist <= r.range) else {
            return;
        };
        if tower.attack_cd > 0.0 {
            return;
        }
        let cooldown = r.cooldown / quick;
        tower.attack_cd = cooldown;
        let damage = pet.attack() * r.mult * (1.0 + gear.perk(Perk::RangedDamage)) * crit;
        pet.energy = (pet.energy - ATTACK_ENERGY * cooldown / ATTACK_COOLDOWN * thrift).max(0.0);
        let dir = Vec2::from_angle(rng.range(-r.spread, r.spread)).rotate(facing);
        let shot = PetShot {
            dir,
            speed: r.speed,
            damage,
            left: r.range / r.speed,
            pierce: r.pierce,
            blast: r.blast,
            hit: Vec::new(),
            style: r.style,
        };
        commands.spawn((
            Transform::from_translation((pos + dir * 6.0).extend(1.2)),
            Visibility::default(),
            YSort { bias: OVER },
            ShadowCaster { width: 5 },
            shot,
            *room,
            ChildOf(parent.parent()),
            children![(
                Sprite { image: assets.load(r.style.art()), flip_y: dir.x < 0.0, ..default() },
                Transform::from_xyz(0.0, PET_SHOT_LIFT, 0.0).with_rotation(Quat::from_rotation_z(dir.to_angle())),
                Pickable::IGNORE,
            )],
        ));
        if let Some(w) = wielding.as_mut() {
            w.attack(true, cooldown);
        }
        let (sound, volume) = match r.style {
            ShotStyle::Rock => ("sfx/scrape.ogg", 0.25),
            ShotStyle::Arrow => ("sfx/sword2.ogg", 0.2),
            ShotStyle::Bullet if r.cooldown < 0.2 => ("sfx/contact.ogg", 0.07),
            ShotStyle::Bullet => ("sfx/contact.ogg", 0.25),
            ShotStyle::Rocket => ("sfx/missile.ogg", 0.3),
        };
        play(&mut commands, &assets, sound, volume);
        return;
    }
    nav.0 = None;
    if tower.attack_cd > 0.0 {
        return;
    }
    let cooldown = melee.cooldown / quick;
    tower.attack_cd = cooldown;
    let damage = pet.attack() * melee.mult * (1.0 + gear.perk(Perk::MeleeDamage)) * crit;
    // The swing, over the ground it covers.
    let covers = match melee.style {
        MeleeStyle::Cleave => kind.pet_reach() + melee.reach + 4.0,
        MeleeStyle::Pierce => reach + PIERCE_LENGTH,
        MeleeStyle::Slam => SLAM_RADIUS,
        MeleeStyle::Single | MeleeStyle::Stab => reach,
    };
    fx::swing(&mut commands, &fx_art, parent.parent(), melee.style, pos, at, covers);
    for (entity, tf, r, mut enemy) in &mut enemies {
        if r != room || enemy.hp <= 0.0 {
            continue;
        }
        let d = tf.translation.truncate() - pos;
        let hit = entity == target
            || match melee.style {
                MeleeStyle::Single | MeleeStyle::Stab => false,
                // Everything in reach on the side it's facing.
                MeleeStyle::Cleave => d.length() <= enemy.kind.pet_reach() + melee.reach + 4.0 && d.dot(facing) > 0.0,
                // A line straight out ahead.
                MeleeStyle::Pierce => {
                    let along = d.dot(facing);
                    along > 0.0 && along <= reach + PIERCE_LENGTH && d.perp_dot(facing).abs() < PIERCE_WIDTH
                }
                MeleeStyle::Slam => (d + pos).distance(at) <= SLAM_RADIUS,
            };
        if !hit {
            continue;
        }
        enemy.hp -= damage;
        enemy.flash = if crit > 1.0 { 0.25 } else { 0.12 };
        let spark = if crit > 1.0 { Color::srgb(1.0, 0.9, 0.4) } else { Color::WHITE };
        fx::burst_bits(&mut commands, &fx_art, parent.parent(), tf.translation.truncate() + Vec2::new(0.0, 14.0), 14.0, spark, 4, 70.0);
        if melee.style == MeleeStyle::Slam {
            enemy.stun = SLAM_STUN;
            enemy.knock = d.normalize_or(facing) * SLAM_KNOCK;
        }
    }
    pet.energy = (pet.energy - ATTACK_ENERGY * cooldown / ATTACK_COOLDOWN * thrift).max(0.0);
    if let Some(w) = wielding.as_mut() {
        w.attack(false, cooldown);
    }
    let (sound, volume) = match gear.melee.map(|g| g.kind) {
        Some(crate::gear::GearKind::Dagger) => ("sfx/sword3.ogg", 0.3),
        Some(crate::gear::GearKind::Sword) => ("sfx/sword.ogg", 0.3),
        Some(crate::gear::GearKind::Spear) => ("sfx/sword2.ogg", 0.3),
        Some(crate::gear::GearKind::Hammer) => ("sfx/crush.ogg", 0.4),
        _ => ("sfx/thwack.ogg", 0.35),
    };
    play(&mut commands, &assets, sound, volume);
}

/// The pet's shots fly until they hit something, leave the floor or run out
/// of range. Arrows go through an enemy; rockets blow up.
fn fly_pet_shots(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    coin_art: Res<CoinArt>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    mut shots: Query<(Entity, &mut Transform, &GlobalTransform, &RoomId, &ChildOf, &mut PetShot)>,
    mut enemies: Query<(Entity, &Transform, &RoomId, &mut Enemy), Without<PetShot>>,
    fx_art: Res<FxArt>,
) {
    let dt = time.delta_secs();
    for (entity, mut tf, global, room_id, parent, mut shot) in &mut shots {
        let room = parent.parent();
        shot.left -= dt;
        let pos = tf.translation.truncate() + shot.dir * shot.speed * dt;
        tf.translation.x = pos.x;
        tf.translation.y = pos.y;
        let world = global.translation().truncate() + shot.dir * shot.speed * dt;
        let struck = enemies
            .iter()
            .filter(|(e, _, r, enemy)| *r == room_id && enemy.hp > 0.0 && !shot.hit.contains(e))
            .find(|(_, etf, _, enemy)| {
                let d = etf.translation.truncate() - pos;
                d.x.abs() < enemy.kind.size().x / 2.0 + 3.0 && d.y.abs() < 7.0
            })
            .map(|(e, ..)| e);
        let map = rooms.by_id.get(room_id).and_then(|e| room_q.get(*e).ok()).and_then(|r| images.get(&r.collision));
        let off_floor = map.is_some_and(|m| {
            !is_walkable(pos, m) && !is_walkable(pos + Vec2::new(0.0, 4.0), m) && !is_walkable(pos - Vec2::new(0.0, 4.0), m)
        });
        let spent = shot.left <= 0.0 || off_floor;
        if shot.blast > 0.0 && (struck.is_some() || spent) {
            // Boom.
            for (_, etf, r, mut enemy) in &mut enemies {
                let d = etf.translation.truncate() - pos;
                if r == room_id && enemy.hp > 0.0 && d.length() <= shot.blast {
                    enemy.hp -= shot.damage;
                    enemy.flash = 0.15;
                    enemy.knock = d.normalize_or(shot.dir) * BLAST_KNOCK;
                }
            }
            burst(&mut commands, &coin_art, world + Vec2::new(0.0, PET_SHOT_LIFT), 1.2);
            fx::explode(&mut commands, &fx_art, room, pos, PET_SHOT_LIFT, shot.blast);
            play(&mut commands, &assets, "sfx/crush.ogg", 0.45);
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(e) = struck
            && let Ok((.., mut enemy)) = enemies.get_mut(e)
        {
            enemy.hp -= shot.damage;
            enemy.flash = 0.12;
            shot.hit.push(e);
            fx::shot_hit(&mut commands, &fx_art, room, shot.style, pos, PET_SHOT_LIFT);
            if shot.pierce == 0 {
                commands.entity(entity).despawn();
                continue;
            }
            shot.pierce -= 1;
        }
        if spent {
            // Fell short, or hit the wall.
            if off_floor {
                fx::shot_hit(&mut commands, &fx_art, room, shot.style, pos, PET_SHOT_LIFT);
            }
            commands.entity(entity).despawn();
        }
    }
}

/// Moves `pos` by `step` over walkable floor, sliding along walls.
fn walk(pos: Vec2, step: Vec2, map: Option<&Image>) -> Option<Vec2> {
    let Some(map) = map else {
        return Some(pos + step);
    };
    [pos + step, Vec2::new(pos.x + step.x, pos.y), Vec2::new(pos.x, pos.y + step.y)]
        .into_iter()
        .find(|p| is_walkable(*p, map))
}

/// Enemies on the pet's floor go after it, each in its own way.
fn enemy_ai(
    mut commands: Commands,
    time: Res<Time>,
    assets: Res<AssetServer>,
    art: Res<EnemyArt>,
    mut tower: ResMut<Tower>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    mut pets: Query<(&Transform, &RoomId, &mut VirtualPet)>,
    mut enemies: Query<(&mut Transform, &RoomId, &mut Enemy), Without<VirtualPet>>,
) {
    let dt = time.delta_secs();
    let target = tower.occupant.and_then(|e| pets.get_mut(e).ok());
    let Some((pet_tf, &pet_room, mut pet)) = target else {
        for (_, _, mut enemy) in &mut enemies {
            enemy.moving = false;
            enemy.clock += dt;
            enemy.flash = (enemy.flash - dt).max(0.0);
        }
        return;
    };
    let pet_pos = pet_tf.translation.truncate();
    // Armour and hats take some off every hit.
    let gear = pet.gear;
    let Some((&room_entity, room)) = rooms.by_id.get(&pet_room).and_then(|e| room_q.get(*e).ok().map(|r| (e, r)))
    else {
        return;
    };
    let map = images.get(&room.collision);
    let spots: Vec<Vec2> = enemies
        .iter()
        .filter(|(_, r, _)| **r == pet_room)
        .map(|(tf, ..)| tf.translation.truncate())
        .collect();
    let mut hurt = 0.0;
    for (mut tf, &room_id, mut enemy) in &mut enemies {
        enemy.clock += dt;
        enemy.flash = (enemy.flash - dt).max(0.0);
        enemy.cooldown = (enemy.cooldown - dt).max(0.0);
        enemy.special = (enemy.special - dt).max(0.0);
        enemy.moving = false;
        if room_id != pet_room || enemy.hp <= 0.0 {
            continue;
        }
        if enemy.knock.length_squared() > 1.0 {
            let pos = tf.translation.truncate();
            if let Some(p) = walk(pos, enemy.knock * dt, map) {
                tf.translation.x = p.x;
                tf.translation.y = p.y;
            }
            enemy.knock *= (1.0 - 8.0 * dt).max(0.0);
        }
        if enemy.stun > 0.0 {
            enemy.stun -= dt;
            continue;
        }
        let stats = enemy.kind.stats();
        let pos = tf.translation.truncate();
        let to_pet = pet_pos - pos;
        let dist = to_pet.length();
        let toward = to_pet.normalize_or_zero();
        // Personal space: a gentle push away from enemies that are too close.
        let mut push = Vec2::ZERO;
        for &o in &spots {
            let d = pos - o;
            let len = d.length();
            if len > 0.01 && len < ENEMY_SPACING {
                push += d / len * (ENEMY_SPACING - len);
            }
        }
        let mut step = push * 2.0 * dt;
        match enemy.kind {
            EnemyKind::Orb => {
                let want = if dist < ORB_NEAR {
                    -toward
                } else if dist > ORB_FAR {
                    toward
                } else {
                    toward.perp() * enemy.drift * 0.7
                };
                step += want * stats.speed * dt;
                if enemy.cooldown <= 0.0 && dist < ORB_FAR * 1.6 {
                    enemy.cooldown = stats.cooldown;
                    let shot = Shot { dir: toward, damage: enemy.damage, left: SHOT_LIFE };
                    commands.spawn((
                        Sprite::from_image(art.shot.clone()),
                        Anchor(Vec2::new(0.0, -0.5 - SHOT_LIFT / 7.0)),
                        Transform::from_translation((pos + toward * 4.0).extend(1.2)),
                        YSort { bias: OVER },
                        ShadowCaster { width: 5 },
                        Pickable::IGNORE,
                        shot,
                        pet_room,
                        ChildOf(room_entity),
                    ));
                    play(&mut commands, &assets, "sfx/missile.ogg", 0.2);
                }
            }
            EnemyKind::Brute => match enemy.brain {
                Brain::Hunt => {
                    if enemy.special <= 0.0 && dist < CHARGE_FROM && dist > stats.reach + 8.0 {
                        enemy.brain = Brain::Windup(CHARGE_WINDUP);
                    } else if dist > stats.reach {
                        step += toward * stats.speed * dt;
                    } else if enemy.cooldown <= 0.0 {
                        enemy.cooldown = stats.cooldown;
                        hurt += gear.mitigate(enemy.damage);
                    }
                }
                Brain::Windup(left) => {
                    enemy.brain = if left - dt <= 0.0 {
                        play(&mut commands, &assets, "sfx/charge.ogg", 0.35);
                        Brain::Charge { dir: toward, left: CHARGE_TIME, hit: false }
                    } else {
                        Brain::Windup(left - dt)
                    };
                }
                Brain::Charge { dir, left, hit } => {
                    let next = walk(pos, dir * CHARGE_SPEED * dt, map);
                    let mut hit = hit;
                    if !hit && dist < stats.reach {
                        hit = true;
                        hurt += gear.mitigate(CHARGE_DAMAGE * enemy.damage / stats.damage);
                    }
                    match next {
                        Some(p) if left - dt > 0.0 => {
                            tf.translation.x = p.x;
                            tf.translation.y = p.y;
                            enemy.moving = true;
                            enemy.brain = Brain::Charge { dir, left: left - dt, hit };
                        }
                        // Ran out of steam, or into a wall.
                        _ => enemy.brain = Brain::Recover(CHARGE_RECOVER),
                    }
                    continue;
                }
                Brain::Recover(left) => {
                    if left - dt <= 0.0 {
                        enemy.brain = Brain::Hunt;
                        enemy.special = CHARGE_COOLDOWN;
                    } else {
                        enemy.brain = Brain::Recover(left - dt);
                    }
                }
            },
            EnemyKind::Maggot | EnemyKind::Shadow | EnemyKind::Walker => {
                if dist > stats.reach {
                    step += toward * stats.speed * dt;
                } else if enemy.cooldown <= 0.0 {
                    enemy.cooldown = stats.cooldown;
                    hurt += gear.mitigate(enemy.damage);
                }
            }
        }
        if step.length_squared() > 1e-6 {
            if let Some(p) = walk(pos, step, map) {
                tf.translation.x = p.x;
                tf.translation.y = p.y;
                enemy.moving = step.length() > 0.2 * dt;
            }
        }
    }
    if hurt > 0.0 {
        pet.health = (pet.health - hurt).max(0.0);
        tower.hurt = HURT_TIME;
        play(&mut commands, &assets, "sfx/impact.ogg", 0.3);
    }
}

/// Orb shots fly straight until they hit the pet, a wall, or fizzle out.
fn fly_shots(
    mut commands: Commands,
    time: Res<Time>,
    mut tower: ResMut<Tower>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    mut pets: Query<(&Transform, &RoomId, &mut VirtualPet), Without<Shot>>,
    mut shots: Query<(Entity, &mut Transform, &RoomId, &ChildOf, &mut Shot)>,
    fx_art: Res<FxArt>,
) {
    let dt = time.delta_secs();
    let mut pet = tower.occupant.and_then(|e| pets.get_mut(e).ok());
    for (entity, mut tf, room_id, parent, mut shot) in &mut shots {
        shot.left -= dt;
        let next = tf.translation.truncate() + shot.dir * SHOT_SPEED * dt;
        tf.translation.x = next.x;
        tf.translation.y = next.y;
        if let Some((pet_tf, pet_room, pet)) = pet.as_mut()
            && *pet_room == room_id
            && pet_tf.translation.truncate().distance(next) < SHOT_HIT
        {
            pet.health = (pet.health - pet.gear.mitigate(shot.damage)).max(0.0);
            tower.hurt = HURT_TIME;
            // It bursts into bits of itself.
            fx::orb_pop(&mut commands, &fx_art, parent.parent(), next, SHOT_LIFT);
            commands.entity(entity).despawn();
            continue;
        }
        let map = rooms.by_id.get(room_id).and_then(|e| room_q.get(*e).ok()).and_then(|r| images.get(&r.collision));
        // Shots fly over the floor, a little past its edges.
        let off_floor = map.is_some_and(|m| {
            !is_walkable(next, m) && !is_walkable(next + Vec2::new(0.0, 4.0), m) && !is_walkable(next - Vec2::new(0.0, 4.0), m)
        });
        if shot.left <= 0.0 || off_floor {
            fx::orb_pop(&mut commands, &fx_art, parent.parent(), next, SHOT_LIFT);
            commands.entity(entity).despawn();
        }
    }
}

/// Fallen enemies give XP; a fallen pet is carried out and the tower resets.
fn settle_fights(
    mut tower: ResMut<Tower>,
    assets: Res<AssetServer>,
    coin_art: Res<CoinArt>,
    art: Res<EnemyArt>,
    mut controller: ResMut<RtsController>,
    children: Query<&Children>,
    indicators: Query<(), With<SelectionIndicator>>,
    mut pets: Query<(&GlobalTransform, &RoomId, &mut VirtualPet, &BaseTint)>,
    enemies: Query<(Entity, &GlobalTransform, &Enemy, &Transform, &Sprite, &Anchor, &ChildOf)>,
    mut inv: ResMut<Inventory>,
    mut rng: Local<Rng>,
    mut coin_rng: ResMut<crate::gold::CoinRng>,
    images: Res<Assets<Image>>,
    mut reset: Reset,
) {
    let Some(occupant) = tower.occupant else {
        return;
    };
    let Ok((pet_tf, &room, mut pet, tint)) = pets.get_mut(occupant) else {
        return;
    };
    for (entity, global, enemy, tf, sprite, anchor, parent) in &enemies {
        if enemy.hp > 0.0 {
            continue;
        }
        let at = global.translation().truncate();
        burst(&mut reset.commands, &coin_art, at + Vec2::new(0.0, enemy.kind.height() / 2.0), 0.45);
        // It breaks apart where it stood (as it looks right now, unlit).
        let seed = entity.index().index();
        let image = sprite.image.clone();
        crate::fx::shatter(&mut reset.commands, parent.parent(), image, enemy.kind.size(), anchor.0, sprite.flip_x, tf.translation, seed);
        reset.commands.entity(entity).despawn();
        // Now and then it drops gear (more often for a pet in a bucket hat).
        let chance = enemy.kind.loot_chance() * (1.0 + pet.gear.perk(Perk::Loot));
        if rng.unit() < chance {
            let drop = loot(floor_of(room).unwrap_or(1), || rng.unit());
            let (text, color) = if inv.add(Item::Gear(drop), 1) {
                info!("{} found a {}", pet.name, drop.name());
                (drop.name(), drop.color())
            } else {
                ("Bag full!".to_string(), Color::srgb(1.0, 0.5, 0.45))
            };
            if let Some((room_entity, r)) = reset.room(room) {
                let local = at - r.center + Vec2::new(0.0, enemy.kind.height() + 8.0);
                popup(&mut reset.commands, &art, room_entity, local, text, color);
            }
            play(&mut reset.commands, &assets, "sfx/notify.ogg", 0.5);
        }
        // A crown: more XP.
        let xp = (enemy.xp as f32 * (1.0 + pet.gear.perk(Perk::Xp))).round() as u32;
        let levels = pet.gain_xp(xp);
        if levels > 0 {
            let above = pet_tf.translation().truncate() + Vec2::new(0.0, 40.0);
            burst(&mut reset.commands, &coin_art, above - Vec2::new(0.0, 20.0), 1.2);
            play(&mut reset.commands, &assets, "sfx/congrats.ogg", 0.6);
            if let Some((room_entity, _)) = reset.room(room) {
                let at = pet_local(pet_tf, &reset, room) + Vec2::new(0.0, 40.0);
                popup(&mut reset.commands, &art, room_entity, at, format!("Lv {}!", pet.level), Color::srgb(0.55, 0.8, 1.0));
            }
            info!("{} reached level {}", pet.name, pet.level);
        }
    }

    if pet.health > 0.0 {
        return;
    }
    // Fallen: carried out, and back home in a moment.
    let floor = floor_of(room).unwrap_or(1);
    info!("{} fell on floor {floor}", pet.name);
    burst(&mut reset.commands, &coin_art, pet_tf.translation().truncate() + Vec2::new(0.0, 12.0), 1.0);
    play(&mut reset.commands, &assets, "sfx/crush.ogg", 0.6);
    if let Some((room_entity, _)) = reset.room(room) {
        let at = pet_local(pet_tf, &reset, room) + Vec2::new(0.0, 36.0);
        popup(&mut reset.commands, &art, room_entity, at, format!("{} fell!", pet.name), Color::srgb(1.0, 0.5, 0.45));
    }
    // Carried out: its remains are left by the tower door, with anything it
    // was hoarding.
    if let Some((hall, r)) = reset.room(ROOM_HALL2) {
        let near = tower_door_anchor() + Vec2::new(34.0, -26.0);
        let spot = images.get(&r.collision).and_then(|m| crate::nearest_walkable(near, m)).unwrap_or(near);
        let id = crate::habits::new_remains_id();
        crate::habits::spawn_remains(&mut reset.commands, hall, &assets, ROOM_HALL2, spot, pet.look, id);
        crate::habits::spill_hoard(&mut reset.commands, &coin_art, &mut coin_rng, hall, ROOM_HALL2, spot, pet.hoard);
    }
    tower.respawns.push(Respawn { left: RESPAWN_TIME, pet: pet.clone(), tint: tint.0 });
    if controller.selected_entity == Some(occupant) {
        deselect(&mut reset.commands, &mut controller, &children, &indicators);
    }
    reset.commands.entity(occupant).despawn();
    tower.occupant = None;
    tower.climbing = None;
    reset.reset_tower();
}

/// The pet's room-local position, from its world position.
fn pet_local(global: &GlobalTransform, reset: &Reset, room: RoomId) -> Vec2 {
    let center = reset.room(room).map_or(Vec2::ZERO, |(_, r)| r.center);
    global.translation().truncate() - center
}

fn popup(commands: &mut Commands, art: &EnemyArt, room: Entity, at: Vec2, text: String, color: Color) {
    commands.spawn((
        Text2d::new(text),
        TextFont { font: art.font.clone().into(), font_size: FontSize::Px(16.0), ..default() },
        TextColor(color),
        Transform::from_translation(at.extend(40.0)).with_scale(Vec3::splat(0.5)),
        Popup(POPUP_TIME),
        ChildOf(room),
    ));
}

/// With the frontier cleared, the next floor opens and the pet climbs to it;
/// clearing the top floor sends the pet home in triumph.
fn climb(
    time: Res<Time>,
    mut tower: ResMut<Tower>,
    assets: Res<AssetServer>,
    coin_art: Res<CoinArt>,
    art: Res<EnemyArt>,
    world: Res<WorldDefs>,
    mut pets: Query<(&Transform, &RoomId, &mut VirtualPet, &mut NavigationDestination)>,
    enemies: Query<&RoomId, With<Enemy>>,
    floors: Query<(), With<FloorSpawned>>,
    mut reset: Reset,
) {
    let Some(occupant) = tower.occupant else {
        return;
    };
    let Ok((tf, &room, mut pet, mut nav)) = pets.get_mut(occupant) else {
        return;
    };
    let Some(floor) = floor_of(room) else {
        return;
    };
    let Some(top) = frontier(&reset.unlocked) else {
        return;
    };
    let spawned = reset.room(floor_room(top)).is_some_and(|(e, _)| floors.contains(e));
    let cleared = spawned && !enemies.iter().any(|r| *r == floor_room(top));
    if floor == top && cleared {
        if top == FLOORS {
            // The top! Home, and the tower starts over.
            info!("{} conquered the tower", pet.name);
            play(&mut reset.commands, &assets, "sfx/fanfare.ogg", 0.7);
            if let Some((home, r)) = reset.room(ROOM_HOME) {
                let center = r.center;
                popup(&mut reset.commands, &art, home, HOME_SPOT + Vec2::new(0.0, 44.0), "Tower conquered!".into(), Color::srgb(1.0, 0.86, 0.3));
                burst(&mut reset.commands, &coin_art, center + HOME_SPOT, 2.0);
                move_pet(&mut reset.commands, occupant, home, ROOM_HOME, HOME_SPOT);
            }
            tower.occupant = None;
            reset.reset_tower();
            return;
        }
        reset.unlocked.open(floor_room(top + 1), &world.defs);
        play(&mut reset.commands, &assets, "sfx/confirm.ogg", 0.5);
    }
    if floor >= frontier(&reset.unlocked).unwrap_or(floor) {
        tower.climbing = None;
        return;
    }
    // Up the stairs.
    let waited = tower.climbing.unwrap_or(0.0) + time.delta_secs();
    tower.climbing = Some(waited);
    let stairs = stairs_spot();
    let pos = tf.translation.truncate();
    if nav.0.is_none_or(|g| g != stairs) && pos.distance(stairs) > 6.0 && waited < 0.2 {
        nav.0 = Some(stairs);
    }
    let arrived = pos.distance(stairs) <= 6.0 || (nav.0.is_none() && waited > 0.3) || waited > 6.0;
    if !arrived {
        return;
    }
    let next = floor + 1;
    let Some((next_room, next_r)) = reset.room(floor_room(next)) else {
        return;
    };
    let next_center = next_r.center;
    let world_pos = reset.room(room).map_or(Vec2::ZERO, |(_, r)| r.center) + pos;
    burst(&mut reset.commands, &coin_art, world_pos + Vec2::new(0.0, 12.0), 0.6);
    burst(&mut reset.commands, &coin_art, next_center + entry_spot() + Vec2::new(0.0, 12.0), 0.6);
    move_pet(&mut reset.commands, occupant, next_room, floor_room(next), entry_spot());
    nav.0 = None;
    tower.climbing = None;
    pet.health = (pet.health + pet.max_health() * CLIMB_HEAL).min(pet.max_health());
    popup(&mut reset.commands, &art, next_room, entry_spot() + Vec2::new(0.0, 40.0), format!("Floor {next}"), Color::WHITE);
    // The camera follows the pet up.
    if reset.rooms.current == room {
        reset.focus(floor_room(next), entry_spot() + Vec2::new(0.0, 30.0));
    }
}

fn move_pet(commands: &mut Commands, pet: Entity, room: Entity, room_id: RoomId, at: Vec2) {
    commands.entity(pet).insert((
        ChildOf(room),
        room_id,
        Transform::from_translation(at.extend(1.0)),
        NavigationDestination(None),
    ));
}

/// Fallen pets wake up at home.
fn respawn(
    mut commands: Commands,
    time: Res<Time>,
    mut tower: ResMut<Tower>,
    assets: Res<AssetServer>,
    coin_art: Res<CoinArt>,
    art: Res<EnemyArt>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
) {
    let dt = time.delta_secs();
    let Some((home, r)) = rooms.by_id.get(&ROOM_HOME).and_then(|e| room_q.get(*e).ok().map(|r| (*e, r))) else {
        return;
    };
    let mut i = 0;
    while i < tower.respawns.len() {
        tower.respawns[i].left -= dt;
        if tower.respawns[i].left > 0.0 {
            i += 1;
            continue;
        }
        let back = tower.respawns.remove(i);
        info!("{} is back home", back.pet.name);
        spawn_character(&mut commands, home, &assets, ROOM_HOME, back.revived(), HOME_SPOT, back.tint);
        burst(&mut commands, &coin_art, r.center + HOME_SPOT + Vec2::new(0.0, 12.0), 1.0);
        let text = format!("{} is back!", back.pet.name);
        popup(&mut commands, &art, home, HOME_SPOT + Vec2::new(0.0, 64.0), text, Color::srgb(1.0, 0.86, 0.3));
        play(&mut commands, &assets, "sfx/notify.ogg", 0.5);
    }
}

// --- The entrance ----------------------------------------------------------

/// Dresses the West Hall's door to the first floor as the tower's arched
/// door, which sends pets in rather than the camera.
fn mark_entrance(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut doors: Query<(Entity, &Door, &RoomId, &mut Sprite), Without<TowerEntrance>>,
) {
    for (entity, door, room, mut sprite) in &mut doors {
        if *room != ROOM_HALL2 || door.target != floor_room(1) {
            continue;
        }
        sprite.image = assets.load("obj/tower_door.png");
        commands.entity(entity).insert((ScriptedDoor, TowerEntrance)).with_child((
            Sprite::from_image(assets.load("obj/padlock.png")),
            Transform::from_xyz(4.0, -2.0, 0.01),
            Pickable::IGNORE,
            Visibility::Hidden,
            EntranceLock,
        ));
    }
}

/// What the tower door says when hovered, and its padlock while it's shut.
fn entrance_notes(
    tower: Res<Tower>,
    controller: Res<RtsController>,
    mut notes: ResMut<DoorNotes>,
    entrances: Query<Entity, With<TowerEntrance>>,
    mut locks: Query<&mut Visibility, With<EntranceLock>>,
    pets: Query<(&VirtualPet, &RoomId)>,
    heading: Query<(), With<HeadingIn>>,
) {
    let inside = tower.occupant.and_then(|e| pets.get(e).ok());
    let note = match (inside, controller.selected_entity.and_then(|e| pets.get(e).ok())) {
        (Some((pet, room)), _) => {
            let floor = floor_of(*room).unwrap_or(1);
            (format!("Locked · {} is on floor {floor} · click to watch", pet.name), false)
        }
        (None, Some((pet, _))) if heading.contains(controller.selected_entity.unwrap()) => {
            (format!("{} is on the way in", pet.name), true)
        }
        (None, Some((pet, _))) => (format!("Click to send {} in", pet.name), true),
        (None, None) => ("Select a pet, then click to send it in".to_string(), false),
    };
    for entity in &entrances {
        if notes.0.get(&entity) != Some(&note) {
            notes.0.insert(entity, note.clone());
        }
    }
    let shut = if inside.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    for mut vis in &mut locks {
        vis.set_if_neq(shut);
    }
}

/// Where a pet stands to go in at the tower door, in the West Hall.
fn entrance_spot(map: Option<&Image>) -> Vec2 {
    let foot = tower_door_anchor() - Vec2::new(0.0, 14.0);
    map.and_then(|m| crate::nearest_walkable(foot, m)).unwrap_or(foot)
}

/// Clicking the tower door sends the selected pet over to it, to go in, or,
/// while a pet's inside, goes to watch it.
fn entrance_clicked(
    press: On<PointerPress>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    tower: Res<Tower>,
    controller: Res<RtsController>,
    entrances: Query<(), With<TowerEntrance>>,
    mut pets: Query<(&RoomId, &VirtualPet, &mut NavigationDestination)>,
    mut cam: Query<&mut CameraController>,
    mut ways: crate::travel::Ways,
) {
    if press.button != PointerButton::Primary || !entrances.contains(press.entity) {
        return;
    }
    if let Some(occupant) = tower.occupant {
        // Watch the fight.
        if let Some((room, center)) =
            pets.get(occupant).ok().and_then(|(id, ..)| ways.room(*id).map(|r| (*id, r.center)))
        {
            focus_room(&mut ways.rooms, &mut cam, room, center);
        }
        play(&mut commands, &assets, "sfx/menu_select.ogg", 0.5);
        return;
    }
    let Some((pet_entity, (&pet_room, pet, mut nav))) =
        controller.selected_entity.and_then(|e| pets.get_mut(e).ok().map(|p| (e, p)))
    else {
        play(&mut commands, &assets, "sfx/denied.ogg", 0.6);
        return;
    };
    let spot = entrance_spot(ways.map(ROOM_HALL2));
    if !ways.send(&mut commands, pet_entity, &mut nav, pet_room, ROOM_HALL2, spot, |_| false) {
        play(&mut commands, &assets, "sfx/denied.ogg", 0.6);
        return;
    }
    info!("{} heads for the tower", pet.name);
    commands.entity(pet_entity).insert(HeadingIn);
    play(&mut commands, &assets, "sfx/menu_select.ogg", 0.5);
}

/// A pet that's reached the tower door goes in, if nobody else has meanwhile;
/// one that's given up on the way (or been sent elsewhere) doesn't.
fn walk_in(
    mut commands: Commands,
    assets: Res<AssetServer>,
    coin_art: Res<CoinArt>,
    art: Res<EnemyArt>,
    tower: Res<Tower>,
    mut rooms: ResMut<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    mut cam: Query<&mut CameraController>,
    mut unlocked: ResMut<UnlockedRooms>,
    heading: Query<(Entity, &Transform, &RoomId, &NavigationDestination, Has<crate::travel::Travel>, &VirtualPet), With<HeadingIn>>,
) {
    let room = |id: RoomId| rooms.by_id.get(&id).and_then(|e| room_q.get(*e).ok().map(|r| (*e, r)));
    let Some((floor1, floor1_center)) = room(floor_room(1)).map(|(e, r)| (e, r.center)) else {
        return;
    };
    let Some(hall) = room(ROOM_HALL2).map(|(_, r)| (r.center, images.get(&r.collision))) else {
        return;
    };
    let spot = entrance_spot(hall.1);
    let mut entered = tower.occupant.is_some();
    for (pet_entity, tf, &here, nav, travelling, pet) in &heading {
        let pos = tf.translation.truncate();
        let there = here == ROOM_HALL2 && pos.distance(spot) <= AT_ENTRANCE;
        if !there {
            // Still on the way, or not going after all.
            if nav.0.is_none() && !travelling {
                commands.entity(pet_entity).try_remove::<HeadingIn>();
            }
            continue;
        }
        commands.entity(pet_entity).try_remove::<HeadingIn>();
        if entered {
            continue;
        }
        entered = true;
        info!("{} enters the tower", pet.name);
        burst(&mut commands, &coin_art, hall.0 + tower_door_anchor(), 1.0);
        burst(&mut commands, &coin_art, floor1_center + entry_spot() + Vec2::new(0.0, 12.0), 1.0);
        unlocked.0.insert(floor_room(1));
        move_pet(&mut commands, pet_entity, floor1, floor_room(1), entry_spot());
        popup(&mut commands, &art, floor1, entry_spot() + Vec2::new(0.0, 40.0), "Floor 1".into(), Color::WHITE);
        play(&mut commands, &assets, "sfx/deploy.ogg", 0.6);
        // Watching the door, the camera follows it in.
        if rooms.current == ROOM_HALL2 {
            focus_room(&mut rooms, &mut cam, floor_room(1), floor1_center + entry_spot() + Vec2::new(0.0, 30.0));
        }
    }
}

/// The tower's curved base stands on the West Hall's floor: pets can't walk
/// into it.
fn carve_tower_base(
    rooms: Query<&Room>,
    mut images: ResMut<Assets<Image>>,
    mut carved: Local<HashSet<AssetId<Image>>>,
) {
    for room in &rooms {
        if room.id != ROOM_HALL2 || carved.contains(&room.collision.id()) {
            continue;
        }
        let Some(mut map) = images.get_mut(&room.collision) else {
            continue;
        };
        let shape = hall2_shape();
        let mid = tower_mid_x();
        for x in (mid - TOWER_R - 2)..(mid + TOWER_R + 2) {
            let u = ((x as f32 + 0.5 - mid as f32) / (TOWER_R as f32 + 2.0)).clamp(-1.0, 1.0);
            let bottom = shape.wall_height as f32 + TOWER_BULGE as f32 * (1.0 - u * u).sqrt() + 3.0;
            for y in 0..=(bottom as u32) {
                let _ = map.set_color_at(x as u32, y, Color::NONE);
            }
        }
        carved.insert(room.collision.id());
    }
}

// --- Looks -----------------------------------------------------------------

/// Two-frame walk cycles (a slow breath standing still), the orbs' bob and
/// the brutes' shudder before a charge, and a blink when hit.
fn animate_enemies(art: Res<EnemyArt>, mut enemies: Query<(&Enemy, &mut Sprite, &mut Anchor)>) {
    for (enemy, mut sprite, mut anchor) in &mut enemies {
        let rate = if enemy.moving { 0.3 } else { 0.8 };
        let frame = art.frame(enemy.kind, (enemy.clock / rate) as usize);
        if sprite.image != frame {
            sprite.image = frame;
        }
        let blink = enemy.flash > 0.0;
        let want = if blink { Color::srgba(1.0, 1.0, 1.0, 0.35) } else { Color::WHITE };
        if sprite.color != want {
            sprite.color = want;
        }
        let mut a = enemy_anchor(enemy.kind, if enemy.kind == EnemyKind::Orb { ORB_LIFT } else { 0.0 });
        if enemy.kind == EnemyKind::Orb {
            a.0.y -= (enemy.clock * 3.0).sin() * 2.0 / enemy.kind.size().y;
        }
        if let Brain::Windup(_) = enemy.brain {
            a.0.x += (enemy.clock * 30.0).sin().signum() / enemy.kind.size().x;
        }
        if *anchor != a {
            *anchor = a;
        }
    }
}

fn hp_bars(
    enemies: Query<(&Enemy, &Children)>,
    mut bars: Query<(&mut Visibility, &mut Sprite, Option<&HpFill>), With<HpBar>>,
) {
    for (enemy, children) in &enemies {
        let hurt = enemy.hp < enemy.max_hp;
        for child in children.iter() {
            let Ok((mut vis, mut sprite, fill)) = bars.get_mut(child) else {
                continue;
            };
            vis.set_if_neq(if hurt { Visibility::Inherited } else { Visibility::Hidden });
            if let Some(HpFill(w)) = fill {
                let width = (w * enemy.hp.max(0.0) / enemy.max_hp).round().max(1.0);
                if sprite.custom_size.map(|s| s.x) != Some(width) {
                    sprite.custom_size = Some(Vec2::new(width, 2.0));
                }
            }
        }
    }
}

/// A pet that's just been hit glows red.
fn hurt_tint(time: Res<Time>, mut tower: ResMut<Tower>, mut pets: Query<(&mut Sprite, &BaseTint)>) {
    let Some(occupant) = tower.occupant else {
        return;
    };
    let Ok((mut sprite, base)) = pets.get_mut(occupant) else {
        return;
    };
    tower.hurt = (tower.hurt - time.delta_secs()).max(0.0);
    let want = if tower.hurt > 0.0 { Color::srgb(1.0, 0.45, 0.45) } else { base.0 };
    if sprite.color != want {
        sprite.color = want;
    }
}

fn popups(mut commands: Commands, time: Res<Time>, mut popups: Query<(Entity, &mut Popup, &mut Transform, &mut TextColor)>) {
    let dt = time.delta_secs();
    for (entity, mut popup, mut tf, mut color) in &mut popups {
        popup.0 -= dt;
        if popup.0 <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        tf.translation.y += 10.0 * dt;
        color.0.set_alpha((popup.0 / 0.5).min(1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floors_map_to_rooms_and_back() {
        assert_eq!(floor_of(floor_room(1)), Some(1));
        assert_eq!(floor_of(floor_room(FLOORS)), Some(FLOORS));
        assert_eq!(floor_of(RoomId(FIRST_FLOOR_ID + FLOORS)), None);
        assert_eq!(floor_of(ROOM_HALL2), None);
    }

    #[test]
    fn enemies_come_in_one_kind_at_a_time() {
        assert!(roster(1).iter().all(|k| *k == EnemyKind::Maggot));
        for kind in EnemyKind::ALL {
            let n = kind.introduced();
            assert!(roster(n).contains(&kind), "{kind:?} missing from its first floor {n}");
            if n > 1 {
                assert!(!roster(n - 1).contains(&kind), "{kind:?} early on floor {}", n - 1);
            }
        }
    }

    #[test]
    fn weak_enemies_stop_turning_up() {
        for n in 25..=FLOORS {
            assert!(!roster(n).contains(&EnemyKind::Maggot), "maggot on floor {n}");
        }
        for n in 70..=FLOORS {
            let r = roster(n);
            assert!(r.iter().all(|k| matches!(k, EnemyKind::Brute | EnemyKind::Walker)), "floor {n}: {r:?}");
        }
    }

    #[test]
    fn floors_get_more_and_tougher_enemies() {
        assert_eq!(roster(1).len(), 3);
        assert_eq!(roster(FLOORS).len(), 12);
        assert!((1..FLOORS).all(|n| roster(n).len() <= roster(n + 1).len()));
        let low = Enemy::new(EnemyKind::Shadow, 4, 0.0);
        let high = Enemy::new(EnemyKind::Shadow, 40, 0.0);
        assert!(high.max_hp > low.max_hp * 10.0);
        assert!(high.damage > low.damage * 5.0);
        assert!(high.xp > low.xp);
    }

    #[test]
    fn the_frontier_is_the_highest_floor_open_from_the_bottom() {
        let mut unlocked = UnlockedRooms::default();
        assert_eq!(frontier(&unlocked), None);
        unlocked.0.extend([floor_room(1), floor_room(2), floor_room(4)]);
        assert_eq!(frontier(&unlocked), Some(2));
    }

    #[test]
    fn every_floor_names_its_enemies() {
        let defs = tower_rooms();
        assert_eq!(defs.len() as u32, FLOORS + 1);
        let first = defs.iter().find(|d| d.id == floor_room(1)).unwrap();
        assert_eq!(first.description, "Maggots lurk here.");
        assert_eq!(first.unlocked_with, None);
        assert!(first.earned && !first.for_sale());
        let twentieth = defs.iter().find(|d| d.id == floor_room(20)).unwrap();
        assert_eq!(twentieth.description, "Maggots, shadows, orbs, brutes and walkers lurk here.");
        assert!(twentieth.earned && !twentieth.for_sale());
    }

    #[test]
    fn fallen_pets_come_back_healed_and_keep_their_levels() {
        let mut pet = VirtualPet::new("A", crate::virtualpet::PetLook::Girl);
        pet.gain_xp(500);
        let level = pet.level;
        pet.health = 0.0;
        pet.energy = 3.0;
        let back = Respawn { left: 0.0, pet, tint: Color::WHITE }.revived();
        assert_eq!(back.level, level);
        assert!(level > 1);
        assert_eq!(back.health, back.max_health());
        assert!(back.energy >= 40.0);
    }

    #[test]
    fn floor_spots_are_on_the_floor() {
        let shape = floor_shape(1);
        let map = shape.collision();
        assert!(is_walkable(entry_spot(), &map));
        assert!(is_walkable(stairs_spot(), &map));
    }
}
