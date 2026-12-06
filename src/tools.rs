//! What the thing in hand does (see [`crate::inventory`] for the slots):
//!
//! - **Hand** (or an empty slot): pick up and drag items, select pets, go
//!   through doors.
//! - **Anything else** (food, plates, treadmills, the fish tank, broken
//!   plates, remains, gear): click the floor of an open room to put one down
//!   there; each uses one from the stack. Dragging one out of the inventory
//!   onto a floor does the same.
//! - **Gear**, clicked on a pet, is put on instead; what it replaces takes its
//!   place in hand (see [`crate::equip`]).
//! - **Trash**: click a pet or an item to throw it away. Everything thrown
//!   away lands in the Trash room ([`crate::ROOM_TRASH`]); throwing away
//!   something that's already there gets rid of it for good.
//!
//! Doors, dimmed rooms and the shop's shelf work the same whatever is in hand.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use bevy::sprite::Anchor;

use crate::behavior::{PLATE_FOOD, Plate};
use crate::depth::{ShadowCaster, YSort};
use crate::gear::Gear;
use crate::habits;
use crate::gold::{CoinArt, CoinRng, burst};
use crate::inventory::{BLOCKED_TINT, DragIcon, Inventory, Item, Lift, SlotDrag, SlotDropped, Tool};
use crate::unlock::UnlockedRooms;
use crate::room::{DimOverlay, Door, Room, RoomId, Rooms};
use crate::rts::{NavigationDestination, RtsController, SelectionIndicator, deselect};
use crate::shop::ShopSpot;
use crate::virtualpet::VirtualPet;
use crate::{Carriable, CarriableKind, CarriedByCursor, ROOM_TRASH, is_walkable, spawn_item};

/// Floor either side of a treadmill's spot, and the fish tank's, that must be
/// clear too.
const TREADMILL_FOOTPRINT: [Vec2; 3] = [Vec2::ZERO, Vec2::new(-24.0, 0.0), Vec2::new(24.0, 0.0)];
const TANK_FOOTPRINT: [Vec2; 3] = [Vec2::ZERO, Vec2::new(-14.0, 0.0), Vec2::new(14.0, 0.0)];
/// A wall panel stands across the floor, end to end.
const WALL_FOOTPRINT: [Vec2; 3] = [Vec2::ZERO, Vec2::new(-20.0, 0.0), Vec2::new(20.0, 0.0)];
/// A feeder, and the floor in front of it where it serves.
const FEEDER_FOOTPRINT: [Vec2; 4] =
    [Vec2::ZERO, Vec2::new(-10.0, 0.0), Vec2::new(10.0, 0.0), crate::feeder::SERVE];

pub struct ToolPlugin;

impl Plugin for ToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (place_held, drop_from_inventory, tint_slot_drag).after(crate::inventory::InventorySet),
        )
            .add_observer(trash_on_press);
    }
}

/// Things under the cursor that take a click themselves: any UI, doors,
/// dimmed rooms and the shop's spots.
pub(crate) type Busy = Or<(With<ComputedNode>, With<Door>, With<DimOverlay>, With<ShopSpot>)>;

pub(crate) fn pointer_busy(hover: &HoverMap, busy: &Query<(), Busy>) -> bool {
    hover.values().flat_map(|hits| hits.keys()).any(|e| busy.contains(*e))
}

pub(crate) fn hovering<F: bevy::ecs::query::QueryFilter>(hover: &HoverMap, these: &Query<(), F>) -> bool {
    hover.values().flat_map(|hits| hits.keys()).any(|e| these.contains(*e))
}

/// The floor around a thing's spot that must be clear for it to be put
/// down there; `None` for tools, which can't be.
pub fn footprint(item: Item) -> Option<&'static [Vec2]> {
    match item {
        Item::Hand | Item::Trash => None,
        Item::Treadmill => Some(&TREADMILL_FOOTPRINT),
        Item::FishTank => Some(&TANK_FOOTPRINT),
        Item::Feeder => Some(&FEEDER_FOOTPRINT),
        Item::Wall => Some(&WALL_FOOTPRINT),
        Item::Remains(..) => Some(&REMAINS_FOOTPRINT),
        Item::Food | Item::Plate | Item::Shard | Item::Gear(_) => Some(&[Vec2::ZERO]),
    }
}

/// Floor either side of remains, which lie across it.
const REMAINS_FOOTPRINT: [Vec2; 3] = [Vec2::ZERO, Vec2::new(-12.0, 0.0), Vec2::new(12.0, 0.0)];

