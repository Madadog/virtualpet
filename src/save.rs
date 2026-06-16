//! Save/load to a RON file.
//!
//! The world's static shape (which rooms exist, their art and doors) comes from
//! the authored [`WorldDefs`] and is rebuilt every launch; the save only records
//! what is dynamic — where rooms ended up, the focused room, and the pets/items
//! and their stats. Everything is keyed by the stable [`RoomId`], so adding a
//! new room or moving an existing one never invalidates an old save: rooms the
//! save doesn't mention simply keep their solver-assigned position.

use std::fs;
use std::path::Path;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::room::{Room, RoomId, Rooms, WorldDefs, move_room, spawn_rooms};
use crate::virtualpet::VirtualPet;
use crate::{CarriableKind, spawn_character, spawn_item};

const SAVE_PATH: &str = "saves/world.ron";

pub struct SavePlugin;

impl Plugin for SavePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (save_on_key, reload_on_key, apply_load));
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct SaveData {
    pub current: u32,
    pub rooms: Vec<RoomSave>,
    pub pets: Vec<PetSave>,
    pub items: Vec<ItemSave>,
}

#[derive(Serialize, Deserialize)]
pub struct RoomSave {
    pub id: u32,
    pub center: [f32; 2],
}

#[derive(Serialize, Deserialize)]
pub struct PetSave {
    pub room: u32,
    pub pos: [f32; 2],
    pub color: [f32; 4],
    pub pet: VirtualPet,
}

#[derive(Serialize, Deserialize)]
pub struct ItemSave {
    pub room: u32,
    pub pos: [f32; 2],
    pub kind: CarriableKind,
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
        Ok(data) => Some(data),
        Err(err) => {
            warn!("failed to parse {SAVE_PATH}: {err}");
            None
        }
    }
}

/// F5: write the current world to disk. Pets and items store room-local
/// positions (they are children of their room), so they survive room moves.
fn save_on_key(
    key: Res<ButtonInput<KeyCode>>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    pets: Query<(&RoomId, &Transform, &Sprite, &VirtualPet)>,
    items: Query<(&RoomId, &Transform, &CarriableKind)>,
) {
    if !key.just_pressed(KeyCode::F5) {
        return;
    }
    let mut data = SaveData {
        current: rooms.current.0,
        ..default()
    };
    for room in &room_q {
        data.rooms.push(RoomSave {
            id: room.id.0,
            center: room.center.to_array(),
        });
    }
    for (id, transform, sprite, pet) in &pets {
        let c = sprite.color.to_srgba();
        data.pets.push(PetSave {
            room: id.0,
            pos: [transform.translation.x, transform.translation.y],
            color: [c.red, c.green, c.blue, c.alpha],
            pet: pet.clone(),
        });
    }
    for (id, transform, kind) in &items {
        data.items.push(ItemSave {
            room: id.0,
            pos: [transform.translation.x, transform.translation.y],
            kind: *kind,
        });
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

/// F9: reload from disk mid-session. Despawns the current rooms (and, via the
/// hierarchy, all their contents), rebuilds the static rooms, and queues the
/// dynamic state for [`apply_load`].
fn reload_on_key(
    key: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    world: Res<WorldDefs>,
    mut rooms: ResMut<Rooms>,
    existing: Query<Entity, With<Room>>,
) {
    if !key.just_pressed(KeyCode::F9) {
        return;
    }
    let Some(data) = read_save() else {
        return;
    };
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    let mut rebuilt = spawn_rooms(&mut commands, &asset_server, &world.defs, &world.links);
    rebuilt.current = RoomId(data.current);
    rebuilt.laid_out = true; // positions come from the save, not the solver
    *rooms = rebuilt;
    commands.insert_resource(PendingLoad(data));
    info!("reloaded world from {SAVE_PATH}");
}

/// Applies a [`PendingLoad`] once its rooms exist in the world: positions each
/// room from the save and respawns the saved pets and items as room children.
fn apply_load(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    pending: Option<Res<PendingLoad>>,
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
            );
        }
    }

    commands.remove_resource::<PendingLoad>();
    info!("world loaded");
}
