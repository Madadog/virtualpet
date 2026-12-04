//! What the thing in hand does (see [`crate::inventory`] for the slots):
//!
//! - **Hand** (or an empty slot): pick up and drag items, select pets, go
//!   through doors.
//! - **Food** and **Treadmill**: click the floor of the current room to put
//!   one down there; each uses one from the stack.
//! - **Gear**: click a pet to put it on; what it replaces takes its place in
//!   hand (see [`crate::equip`]).
//! - **Trash**: click a pet or an item to throw it away. Everything thrown
//!   away lands in the Trash room ([`crate::ROOM_TRASH`]); throwing away
//!   something that's already there gets rid of it for good.
//!
//! Doors, dimmed rooms and the shop's shelf work the same whatever is in hand.

use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use crate::behavior::PLATE_FOOD;
use crate::gold::{CoinArt, CoinRng, burst};
use crate::inventory::{Inventory, Item, Tool};
use crate::room::{DimOverlay, Door, Room, RoomId, Rooms};
use crate::rts::{NavigationDestination, RtsController, SelectionIndicator, deselect};
use crate::shop::ShopSpot;
use crate::virtualpet::VirtualPet;
use crate::{CarriableKind, CarriedByCursor, ROOM_TRASH, is_walkable, spawn_item};

/// Floor either side of a treadmill's spot that must be clear too.
const TREADMILL_FOOTPRINT: [Vec2; 3] = [Vec2::ZERO, Vec2::new(-24.0, 0.0), Vec2::new(24.0, 0.0)];

pub struct ToolPlugin;

impl Plugin for ToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, place_held.after(crate::inventory::InventorySet))
            .add_observer(trash_on_press);
    }
}

/// Things under the cursor that take a click themselves: any UI, doors,
/// dimmed rooms and the shop's spots.
type Busy = Or<(With<ComputedNode>, With<Door>, With<DimOverlay>, With<ShopSpot>)>;

fn pointer_busy(hover: &HoverMap, busy: &Query<(), Busy>) -> bool {
    hover.values().flat_map(|hits| hits.keys()).any(|e| busy.contains(*e))
}

/// With food or a treadmill in hand, a click on the floor of the current room
/// puts one down there.
fn place_held(
    mut commands: Commands,
    mut inv: ResMut<Inventory>,
    tool: Res<Tool>,
    mouse: Res<ButtonInput<MouseButton>>,
    hover: Res<HoverMap>,
    busy: Query<(), Busy>,
    windows: Query<&Window>,
    camera: Query<(&Camera, &GlobalTransform)>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
) {
    let (kind, footprint): (_, &[Vec2]) = match tool.0 {
        Item::Food => (CarriableKind::Plate, &[Vec2::ZERO]),
        Item::Treadmill => (CarriableKind::Treadmill, &TREADMILL_FOOTPRINT),
        Item::Hand | Item::Trash | Item::Gear(_) => return,
    };
    if !mouse.just_pressed(MouseButton::Left) || pointer_busy(&hover, &busy) {
        return;
    }
    let Some(world) = windows
        .single()
        .ok()
        .and_then(|w| w.cursor_position())
        .zip(camera.single().ok())
        .and_then(|(c, (cam, tf))| cam.viewport_to_world_2d(tf, c).ok())
    else {
        return;
    };
    let Some((&entity, room)) =
        rooms.by_id.get(&rooms.current).and_then(|e| room_q.get(*e).ok().map(|r| (e, r)))
    else {
        return;
    };
    let local = (world - room.center).round();
    let fits = images.get(&room.collision).is_some_and(|map| footprint.iter().all(|d| is_walkable(local + *d, map)));
    if !fits || !inv.use_held() {
        play(&mut commands, &assets, "sfx/blocked.ogg");
        return;
    }
    let food = if kind == CarriableKind::Plate { PLATE_FOOD } else { 0.0 };
    spawn_item(&mut commands, entity, &assets, room.id, kind, local, food);
    burst(&mut commands, &art, world, 0.35);
    play(&mut commands, &assets, "sfx/menu_select.ogg");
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
        (Or<(With<CarriableKind>, With<VirtualPet>)>, Without<CarriedByCursor>),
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
