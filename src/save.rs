//! Save/load to RON files, one per save slot.
//!
//! There are [`SLOTS`] slots the player saves to and loads from (see
//! [`crate::menu`]), `saves/slot<n>.ron`; the game being played belongs to
//! [`CurrentSlot`]. Scenario runs keep their saves (and settings) in a
//! folder of their own, `saves/scenario`, so they never touch the player's.
//! A save from before there were slots (`saves/world.ron`) reads as slot 1
//! until slot 1 is saved.
//!
//! The world's static shape (which rooms exist, their art and doors) comes from
//! the authored [`WorldDefs`] and is rebuilt every launch, and laid out again by
//! the (deterministic) solver; the save only records what is dynamic — the
//! focused room, which rooms are unlocked, gold, and the pets/items and their
//! stats. Everything is keyed by the stable [`RoomId`], so adding a new room
//! never invalidates an old save.
//!
//! Saving and loading are driven by the [`SaveRequest`] / [`LoadRequest`]
//! events (on the current slot), so they can be triggered by a keypress
//! (F5/F9), the menus or the automation scenarios — without faking input. A
//! [`NewGameRequest`] starts the world afresh.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::behavior::{PLATE_FOOD, Plate};
use crate::gold::{Coin, CoinArt, CoinState, Gold, spawn_coin};
use crate::inventory::Inventory;
use crate::room::{Room, RoomId, Rooms, WorldDefs, spawn_rooms};
use crate::unlock::UnlockedRooms;
use crate::habits::{self, Handled, PlatePile, Remains, Shard};

/// The parts of a saved item only some kinds have.
type ItemExtras = (
    Option<&'static PlatePile>,
    Option<&'static Shard>,
    Option<&'static Remains>,
    Option<&'static Handled>,
    Option<&'static crate::tools::GearItem>,
    Option<&'static habits::Flung>,
);
use crate::virtualpet::{PetLook, STAT_MAX, VirtualPet};
use crate::{
    BaseTint, CarriableKind, CarriedByCursor, DOG_POS, FISH_TANK_POS, GYM_TREADMILL_POS, PET_NAMES, ROOM_GYM,
    ROOM_HOME, ROOM_TRASH, spawn_character, spawn_item, starting_pet,
};

/// The slots the player can save to (1 to this).
pub const SLOTS: u8 = 3;
/// Where the one save went before there were slots.
const LEGACY_PATH: &str = "saves/world.ron";

/// Whether this is a scenario run, keeping its files apart.
static SCENARIO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Keeps this run's saves and settings apart from the player's (for
/// scenarios).
pub fn keep_apart() {
    SCENARIO.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The folder saves and settings go in.
pub fn save_dir() -> &'static str {
    if SCENARIO.load(std::sync::atomic::Ordering::Relaxed) { "saves/scenario" } else { "saves" }
}

/// The slot the game being played is saved to and loaded from.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct CurrentSlot(pub u8);

impl Default for CurrentSlot {
    fn default() -> Self {
        Self(1)
    }
}

/// The file a slot is saved to.
pub fn slot_path(slot: u8) -> PathBuf {
    PathBuf::from(format!("{}/slot{slot}.ron", save_dir()))
}

/// The file a slot is read from: its own, or for slot 1 with none yet, the
/// save from before slots.
fn read_path(slot: u8) -> Option<PathBuf> {
    let own = slot_path(slot);
    if own.exists() {
        Some(own)
    } else if slot == 1 && save_dir() == "saves" && Path::new(LEGACY_PATH).exists() {
        Some(PathBuf::from(LEGACY_PATH))
    } else {
        None
    }
}

/// Format version written into new saves; older saves are upgraded by
/// [`migrate`] when read.
/// - 0: original format (no `version` field).
/// - 1: the home fish tank is an item, no longer painted into the background.
/// - 2: rooms are locked until bought; the treadmill moved to the new gym.
/// - 3: pets have energy instead of hunger and sleep, stats run to 100 instead
///   of 10, pets have looks, and there's a dog and a Trash room.
/// - 4: the player's inventory is saved (older saves start with a new game's).
const SAVE_VERSION: u32 = 4;

/// Version-2 stats ran from 0 to 10.
const OLD_STAT_SCALE: f32 = 10.0;

/// The rooms open in saves from before locking (the start room and the
/// outside), plus what's needed to reach them now: the gym, and the hallway
/// that leads outside.
const PRE_LOCK_ROOMS: [u32; 4] = [0, 1, 2, 3];

/// Pets this close to a treadmill were running on it; migration takes them
/// along when it moves the treadmill.
const ON_TREADMILL: f32 = 28.0;

/// Fired to write the world to disk.
#[derive(Event)]
pub struct SaveRequest;

/// Fired to reload the world from disk mid-session.
#[derive(Event)]
pub struct LoadRequest;

/// Fired to throw the world away and start a new game in the current slot
/// (its file is only replaced once the new game is saved).
#[derive(Event)]
pub struct NewGameRequest;

pub struct SavePlugin;

impl Plugin for SavePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CurrentSlot>()
            .add_observer(on_save_request)
            .add_observer(on_load_request)
            .add_observer(on_new_game)
            .add_systems(Update, ((save_keys, load_keys).run_if(crate::menu::menu_closed), apply_load));
    }
}

