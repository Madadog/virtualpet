//! What the thing in hand does (see [`crate::inventory`] for the slots):
//!
//! - **Hand** (or an empty slot): pick up and drag items, select pets, go
//!   through doors.
//! - **Food**, **plates**, **treadmills** and the **fish tank**: click the
//!   floor of an open room to put one down there; each uses one from the
//!   stack. Dragging one out of the inventory onto a floor does the same.
//! - **Gear**: click a pet to put it on; what it replaces takes its place in
//!   hand (see [`crate::equip`]).
//! - **Trash**: click a pet or an item to throw it away. Everything thrown
//!   away lands in the Trash room ([`crate::ROOM_TRASH`]); throwing away
//!   something that's already there gets rid of it for good.
//!
//! Doors, dimmed rooms and the shop's shelf work the same whatever is in hand.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use crate::behavior::PLATE_FOOD;
use crate::gold::{CoinArt, CoinRng, burst};
use crate::inventory::{Inventory, Item, SlotDropped, Tool};
use crate::unlock::UnlockedRooms;
use crate::room::{DimOverlay, Door, Room, RoomId, Rooms};
use crate::rts::{NavigationDestination, RtsController, SelectionIndicator, deselect};
use crate::shop::ShopSpot;
use crate::virtualpet::VirtualPet;
use crate::{CarriableKind, CarriedByCursor, ROOM_TRASH, is_walkable, spawn_item};

/// Floor either side of a treadmill's spot, and the fish tank's, that must be
/// clear too.
const TREADMILL_FOOTPRINT: [Vec2; 3] = [Vec2::ZERO, Vec2::new(-24.0, 0.0), Vec2::new(24.0, 0.0)];
const TANK_FOOTPRINT: [Vec2; 3] = [Vec2::ZERO, Vec2::new(-14.0, 0.0), Vec2::new(14.0, 0.0)];

pub struct ToolPlugin;

impl Plugin for ToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (place_held, drop_from_inventory).after(crate::inventory::InventorySet))
            .add_observer(trash_on_press);
    }
}

/// Things under the cursor that take a click themselves: any UI, doors,
/// dimmed rooms and the shop's spots.
type Busy = Or<(With<ComputedNode>, With<Door>, With<DimOverlay>, With<ShopSpot>)>;

fn pointer_busy(hover: &HoverMap, busy: &Query<(), Busy>) -> bool {
    hover.values().flat_map(|hits| hits.keys()).any(|e| busy.contains(*e))
}

/// What a thing from the inventory becomes when put down: its kind, the food
/// on it, and the floor around its spot that must be clear too.
pub fn placed(item: Item) -> Option<(CarriableKind, f32, &'static [Vec2])> {
    match item {
        Item::Food => Some((CarriableKind::Plate, PLATE_FOOD, &[Vec2::ZERO])),
        Item::Plate => Some((CarriableKind::Plate, 0.0, &[Vec2::ZERO])),
        Item::Treadmill => Some((CarriableKind::Treadmill, 0.0, &TREADMILL_FOOTPRINT)),
        Item::FishTank => Some((CarriableKind::FishTank, 0.0, &TANK_FOOTPRINT)),
        Item::Hand | Item::Trash | Item::Gear(_) => None,
    }
}

/// What a thing in the world becomes in the inventory: a plate with any food
/// left on it is food, an empty one (or a pile of them) plates. Shards and
/// remains don't go in.
pub fn stored(kind: CarriableKind, food: f32) -> Option<Item> {
    match kind {
        CarriableKind::Plate if food > 0.0 => Some(Item::Food),
        CarriableKind::Plate | CarriableKind::PlatePile => Some(Item::Plate),
        CarriableKind::Treadmill => Some(Item::Treadmill),
        CarriableKind::FishTank => Some(Item::FishTank),
        CarriableKind::Shard | CarriableKind::Remains => None,
    }
}

/// The open room (not a tower floor) whose floor is at `world`, with room
/// for `footprint` there: the room's entity, the room, and the spot in it.
pub fn floor_at<'a>(
    world: Vec2,
    footprint: &[Vec2],
    rooms: &Rooms,
    room_q: &'a Query<&Room>,
    images: &Assets<Image>,
    unlocked: &UnlockedRooms,
) -> Option<(Entity, &'a Room, Vec2)> {
    rooms.by_id.iter().find_map(|(id, &e)| {
        if !unlocked.contains(*id) || crate::tower::floor_of(*id).is_some() {
            return None;
        }
        let room = room_q.get(e).ok()?;
        let local = (world - room.center).round();
        let map = images.get(&room.collision)?;
        footprint.iter().all(|d| is_walkable(local + *d, map)).then_some((e, room, local))
    })
}

/// The cursor's position in the world.
fn cursor_world(windows: &Query<&Window>, camera: &Query<(&Camera, &GlobalTransform)>) -> Option<Vec2> {
    windows
        .single()
        .ok()
        .and_then(|w| w.cursor_position())
        .zip(camera.single().ok())
        .and_then(|(c, (cam, tf))| cam.viewport_to_world_2d(tf, c).ok())
}

/// The rooms, their maps and which are open: where things can be put down.
#[derive(SystemParam)]
struct Floors<'w, 's> {
    windows: Query<'w, 's, &'static Window>,
    camera: Query<'w, 's, (&'static Camera, &'static GlobalTransform)>,
    rooms: Res<'w, Rooms>,
    room_q: Query<'w, 's, &'static Room>,
    images: Res<'w, Assets<Image>>,
    unlocked: Res<'w, UnlockedRooms>,
}