/// Puts one `item` down in room `room_id` (entity `room`) at `at`
/// (room-local), as the thing it is in the world. Tools are left in hand.
pub fn put_down(commands: &mut Commands, room: Entity, assets: &AssetServer, room_id: RoomId, item: Item, at: Vec2) {
    match item {
        Item::Hand | Item::Trash => {}
        Item::Food => spawn_item(commands, room, assets, room_id, CarriableKind::Plate, at, PLATE_FOOD),
        Item::Plate => spawn_item(commands, room, assets, room_id, CarriableKind::Plate, at, 0.0),
        Item::Treadmill => spawn_item(commands, room, assets, room_id, CarriableKind::Treadmill, at, 0.0),
        Item::FishTank => spawn_item(commands, room, assets, room_id, CarriableKind::FishTank, at, 0.0),
        Item::Feeder => spawn_item(commands, room, assets, room_id, CarriableKind::Feeder, at, 0.0),
        Item::Wall => spawn_item(commands, room, assets, room_id, CarriableKind::Wall, at, 0.0),
        // Which piece it is goes by where it lands, for a mix.
        Item::Shard => habits::spawn_shard(commands, room, assets, room_id, at, (at.x + at.y).abs() as u32),
        Item::Remains(look, id) => habits::spawn_remains(commands, room, assets, room_id, at, look, id),
        Item::Gear(gear) => spawn_gear(commands, room, assets, room_id, at, gear),
    }
}

/// The parts of a thing in the world that say what it is in the inventory.
pub type Parts = (
    &'static CarriableKind,
    Option<&'static Plate>,
    Option<&'static habits::PlatePile>,
    Option<&'static habits::Remains>,
    Option<&'static GearItem>,
);

/// What a thing in the world is in the inventory, and how many: a plate with
/// any food left on it is food, an empty one plates, a pile all its plates.
pub fn stored(
    (kind, plate, pile, remains, gear): (&CarriableKind, Option<&Plate>, Option<&habits::PlatePile>, Option<&habits::Remains>, Option<&GearItem>),
) -> Option<(Item, u32)> {
    Some(match kind {
        CarriableKind::Plate if plate.is_some_and(|p| p.food > 0.0) => (Item::Food, 1),
        CarriableKind::Plate => (Item::Plate, 1),
        CarriableKind::PlatePile => (Item::Plate, pile.map_or(1, |p| p.count)),
        CarriableKind::Treadmill => (Item::Treadmill, 1),
        CarriableKind::FishTank => (Item::FishTank, 1),
        CarriableKind::Feeder => (Item::Feeder, 1),
        CarriableKind::Wall => (Item::Wall, 1),
        CarriableKind::Shard => (Item::Shard, 1),
        CarriableKind::Remains => {
            let r = remains?;
            (Item::Remains(r.look, r.id), 1)
        }
        CarriableKind::Gear => (Item::Gear(gear?.0), 1),
    })
}

/// A piece of gear lying on the floor.
#[derive(Component, Clone, Copy, Debug)]
pub struct GearItem(pub Gear);