#[derive(Serialize, Deserialize, Default, PartialEq, Debug)]
pub struct SaveData {
    /// Format version (see [`SAVE_VERSION`]); absent, and so 0, in old saves.
    #[serde(default)]
    pub version: u32,
    pub current: u32,
    /// Player currency. `#[serde(default)]` keeps pre-economy saves loadable.
    #[serde(default)]
    pub gold: f32,
    /// Unlocked rooms. Absent in saves from before locking (see [`migrate`]).
    #[serde(default)]
    pub unlocked: Vec<u32>,
    /// Room positions, written by saves before version 2. The layout is solved
    /// afresh on every load, so these are no longer read or written.
    #[serde(default, skip_serializing)]
    pub rooms: Vec<RoomSave>,
    pub pets: Vec<PetSave>,
    pub items: Vec<ItemSave>,
    /// Coins lying around uncollected. Absent in older saves.
    #[serde(default)]
    pub coins: Vec<CoinSave>,
    /// The player's slots. Absent in saves from before version 4, which get a
    /// new game's.
    #[serde(default)]
    pub inventory: Option<Inventory>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct CoinSave {
    pub room: u32,
    /// Room-local floor position.
    pub pos: [f32; 2],
    pub value: f32,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct RoomSave {
    pub id: u32,
    pub center: [f32; 2],
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct PetSave {
    pub room: u32,
    pub pos: [f32; 2],
    pub color: [f32; 4],
    pub pet: VirtualPet,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct ItemSave {
    pub room: u32,
    pub pos: [f32; 2],
    pub kind: CarriableKind,
    /// Food left on a plate (ignored by other kinds). Defaults to a full plate so
    /// pre-economy saves restore a stocked plate rather than an empty one.
    #[serde(default = "default_food")]
    pub food: f32,
    /// Plates in a pile, or which shard it is.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u32,
    /// Whose remains these are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<PetLook>,
    /// The gear, if it's gear lying about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gear: Option<crate::gear::Gear>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn default_food() -> f32 {
    PLATE_FOOD
}

/// Holds a loaded save between the frame it is requested and the frame the rooms
/// are ready to receive it (see [`apply_load`]).
#[derive(Resource)]
pub struct PendingLoad(pub SaveData);

pub fn save_exists(slot: u8) -> bool {
    read_path(slot).is_some()
}

pub fn read_save(slot: u8) -> Option<SaveData> {
    let path = read_path(slot)?;
    let text = fs::read_to_string(&path).ok()?;
    match ron::from_str(&text) {
        Ok(mut data) => {
            migrate(&mut data);
            Some(data)
        }
        Err(err) => {
            warn!("failed to parse {}: {err}", path.display());
            None
        }
    }
}

/// What a slot holds, for the menus to show.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotInfo {
    /// The pets, and their levels.
    pub pets: Vec<(String, u32)>,
    pub gold: f32,
    /// When it was saved, if the file says.
    pub saved: Option<SystemTime>,
}

/// What's saved in `slot`, if anything (and readable).
pub fn slot_info(slot: u8) -> Option<SlotInfo> {
    let data = read_save(slot)?;
    let saved = read_path(slot).and_then(|p| fs::metadata(p).ok()).and_then(|m| m.modified().ok());
    Some(SlotInfo { pets: data.pets.iter().map(|p| (p.pet.name.clone(), p.pet.level)).collect(), gold: data.gold, saved })
}

/// The player's slot saved most recently, if any is.
pub fn latest_slot() -> Option<u8> {
    (1..=SLOTS)
        .filter_map(|s| read_path(s).map(|p| (s, fs::metadata(p).and_then(|m| m.modified()).ok())))
        .max_by_key(|(_, t)| *t)
        .map(|(s, _)| s)
}

/// How long ago `then` was, roughly, in words.
pub fn ago(then: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(then).map_or(0, |d| d.as_secs());
    match secs {
        0..60 => "just now".to_string(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86400 => format!("{} h ago", secs / 3600),
        86400..172800 => "yesterday".to_string(),
        _ => format!("{} days ago", secs / 86400),
    }
}

/// Upgrades a save written by an older version of the game to [`SAVE_VERSION`].
fn migrate(data: &mut SaveData) {
    if data.version < 1 && !data.items.iter().any(|i| i.kind == CarriableKind::FishTank) {
        // The tank used to be part of the home's background art, so every old
        // save "had" one there.
        data.items.push(ItemSave {
            room: ROOM_HOME.0,
            pos: FISH_TANK_POS.to_array(),
            kind: CarriableKind::FishTank,
            food: 0.0,
            count: 0,
            look: None,
            gear: None,
        });
    }
    if data.version < 2 {
        data.unlocked = PRE_LOCK_ROOMS.to_vec();
        // The treadmill (and whoever was running on it) moves from the start
        // room to the gym.
        let mut slot = 0.0;
        for i in 0..data.items.len() {
            let item = &data.items[i];
            if item.room != ROOM_HOME.0 || item.kind != CarriableKind::Treadmill {
                continue;
            }
            let (from, to) = (Vec2::from(item.pos), GYM_TREADMILL_POS + Vec2::new(-70.0 * slot, 0.0));
            slot += 1.0;
            for pet in data.pets.iter_mut().filter(|p| p.room == ROOM_HOME.0) {
                let at = Vec2::from(pet.pos);
                if at.distance(from) <= ON_TREADMILL {
                    pet.room = ROOM_GYM.0;
                    pet.pos = (to + at - from).to_array();
                }
            }
            let item = &mut data.items[i];
            item.room = ROOM_GYM.0;
            item.pos = to.to_array();
        }
        if !data.unlocked.contains(&data.current) {
            data.current = ROOM_HOME.0;
        }
    }
    if data.version < 3 {
        // Pets take the looks in order, in the plain art (old saves tinted
        // them), with stats on the new scale.
        for (i, p) in data.pets.iter_mut().enumerate() {
            p.pet.look = PetLook::nth(i);
            p.pet.health = (p.pet.health * OLD_STAT_SCALE).min(STAT_MAX);
            p.pet.happiness = (p.pet.happiness * OLD_STAT_SCALE).min(STAT_MAX);
            p.color = [1.0; 4];
        }
        // Biscuit the dog arrived with this version.
        if !data.pets.iter().any(|p| p.pet.look == PetLook::Retriever) {
            let n = PET_NAMES.len() - 1;
            data.pets.push(PetSave {
                room: ROOM_HOME.0,
                pos: DOG_POS.to_array(),
                color: [1.0; 4],
                pet: starting_pet(n),
            });
        }
        if !data.unlocked.contains(&ROOM_TRASH.0) {
            data.unlocked.push(ROOM_TRASH.0);
        }
    }
    data.version = SAVE_VERSION;
}

fn save_keys(key: Res<ButtonInput<KeyCode>>, mut commands: Commands) {
    if key.just_pressed(KeyCode::F5) {
        commands.trigger(SaveRequest);
    }
}

fn load_keys(key: Res<ButtonInput<KeyCode>>, mut commands: Commands) {
    if key.just_pressed(KeyCode::F9) {
        commands.trigger(LoadRequest);
    }
}

/// Writes the current world to disk. Pets and items store room-local positions
/// (they are children of their room), so they survive room moves.
fn on_save_request(
    _trigger: On<SaveRequest>,
    slot: Res<CurrentSlot>,
    rooms: Res<Rooms>,
    gold: Res<Gold>,
    unlocked: Res<UnlockedRooms>,
    inventory: Res<Inventory>,
    pets: Query<(&RoomId, &Transform, &BaseTint, &VirtualPet)>,
    items: Query<(&RoomId, &Transform, &CarriableKind, Option<&Plate>, Option<&CarriedByCursor>, ItemExtras)>,
    coins: Query<(&RoomId, &Coin)>,
    tower: Option<Res<crate::tower::Tower>>,
) {
    let mut data = SaveData {
        version: SAVE_VERSION,
        current: rooms.current.0,
        gold: gold.0,
        inventory: Some(inventory.clone()),
        ..default()
    };
    data.unlocked = unlocked.0.iter().map(|id| id.0).collect();
    data.unlocked.sort_unstable();
    for (id, transform, base, pet) in &pets {
        // Store the authored colour, not any momentary tint.
        let c = base.0.to_srgba();
        data.pets.push(PetSave {
            room: id.0,
            pos: [transform.translation.x, transform.translation.y],
            color: [c.red, c.green, c.blue, c.alpha],
            pet: pet.clone(),
        });
    }
    // Pets on their way home from the tower are saved home already.
    for back in tower.iter().flat_map(|t| t.respawns.iter()) {
        let c = back.tint.to_srgba();
        data.pets.push(PetSave {
            room: ROOM_HOME.0,
            pos: crate::tower::RESPAWN_SPOT.to_array(),
            color: [c.red, c.green, c.blue, c.alpha],
            pet: back.revived(),
        });
    }
    for (id, transform, kind, plate, carried, (pile, shard, remains, handled, gear, flung)) in &items {
        // An item mid-drag is saved where it was picked up, not in the air;
        // one in a pet's hands or flying, where it was or will be lying.
        let pos = carried.map_or(transform.translation.truncate(), |c| c.origin);
        let pos = handled.map_or(pos, |h| h.rest);
        let pos = flung.map_or(pos, |f| f.ground);
        data.items.push(ItemSave {
            room: id.0,
            pos: pos.to_array(),
            kind: *kind,
            food: plate.map_or(0.0, |p| p.food),
            count: pile.map(|p| p.count).or(shard.map(|s| s.0)).or(remains.map(|r| r.id)).unwrap_or(0),
            look: remains.map(|r| r.look),
            gear: gear.map(|g| g.0),
        });
    }
    for (id, coin) in &coins {
        match coin.state {
            // Already on its way into the HUD: it's as good as banked.
            CoinState::Collected { .. } => data.gold += coin.value,
            // Mid-air or in the magnet's grip: saved lying on the floor below.
            _ => data.coins.push(CoinSave { room: id.0, pos: coin.ground.to_array(), value: coin.value }),
        }
    }
    let path = slot_path(slot.0);
    match ron::ser::to_string_pretty(&data, ron::ser::PrettyConfig::default()) {
        Ok(text) => {
            if let Err(err) = fs::create_dir_all(save_dir()).and_then(|_| fs::write(&path, text)) {
                warn!("failed to write {}: {err}", path.display());
            } else {
                info!("saved world to {}", path.display());
            }
        }
        Err(err) => warn!("failed to serialize save: {err}"),
    }
}

/// Reloads from disk mid-session: despawns the current rooms (and, via the
/// hierarchy, all their contents), rebuilds the static rooms, and queues the
/// dynamic state for [`apply_load`].
fn on_load_request(
    _trigger: On<LoadRequest>,
    slot: Res<CurrentSlot>,
    mut commands: Commands,
    mut clear: ClearWorld,
) {
    let Some(data) = read_save(slot.0) else {
        return;
    };
    let mut rebuilt = clear.rebuild(&mut commands);
    rebuilt.current = RoomId(data.current);
    *clear.rooms = rebuilt;
    commands.insert_resource(PendingLoad(data));
    info!("reloading world from slot {}", slot.0);
}

/// Starts the world afresh, as the game first starts: every room with its
/// authored contents, the starting rooms open, no gold, a new inventory.
fn on_new_game(
    _trigger: On<NewGameRequest>,
    mut commands: Commands,
    mut clear: ClearWorld,
    mut gold: ResMut<Gold>,
    mut unlocked: ResMut<UnlockedRooms>,
    mut inventory: ResMut<Inventory>,
) {
    let mut rebuilt = clear.rebuild(&mut commands);
    for def in &clear.world.defs {
        if let (Some(populate), Some(&room)) = (def.populate, rebuilt.by_id.get(&def.id)) {
            populate(&mut commands, &clear.asset_server, room, def.id);
        }
    }
    rebuilt.current = ROOM_HOME;
    *clear.rooms = rebuilt;
    gold.0 = 0.0;
    *unlocked = UnlockedRooms::starting(&clear.world.defs);
    *inventory = Inventory::default();
    commands.remove_resource::<PendingLoad>();
    info!("new game");
}

/// What has to go before the world's loaded or started afresh.
#[derive(bevy::ecs::system::SystemParam)]
struct ClearWorld<'w, 's> {
    asset_server: Res<'w, AssetServer>,
    images: ResMut<'w, Assets<Image>>,
    world: Res<'w, WorldDefs>,
    rooms: ResMut<'w, Rooms>,
    tower: Option<ResMut<'w, crate::tower::Tower>>,
    cursor: Option<ResMut<'w, crate::Cursor>>,
    selection: Option<ResMut<'w, crate::rts::RtsController>>,
    existing: Query<'w, 's, Entity, With<Room>>,
    coins: Query<'w, 's, (Entity, &'static Coin)>,
    cams: Query<'w, 's, &'static mut crate::room::CameraController>,
}

impl ClearWorld<'_, '_> {
    /// Takes the rooms down (and, via the hierarchy, all their contents) and
    /// puts up new empty ones, forgetting whatever was about the old ones.
    fn rebuild(&mut self, commands: &mut Commands) -> Rooms {
        for entity in &self.existing {
            commands.entity(entity).despawn();
        }
        // Room contents go with their rooms, but coins flying to the HUD have
        // left their room; they'd bank gold on top of the loaded amount.
        for (entity, coin) in &self.coins {
            if matches!(coin.state, CoinState::Collected { .. }) {
                commands.entity(entity).despawn();
            }
        }
        // Nobody's in the tower, or on their way home from it, any more;
        // nothing's in hand or selected.
        if let Some(tower) = self.tower.as_mut() {
            **tower = crate::tower::Tower::default();
        }
        if let Some(cursor) = self.cursor.as_mut() {
            cursor.carrying = None;
        }
        if let Some(selection) = self.selection.as_mut() {
            selection.selected_entity = None;
        }
        // The view goes to the room the game's in.
        for mut cam in &mut self.cams {
            cam.overview = false;
            cam.settle = true;
        }
        spawn_rooms(commands, &self.asset_server, &mut self.images, &self.world.defs, &self.world.links)
    }
}

/// Applies a [`PendingLoad`] once its rooms exist in the world: respawns the
/// saved pets, items and coins as room children (in room-local space, so it
/// doesn't matter whether the rooms have been laid out yet) and restores gold
/// and the unlocked rooms.
fn apply_load(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    coin_art: Res<CoinArt>,
    pending: Option<Res<PendingLoad>>,
    mut gold: ResMut<Gold>,
    mut unlocked: ResMut<UnlockedRooms>,
    mut inventory: ResMut<Inventory>,
    mut rooms: ResMut<Rooms>,
    room_q: Query<&Room>,
    world: Res<WorldDefs>,
) {
    let Some(pending) = pending else {
        return;
    };
    let data = &pending.0;

    // Wait until the room entities exist and are queryable.
    if rooms.by_id.is_empty() || !rooms.by_id.values().all(|&e| room_q.get(e).is_ok()) {
        return;
    }

    unlocked.0 = data.unlocked.iter().map(|&id| RoomId(id)).collect();
    unlocked.open_dependents(&world.defs);
    // The start room is always open.
    unlocked.0.insert(ROOM_HOME);
    if !unlocked.contains(rooms.current) {
        rooms.current = ROOM_HOME;
    }
    for p in &data.pets {
        if let Some(&room) = rooms.by_id.get(&RoomId(p.room)) {
            let color = Color::srgba(p.color[0], p.color[1], p.color[2], p.color[3]);
            spawn_character(
                &mut commands,
                room,
                &asset_server,
                RoomId(p.room),
                p.pet.clone(),
                Vec2::from(p.pos),
                color,
            );
        }
    }
    for item in &data.items {
        let Some(&room) = rooms.by_id.get(&RoomId(item.room)) else {
            continue;
        };
        let (id, at) = (RoomId(item.room), Vec2::from(item.pos));
        match item.kind {
            CarriableKind::PlatePile => habits::spawn_pile(&mut commands, room, &asset_server, id, at, item.count),
            CarriableKind::Shard => habits::spawn_shard(&mut commands, room, &asset_server, id, at, item.count),
            CarriableKind::Remains => {
                let look = item.look.unwrap_or_default();
                habits::spawn_remains(&mut commands, room, &asset_server, id, at, look, item.count)
            }
            CarriableKind::Gear => match item.gear {
                Some(gear) => crate::tools::spawn_gear(&mut commands, room, &asset_server, id, at, gear),
                None => {}
            },
            kind => spawn_item(&mut commands, room, &asset_server, id, kind, at, item.food),
        }
    }
    for c in &data.coins {
        if let Some(&room) = rooms.by_id.get(&RoomId(c.room)) {
            let coin = Coin::resting(c.value, Vec2::from(c.pos));
            spawn_coin(&mut commands, &coin_art, room, RoomId(c.room), coin);
        }
    }
    gold.0 = data.gold;
    *inventory = data.inventory.clone().unwrap_or_default();
    inventory.repair();

    commands.remove_resource::<PendingLoad>();
    info!("world loaded");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ROOM_HALL;

    #[test]
    fn save_round_trips_through_ron() {
        let data = SaveData {
            version: SAVE_VERSION,
            current: 1,
            gold: 42.0,
            unlocked: vec![0, 2],
            rooms: vec![],
            pets: vec![PetSave {
                room: 0,
                pos: [1.0, 2.0],
                color: [0.1, 0.2, 0.3, 1.0],
                pet: VirtualPet::new("Pochi", PetLook::Bob),
            }],
            coins: vec![CoinSave { room: 0, pos: [-20.0, -60.0], value: 5.0 }],
            inventory: Some(Inventory::default()),
            items: vec![
                ItemSave { room: 0, pos: [0.0, -7.0], kind: CarriableKind::Plate, food: 3.5, count: 0, look: None, gear: None },
                ItemSave { room: 0, pos: [40.0, -50.0], kind: CarriableKind::Treadmill, food: 0.0, count: 0, look: None, gear: None },
                ItemSave { room: 0, pos: [-6.0, -40.5], kind: CarriableKind::FishTank, food: 0.0, count: 0, look: None, gear: None },
            ],
        };
        let text = ron::ser::to_string_pretty(&data, ron::ser::PrettyConfig::default()).unwrap();
        let back: SaveData = ron::from_str(&text).unwrap();
        assert_eq!(data, back);

        // A pre-economy save (no `gold`/`food` fields) still loads, defaulting
        // gold to 0 and plates to full.
        let legacy = "(current:0,rooms:[],pets:[],items:[(room:0,pos:(0.0,0.0),kind:Plate)])";
        let parsed: SaveData = ron::from_str(legacy).unwrap();
        assert_eq!(parsed.gold, 0.0);
        assert_eq!(parsed.items[0].food, PLATE_FOOD);
        assert_eq!(parsed.version, 0);
        assert!(parsed.coins.is_empty());
        assert_eq!(parsed.inventory, None, "old saves get a new game's inventory");
    }

    #[test]
    fn migration_restores_fish_tank_once() {
        // A version-0 save gets the tank that used to be in the background art.
        let mut old: SaveData = ron::from_str("(current:0,rooms:[],pets:[],items:[])").unwrap();
        migrate(&mut old);
        assert_eq!(old.version, SAVE_VERSION);
        let tanks: Vec<_> = old.items.iter().filter(|i| i.kind == CarriableKind::FishTank).collect();
        assert_eq!(tanks.len(), 1);
        assert_eq!(tanks[0].room, ROOM_HOME.0);
        assert_eq!(tanks[0].pos, FISH_TANK_POS.to_array());

        // Migrating again (or a current save) adds nothing — the player may
        // have moved the tank, or even put it in another room.
        migrate(&mut old);
        let mut current = SaveData { version: SAVE_VERSION, ..default() };
        migrate(&mut current);
        assert_eq!(old.items.len(), 1);
        assert!(current.items.is_empty());
    }

    #[test]
    fn migration_moves_the_treadmill_and_its_runner_to_the_gym() {
        let pet = |pos: [f32; 2]| PetSave {
            room: ROOM_HOME.0,
            pos,
            color: [1.0; 4],
            pet: VirtualPet::new("Pet", PetLook::Girl),
        };
        // A version-1 save (with room positions, which are ignored now).
        let mut old = SaveData {
            version: 1,
            current: 1,
            rooms: vec![RoomSave { id: 0, center: [0.0, 0.0] }],
            pets: vec![pet([40.0, -50.0]), pet([-30.0, -55.0])],
            items: vec![
                ItemSave { room: 0, pos: [40.0, -50.0], kind: CarriableKind::Treadmill, food: 0.0, count: 0, look: None, gear: None },
                ItemSave { room: 0, pos: [0.0, -70.0], kind: CarriableKind::Plate, food: 8.0, count: 0, look: None, gear: None },
            ],
            ..default()
        };
        migrate(&mut old);
        assert_eq!(old.items[0].room, ROOM_GYM.0);
        assert_eq!(old.items[0].pos, GYM_TREADMILL_POS.to_array());
        assert_eq!(old.items[1].room, ROOM_HOME.0, "the plate stays home");
        // The runner went along, standing on it; the other pet stayed.
        assert_eq!((old.pets[0].room, old.pets[0].pos), (ROOM_GYM.0, GYM_TREADMILL_POS.to_array()));
        assert_eq!(old.pets[1].room, ROOM_HOME.0);
        // Everything the player could reach is open, and a way outside.
        for id in [ROOM_HOME, ROOM_GYM, ROOM_HALL, RoomId(1)] {
            assert!(old.unlocked.contains(&id.0), "{id:?} locked");
        }
        assert_eq!(old.current, 1);
        // Room positions aren't written any more.
        let text = ron::ser::to_string(&old).unwrap();
        assert!(!text.contains("rooms"), "{text}");
    }

    #[test]
    fn migration_gives_pets_looks_new_stats_and_a_dog() {
        let old = "(version:2,current:0,unlocked:[0,1,2,3],pets:[\
            (room:0,pos:(1.0,2.0),color:(0.5,0.4,0.3,1.0),pet:(name:\"Pochi\",age:1.0,max_age:3600.0,health:9.0,happiness:4.0,hunger:3.0,sleep:7.0)),\
            (room:2,pos:(3.0,4.0),color:(1.0,1.0,1.0,1.0),pet:(name:\"Tama\",age:1.0,max_age:3600.0,health:12.0,happiness:6.0,hunger:3.0,sleep:7.0))],items:[])";
        let mut data: SaveData = ron::from_str(old).unwrap();
        migrate(&mut data);
        assert_eq!(data.version, SAVE_VERSION);
        let looks: Vec<_> = data.pets.iter().map(|p| p.pet.look).collect();
        assert_eq!(looks, [PetLook::Girl, PetLook::Bob, PetLook::Retriever]);
        assert_eq!(data.pets[0].pet.health, 90.0);
        assert_eq!(data.pets[0].pet.happiness, 40.0);
        assert_eq!(data.pets[1].pet.health, STAT_MAX);
        assert_eq!(data.pets[0].pet.energy, STAT_MAX);
        assert_eq!(data.pets[0].color, [1.0; 4]);
        assert_eq!(data.pets[2].room, ROOM_HOME.0);
        assert!(data.unlocked.contains(&ROOM_TRASH.0));

        // A save that already has a dog doesn't get another.
        migrate(&mut data);
        assert_eq!(data.pets.len(), 3);
    }
}
