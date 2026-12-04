//! Save/load to a RON file.
//!
//! The world's static shape (which rooms exist, their art and doors) comes from
//! the authored [`WorldDefs`] and is rebuilt every launch; the save only records
//! what is dynamic — where rooms ended up, the focused room, and the pets/items
//! and their stats. Everything is keyed by the stable [`RoomId`], so adding a
//! new room or moving an existing one never invalidates an old save: rooms the
//! save doesn't mention simply keep their solver-assigned position.
//!
//! Saving and loading are driven by the [`SaveRequest`] / [`LoadRequest`]
//! events, so they can be triggered by a keypress (F5/F9) or by the automation
//! scenarios — without faking input.

use std::fs;
use std::path::Path;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::behavior::{PLATE_FOOD, Plate};
use crate::gold::{Coin, CoinArt, CoinState, Gold, spawn_coin};
use crate::room::{Room, RoomId, Rooms, WorldDefs, move_room, spawn_rooms};
use crate::virtualpet::VirtualPet;
use crate::{
    BaseTint, CarriableKind, CarriedByCursor, FISH_TANK_POS, ROOM_HOME, spawn_character,
    spawn_item,
};

const SAVE_PATH: &str = "saves/world.ron";

/// Format version written into new saves; older saves are upgraded by
/// [`migrate`] when read.
/// - 0: original format (no `version` field).
/// - 1: the home fish tank is an item, no longer painted into the background.
const SAVE_VERSION: u32 = 1;

/// Fired to write the world to disk.
#[derive(Event)]
pub struct SaveRequest;

/// Fired to reload the world from disk mid-session.
#[derive(Event)]
pub struct LoadRequest;

pub struct SavePlugin;

impl Plugin for SavePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_save_request)
            .add_observer(on_load_request)
            .add_systems(Update, (save_keys, load_keys, apply_load));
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
    pub rooms: Vec<RoomSave>,
    pub pets: Vec<PetSave>,
    pub items: Vec<ItemSave>,
    /// Coins lying around uncollected. Absent in older saves.
    #[serde(default)]
    pub coins: Vec<CoinSave>,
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
}

fn default_food() -> f32 {
    PLATE_FOOD
}

/// Holds a loaded save between the frame it is requested and the frame the rooms
/// are ready to receive it (see [`apply_load`]).
#[derive(Resource)]
pub struct PendingLoad(pub SaveData);

pub fn save_exists() -> bool {
    Path::new(SAVE_PATH).exists()
}