/// Spawns `gear` lying on the floor at `at`.
pub fn spawn_gear(commands: &mut Commands, room: Entity, assets: &AssetServer, room_id: RoomId, at: Vec2, gear: Gear) {
    let icon = gear.icon();
    commands.spawn((
        Sprite { image: assets.load(icon.path), rect: icon.rect, ..default() },
        Anchor::BOTTOM_CENTER,
        Transform::from_translation(at.extend(0.5)),
        YSort::default(),
        ShadowCaster { width: (icon.size.x * 0.7) as u32 },
        Carriable { weight: 1 },
        Pickable::default(),
        CarriableKind::Gear,
        GearItem(gear),
        room_id,
        ChildOf(room),
    ));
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
fn cursor_world(windows: &Query<&Window>, camera: &Query<(&Camera, &GlobalTransform), With<crate::room::CameraController>>) -> Option<Vec2> {
    windows
        .single()
        .ok()
        .and_then(|w| w.cursor_position())
        .zip(camera.single().ok())
        .and_then(|(c, (cam, tf))| cam.viewport_to_world_2d(tf, c).ok())
}

/// The rooms, their maps and which are open: where things can be put down.
#[derive(SystemParam)]
pub(crate) struct Floors<'w, 's> {
    windows: Query<'w, 's, &'static Window>,
    camera: Query<'w, 's, (&'static Camera, &'static GlobalTransform), With<crate::room::CameraController>>,
    rooms: Res<'w, Rooms>,
    room_q: Query<'w, 's, &'static Room>,
    images: Res<'w, Assets<Image>>,
    unlocked: Res<'w, UnlockedRooms>,
}

impl Floors<'_, '_> {
    /// Where under the cursor `footprint` fits: room entity, room id, the
    /// spot in the room and in the world.
    pub(crate) fn under_cursor(&self, footprint: &[Vec2]) -> Option<(Entity, RoomId, Vec2, Vec2)> {
        let world = self.cursor()?;
        floor_at(world, footprint, &self.rooms, &self.room_q, &self.images, &self.unlocked)
            .map(|(e, room, local)| (e, room.id, local, room.center + local))
    }

    /// The cursor's position in the world.
    pub(crate) fn cursor(&self) -> Option<Vec2> {
        cursor_world(&self.windows, &self.camera)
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
    pets: Query<(), With<VirtualPet>>,
    floors: Floors,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
) {
    let Some(footprint) = footprint(tool.0) else {
        return;
    };
    if !mouse.just_pressed(MouseButton::Left) || pointer_busy(&hover, &busy) {
        return;
    }
    // Gear clicked on a pet is put on (see `equip`).
    if tool.0.gear().is_some() && hovering(&hover, &pets) {
        return;
    }
    let item = tool.0;
    let Some((entity, id, local, world)) = floors.under_cursor(footprint).filter(|_| inv.use_held()) else {
        play(&mut commands, &assets, "sfx/blocked.ogg");
        return;
    };
    put_down(&mut commands, entity, &assets, id, item, local);
    burst(&mut commands, &art, world, 0.35);
    play(&mut commands, &assets, "sfx/menu_select.ogg");
}

/// A slot dragged out of the inventory and let go over an open room's floor
/// puts one of what's in it down there.
fn drop_from_inventory(
    mut commands: Commands,
    mut dropped: MessageReader<SlotDropped>,
    mut inv: ResMut<Inventory>,
    hover: Res<HoverMap>,
    busy: Query<(), Busy>,
    pets: Query<(), With<VirtualPet>>,
    floors: Floors,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
) {
    for drop in dropped.read() {
        let Some(item) = inv.slots.get(drop.slot).copied().flatten().map(|s| s.item) else {
            continue;
        };
        let Some(footprint) = footprint(item) else {
            continue;
        };
        // Let go over the pet panel, or gear over a pet: that's `equip`'s.
        if pointer_busy(&hover, &busy) || (item.gear().is_some() && hovering(&hover, &pets)) {
            continue;
        }
        let Some((entity, id, local, world)) = floors.under_cursor(footprint) else {
            play(&mut commands, &assets, "sfx/blocked.ogg");
            continue;
        };
        inv.take_one(drop.slot);
        put_down(&mut commands, entity, &assets, id, item, local);
        burst(&mut commands, &art, world, 0.35);
        play(&mut commands, &assets, "sfx/menu_select.ogg");
    }
}

/// A slot dragged out of the inventory shows red over anywhere it can't be
/// let go: off any open room's floor (or, for gear, off a pet too).
fn tint_slot_drag(
    drag: Res<SlotDrag>,
    inv: Res<Inventory>,
    lift: Res<Lift>,
    hover: Res<HoverMap>,
    busy: Query<(), Busy>,
    pets: Query<(), With<VirtualPet>>,
    floors: Floors,
    mut icon: Query<&mut ImageNode, With<DragIcon>>,
) {
    let Ok(mut image) = icon.single_mut() else {
        return;
    };
    let item = drag.dragging().and_then(|i| inv.slots.get(i).copied().flatten()).map(|s| s.item);
    let ok = match item {
        None => true,
        // Over the bag it's moving slots; over other UI, it's the gear panel's.
        Some(_) if lift.hovered || pointer_busy(&hover, &busy) => true,
        Some(item) if item.gear().is_some() && hovering(&hover, &pets) => true,
        Some(item) => footprint(item).and_then(|f| floors.under_cursor(f)).is_some(),
    };
    let tint = if ok { Color::WHITE } else { BLOCKED_TINT };
    if image.color != tint {
        image.color = tint;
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
        (Or<(With<CarriableKind>, With<VirtualPet>)>, Without<CarriedByCursor>),
    >,
    mut controller: ResMut<RtsController>,
    children: Query<&Children>,
    indicators: Query<(), With<SelectionIndicator>>,
    mut unlocked: ResMut<UnlockedRooms>,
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
    // The trash room shows up the first time something lands in it.
    unlocked.0.insert(ROOM_TRASH);
    commands.entity(target).remove::<habits::Flung>().insert((
        ChildOf(trash),
        ROOM_TRASH,
        // Remains stay lying down.
        Transform { translation: spot.extend(tf.translation.z), ..*tf },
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