impl Floors<'_, '_> {
    /// Where under the cursor `footprint` fits: room entity, room id, the
    /// spot in the room and in the world.
    fn under_cursor(&self, footprint: &[Vec2]) -> Option<(Entity, RoomId, Vec2, Vec2)> {
        let world = cursor_world(&self.windows, &self.camera)?;
        floor_at(world, footprint, &self.rooms, &self.room_q, &self.images, &self.unlocked)
            .map(|(e, room, local)| (e, room.id, local, world))
    }
}

/// With something to put down in hand, a click on the floor of an open room
/// puts one down there.
fn place_held(
    mut commands: Commands,
    mut inv: ResMut<Inventory>,
    tool: Res<Tool>,
    mouse: Res<ButtonInput<MouseButton>>,
    hover: Res<HoverMap>,
    busy: Query<(), Busy>,
    floors: Floors,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
) {
    let Some((kind, food, footprint)) = placed(tool.0) else {
        return;
    };
    if !mouse.just_pressed(MouseButton::Left) || pointer_busy(&hover, &busy) {
        return;
    }
    let Some((entity, id, local, world)) = floors.under_cursor(footprint).filter(|_| inv.use_held()) else {
        play(&mut commands, &assets, "sfx/blocked.ogg");
        return;
    };
    spawn_item(&mut commands, entity, &assets, id, kind, local, food);
    burst(&mut commands, &art, world, 0.35);
    play(&mut commands, &assets, "sfx/menu_select.ogg");
}

/// A slot dragged out of the inventory and let go over an open room's floor
/// puts one of what's in it down there.
fn drop_from_inventory(
    mut commands: Commands,
    mut dropped: MessageReader<SlotDropped>,
    mut inv: ResMut<Inventory>,
    floors: Floors,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
) {
    for drop in dropped.read() {
        let Some(item) = inv.slots.get(drop.slot).copied().flatten().map(|s| s.item) else {
            continue;
        };
        let Some((kind, food, footprint)) = placed(item) else {
            continue;
        };
        let Some((entity, id, local, world)) = floors.under_cursor(footprint) else {
            play(&mut commands, &assets, "sfx/blocked.ogg");
            continue;
        };
        inv.take_one(drop.slot);
        spawn_item(&mut commands, entity, &assets, id, kind, local, food);
        burst(&mut commands, &art, world, 0.35);
        play(&mut commands, &assets, "sfx/menu_select.ogg");
    }
}

/// With the trash tool, a click on a pet or an item throws it away.
fn trash_on_press(
    press: On<PointerPress>,
    mut commands: Commands,
    tool: Res<Tool>,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
    mut rng: ResMut<CoinRng>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    things: Query<
        (&RoomId, &Transform, &GlobalTransform),
        // Shards are swept up where they are (see `habits`).
        (Or<(With<CarriableKind>, With<VirtualPet>)>, Without<CarriedByCursor>, Without<crate::habits::Shard>),
    >,
    mut controller: ResMut<RtsController>,
    children: Query<&Children>,
    indicators: Query<(), With<SelectionIndicator>>,
) {
    if press.button != PointerButton::Primary || tool.0 != Item::Trash {
        return;
    }
    let target = press.entity;
    let Ok((room_id, tf, global)) = things.get(target) else {
        return;
    };
    let at = global.translation().truncate();
    if *room_id == ROOM_TRASH {
        // Already in the trash: gone for good.
        if controller.selected_entity == Some(target) {
            deselect(&mut commands, &mut controller, &children, &indicators);
        }
        commands.entity(target).despawn();
        burst(&mut commands, &art, at, 0.6);
        play(&mut commands, &assets, "sfx/crush.ogg");
        return;
    }
    let Some((&trash, room)) = rooms.by_id.get(&ROOM_TRASH).and_then(|e| room_q.get(*e).ok().map(|r| (e, r)))
    else {
        return;
    };
    let spot = trash_spot(room, images.get(&room.collision), &mut rng);
    commands.entity(target).insert((
        ChildOf(trash),
        ROOM_TRASH,
        Transform::from_translation(spot.extend(tf.translation.z)),
        // Pets stop whatever they were walking to.
        NavigationDestination(None),
    ));
    burst(&mut commands, &art, at, 0.6);
    burst(&mut commands, &art, room.center + spot, 0.6);
    play(&mut commands, &assets, "sfx/take.ogg");
}

/// Floor around a landing spot that must be clear too, so wide things (the
/// dog, the treadmill) land whole on the floor rather than in a wall.
const LANDING_ROOM: [Vec2; 4] =
    [Vec2::new(-24.0, 0.0), Vec2::new(24.0, 0.0), Vec2::new(0.0, -6.0), Vec2::new(0.0, 10.0)];

/// A random spot on the floor of the trash room (room-local).
fn trash_spot(room: &Room, map: Option<&Image>, rng: &mut CoinRng) -> Vec2 {
    let half = room.half_size;
    for _ in 0..128 {
        let p = Vec2::new(rng.range(-half.x, half.x), rng.range(-half.y, half.y)).round();
        if map.is_some_and(|m| is_walkable(p, m) && LANDING_ROOM.iter().all(|d| is_walkable(p + *d, m))) {
            return p;
        }
    }
    // No map yet: the middle of the floor's front half.
    Vec2::new(0.0, -half.y * 0.6)
}

fn play(commands: &mut Commands, assets: &AssetServer, sound: &'static str) {
    commands.spawn((AudioPlayer::new(assets.load(sound)), PlaybackSettings::DESPAWN));
}