pub fn read_save() -> Option<SaveData> {
    let text = fs::read_to_string(SAVE_PATH).ok()?;
    match ron::from_str(&text) {
        Ok(mut data) => {
            migrate(&mut data);
            Some(data)
        }
        Err(err) => {
            warn!("failed to parse {SAVE_PATH}: {err}");
            None
        }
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
        });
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
    rooms: Res<Rooms>,
    gold: Res<Gold>,
    room_q: Query<&Room>,
    pets: Query<(&RoomId, &Transform, &BaseTint, &VirtualPet)>,
    items: Query<(&RoomId, &Transform, &CarriableKind, Option<&Plate>, Option<&CarriedByCursor>)>,
    coins: Query<(&RoomId, &Coin)>,
) {
    let mut data = SaveData {
        version: SAVE_VERSION,
        current: rooms.current.0,
        gold: gold.0,
        ..default()
    };
    for room in &room_q {
        data.rooms.push(RoomSave {
            id: room.id.0,
            center: room.center.to_array(),
        });
    }
    for (id, transform, base, pet) in &pets {
        // Store the authored colour, not the momentary hunger tint.
        let c = base.0.to_srgba();
        data.pets.push(PetSave {
            room: id.0,
            pos: [transform.translation.x, transform.translation.y],
            color: [c.red, c.green, c.blue, c.alpha],
            pet: pet.clone(),
        });
    }
    for (id, transform, kind, plate, carried) in &items {
        // An item mid-drag is saved where it was picked up, not in the air.
        let pos = carried.map_or(transform.translation.truncate(), |c| c.origin);
        data.items.push(ItemSave {
            room: id.0,
            pos: pos.to_array(),
            kind: *kind,
            food: plate.map_or(0.0, |p| p.food),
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
    match ron::ser::to_string_pretty(&data, ron::ser::PrettyConfig::default()) {
        Ok(text) => {
            if let Err(err) = fs::create_dir_all("saves").and_then(|_| fs::write(SAVE_PATH, text)) {
                warn!("failed to write {SAVE_PATH}: {err}");
            } else {
                info!("saved world to {SAVE_PATH}");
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
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    world: Res<WorldDefs>,
    mut rooms: ResMut<Rooms>,
    existing: Query<Entity, With<Room>>,
    coins: Query<(Entity, &Coin)>,
) {
    let Some(data) = read_save() else {
        return;
    };
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    // Room contents go with their rooms, but coins flying to the HUD have left
    // their room; they'd bank gold on top of the loaded amount.
    for (entity, coin) in &coins {
        if matches!(coin.state, CoinState::Collected { .. }) {
            commands.entity(entity).despawn();
        }
    }
    let mut rebuilt = spawn_rooms(&mut commands, &asset_server, &world.defs, &world.links);
    rebuilt.current = RoomId(data.current);
    rebuilt.laid_out = true; // positions come from the save, not the solver
    *rooms = rebuilt;
    commands.insert_resource(PendingLoad(data));
    info!("reloading world from {SAVE_PATH}");
}

/// Applies a [`PendingLoad`] once its rooms exist in the world: positions each
/// room from the save and respawns the saved pets and items as room children.
fn apply_load(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    coin_art: Res<CoinArt>,
    pending: Option<Res<PendingLoad>>,
    mut gold: ResMut<Gold>,
    rooms: Res<Rooms>,
    mut room_q: Query<(&mut Room, &mut Transform)>,
) {
    let Some(pending) = pending else {
        return;
    };
    let data = &pending.0;

    // Wait until every saved room's entity exists and is queryable.
    let ready = data.rooms.iter().all(|r| {
        rooms
            .by_id
            .get(&RoomId(r.id))
            .is_some_and(|&e| room_q.get(e).is_ok())
    });
    if !ready {
        return;
    }

    for r in &data.rooms {
        if let Some(&entity) = rooms.by_id.get(&RoomId(r.id)) {
            if let Ok((mut room, mut transform)) = room_q.get_mut(entity) {
                move_room(&mut room, &mut transform, Vec2::from(r.center));
            }
        }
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
        if let Some(&room) = rooms.by_id.get(&RoomId(item.room)) {
            spawn_item(
                &mut commands,
                room,
                &asset_server,
                RoomId(item.room),
                item.kind,
                Vec2::from(item.pos),
                item.food,
            );
        }
    }
    for c in &data.coins {
        if let Some(&room) = rooms.by_id.get(&RoomId(c.room)) {
            let coin = Coin::resting(c.value, Vec2::from(c.pos));
            spawn_coin(&mut commands, &coin_art, room, RoomId(c.room), coin);
        }
    }
    gold.0 = data.gold;

    commands.remove_resource::<PendingLoad>();
    info!("world loaded");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_round_trips_through_ron() {
        let data = SaveData {
            version: SAVE_VERSION,
            current: 1,
            gold: 42.0,
            rooms: vec![
                RoomSave { id: 0, center: [10.0, -5.0] },
                RoomSave { id: 1, center: [300.0, 0.0] },
            ],
            pets: vec![PetSave {
                room: 0,
                pos: [1.0, 2.0],
                color: [0.1, 0.2, 0.3, 1.0],
                pet: VirtualPet::new("Pochi".to_string()),
            }],
            coins: vec![CoinSave { room: 0, pos: [-20.0, -60.0], value: 5.0 }],
            items: vec![
                ItemSave { room: 0, pos: [0.0, -7.0], kind: CarriableKind::Plate, food: 3.5 },
                ItemSave { room: 0, pos: [40.0, -50.0], kind: CarriableKind::Treadmill, food: 0.0 },
                ItemSave { room: 0, pos: [-6.0, -40.5], kind: CarriableKind::FishTank, food: 0.0 },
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
}
