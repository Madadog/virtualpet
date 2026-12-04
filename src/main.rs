use animation::{AnimationIndex, SpriteAnimation, SpriteAnimator, tick_animations};
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::WindowResolution;
use serde::{Deserialize, Serialize};

use crate::room::{
    CameraController, DoorLink, RoomDef, RoomId, RoomPlugin, Rooms, Wall, WorldDefs, spawn_rooms,
};
use crate::rts::{NavigationDestination, RtsController, RtsPlugin, Selectable};
use crate::automation::{Action, AutomationActive, ScenarioPlugin, ScreenshotPlugin};
use crate::behavior::{
    BeltFrames, EconomyPlugin, FoodPellets, PLATE_FOOD, PetActivity, Plate, Treadmill, pet_behavior,
    seek_food,
};
use crate::fish::{FRONT_Z, FishPlugin, fish_bundle};
use crate::gold::GoldPlugin;
use crate::outline::OutlinePlugin;
use crate::save::SavePlugin;
use crate::virtualpet::VirtualPet;

mod animation;
mod automation;
mod behavior;
mod fish;
mod gold;
mod layout;
mod outline;
mod room;
mod rts;
mod save;
mod stage;
mod talksim;
mod virtualpet;

/// Stable room ids. Authored as constants so the numbers never shift — adding a
/// room here can't change an existing one, which keeps saved worlds valid.
const ROOM_HOME: RoomId = RoomId(0);
const ROOM_OUTSIDE: RoomId = RoomId(1);

/// Where the home's fish tank stands (room-local, base of the tank). It used to
/// be painted into the background; save migration also uses this spot.
pub(crate) const FISH_TANK_POS: Vec2 = Vec2::new(-6.0, -40.5);

fn main() {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins
            .set(ImagePlugin::default_nearest())
            .set(WindowPlugin {
                primary_window: Some(Window {
                    resolution: WindowResolution::new(640, 480).with_scale_factor_override(1.0),
                    title: String::from("Welcome to Virtual Pet!"),
                    ..default()
                }),
                ..default()
            }),
        MeshPickingPlugin,
        RtsPlugin,
        RoomPlugin,
        SavePlugin,
        ScreenshotPlugin,
        EconomyPlugin,
        GoldPlugin,
        OutlinePlugin,
        FishPlugin,
    ))
    .insert_resource(ClearColor(Color::srgb(0.9, 0.9, 0.9)))
    .insert_resource(Cursor {
        carrying: None,
        max_weight: 5,
    })
    .add_systems(Startup, setup)
    .add_systems(Update, update_pet_visuals)
    .add_systems(Update, (handle_click, (carry_follow_cursor, carry_release).chain()))
    .add_systems(
        FixedUpdate,
        // seek_food sets destinations; movement consumes them; pet_behavior then
        // acts on where pets ended up (eating/running) and animate_walk reflects it.
        (seek_food, sprite_movement, pet_behavior, animate_walk, tick_animations).chain(),
    )
    .add_observer(testevent)
    .add_observer(carry_on_press);

    // `VP_SCENARIO=<name>` runs a scripted scenario (screenshots to /tmp/vp) then exits.
    if let Ok(name) = std::env::var("VP_SCENARIO") {
        app.add_plugins(ScenarioPlugin {
            actions: scenario(&name),
        });
    }

    app.run();
}

/// Scripted scenarios for visual verification, e.g. `VP_SCENARIO=rooms`.
fn scenario(name: &str) -> Vec<Action> {
    match name {
        "rooms" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::Shot("01_home"),
            Action::ClickDoor(ROOM_HOME),
            Action::Wait(40),
            Action::Shot("02_outside"),
            Action::Save,
            Action::Wait(10),
            Action::Load,
            Action::Wait(60),
            Action::Shot("03_loaded"),
            Action::Wait(15),
            Action::Exit,
        ],
        // Home scene exercising the new mechanics: a hungry pet walks to the
        // plate and eats while another runs the treadmill for gold.
        "economy" => vec![
            Action::WaitReady,
            Action::Wait(90),
            Action::Shot("10_economy"),
            Action::Wait(15),
            Action::Exit,
        ],
        // Go outside through the door, then click the dimmed home to go back.
        "focus" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::ClickDoor(ROOM_HOME),
            Action::Wait(40),
            Action::Shot("30_outside_focused"),
            Action::CursorTo(ROOM_HOME, Vec2::new(60.0, 0.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(2),
            Action::MouseUp,
            Action::Wait(40),
            Action::Shot("31_home_refocused"),
            Action::Wait(5),
            Action::Exit,
        ],
        // Tama runs and the treadmill flings coins off the back of the belt;
        // the cursor then sweeps over them and they fly into the HUD.
        "gold" => vec![
            Action::WaitReady,
            // Park the cursor on the wall, out of magnet range of the coins.
            Action::CursorTo(ROOM_HOME, Vec2::new(-100.0, 70.0)),
            Action::Wait(300),
            Action::Shot("40_coins"),
            Action::CursorTo(ROOM_HOME, Vec2::new(0.0, -52.0)),
            Action::Wait(4),
            Action::Shot("41_collecting"),
            Action::Wait(6),
            Action::Shot("42_flying"),
            Action::CursorTo(ROOM_HOME, Vec2::new(-25.0, -60.0)),
            Action::Wait(4),
            Action::Shot("43_more"),
            Action::CursorTo(ROOM_HOME, Vec2::new(-60.0, -75.0)),
            Action::Wait(60),
            Action::Shot("44_banked"),
            Action::Wait(5),
            Action::Exit,
        ],
        // The fish swimming around its tank, a few seconds apart.
        "fish" => vec![
            Action::WaitReady,
            Action::Wait(30),
            Action::Shot("60_fish"),
            Action::Wait(45),
            Action::Shot("61_fish"),
            Action::Wait(45),
            Action::Shot("62_fish"),
            Action::Wait(45),
            Action::Shot("63_fish"),
            Action::Wait(5),
            Action::Exit,
        ],
        // Outlines: select Tama, hover the fish tank, then hold the plate.
        "outline" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::CursorTo(ROOM_HOME, Vec2::new(40.0, -25.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(2),
            Action::MouseUp,
            Action::CursorToItem(CarriableKind::FishTank, Vec2::new(10.0, 32.0)),
            Action::Wait(4),
            Action::Shot("50_selected_and_hover"),
            Action::CursorToItem(CarriableKind::Plate, Vec2::new(-6.0, 0.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(-70.0, -60.0)),
            Action::Wait(4),
            Action::Shot("51_holding_plate"),
            Action::MouseUp,
            Action::Wait(5),
            Action::Exit,
        ],
        // Drag-and-drop: pull the treadmill out from under Tama (she stops
        // running), hold the fish tank over the wall (tinted; released there it
        // snaps back), then set the tank down on the floor.
        "drag" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::Shot("20_before_drag"),
            Action::CursorToItem(CarriableKind::Treadmill, Vec2::new(-10.0, -5.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(-90.0, -55.0)),
            Action::Wait(3),
            Action::Shot("21_dragging_treadmill"),
            Action::MouseUp,
            Action::Wait(10),
            // Grab the tank by its glass, above Pochi's head.
            Action::CursorToItem(CarriableKind::FishTank, Vec2::new(10.0, 32.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(60.0, 40.0)),
            Action::Wait(3),
            Action::Shot("22_tank_over_wall"),
            Action::MouseUp,
            Action::Wait(10),
            Action::Shot("23_tank_snapped_back"),
            Action::CursorToItem(CarriableKind::FishTank, Vec2::new(10.0, 32.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(75.0, -45.0)),
            Action::Wait(3),
            Action::MouseUp,
            Action::Wait(10),
            Action::Shot("24_tank_moved"),
            Action::Wait(5),
            Action::Exit,
        ],
        _ => vec![
            Action::WaitReady,
            Action::Wait(20),
            Action::Shot("scene"),
            Action::Wait(10),
            Action::Exit,
        ],
    }
}

#[derive(Clone, Debug, Resource)]
pub struct Cursor {
    pub carrying: Option<Entity>,
    pub max_weight: usize,
}

/// On the item currently being dragged by the cursor (see [`carry_on_press`]).
#[derive(Clone, Debug, Component)]
pub struct CarriedByCursor {
    /// The item's resting `z`, restored when it is set down.
    pub ground_z: f32,
    /// Room-local spot it was lifted from. Releasing it somewhere it can't stand
    /// (a wall, outside the room) puts it back here.
    pub origin: Vec2,
    /// Item position minus cursor position at pickup (room-local), so the item
    /// keeps its grip point instead of jumping its anchor onto the cursor.
    pub grab_offset: Vec2,
    /// Sprite colour before pickup. The item is tinted while hovering over a spot
    /// it can't be dropped on; this restores it.
    pub color: Color,
}

#[derive(Clone, Debug, Component)]
pub struct Carriable {
    pub weight: usize,
}

/// Identifies a saved object so it can be respawned from a save (see
/// [`spawn_item`]). Every kind can be dragged around by the player.
#[derive(Clone, Copy, Debug, PartialEq, Component, Serialize, Deserialize)]
pub enum CarriableKind {
    Plate,
    Treadmill,
    FishTank,
}

/// A pet's authored (un-tinted) sprite colour. Hunger temporarily reddens the
/// displayed colour (see [`update_pet_visuals`]); keeping the base here lets that
/// tint be recomputed cleanly each frame instead of compounding, and lets saves
/// store the real colour rather than a momentary hunger tint.
#[derive(Clone, Copy, Debug, Component)]
pub struct BaseTint(pub Color);

#[derive(Clone, Debug, Component)]
struct Hitbox {
    pub size: Vec2,
}
impl Hitbox {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            size: Vec2::new(x, y),
        }
    }
}

/// Authored rooms: art, collision, and the entities each contains.
fn world_rooms() -> Vec<RoomDef> {
    vec![
        RoomDef {
            id: ROOM_HOME,
            background: "bg/room1.png",
            collision: "bg/room1_collision.png",
            populate: Some(populate_home),
        },
        RoomDef {
            id: ROOM_OUTSIDE,
            background: "bg/outside.png",
            collision: "bg/outside_collision.png",
            populate: Some(populate_outside),
        },
    ]
}

/// Authored door links. Anchors are the room-local centre of the door sprite;
/// the solver pulls linked doors together, so the home's right-wall door ends up
/// next to the outside's left-wall door.
///
/// Placing a door: the slanted side-wall door's bottom edge runs parallel to the
/// floor's diagonal edge, so pick its centre to sit just above that line. A
/// back-wall door's bottom sits on the line where the back wall meets the floor
/// (in `room1.png` that puts its centre at `y = -8.0`). Half-pixel centres keep the art on the room's
/// pixel grid (odd-sized sprites in even-sized rooms and vice versa).
fn world_links() -> Vec<DoorLink> {
    vec![DoorLink {
        a: ROOM_HOME,
        a_anchor: Vec2::new(102.5, -29.0),
        a_wall: Wall::Right,
        b: ROOM_OUTSIDE,
        b_anchor: Vec2::new(-91.0, -33.5),
        b_wall: Wall::Left,
    }]
}

fn populate_home(commands: &mut Commands, asset_server: &AssetServer, room: Entity, id: RoomId) {
    // Pochi starts hungry, so she heads straight for the plate and eats.
    let mut pochi = VirtualPet::new("Pochi".to_string());
    pochi.hunger = 9.0;
    spawn_character(commands, room, asset_server, id, pochi, Vec2::new(-30.0, -55.0), Color::srgb(0.6, 0.8, 1.0));
    // Tama stands on the treadmill, running for gold.
    let treadmill = Vec2::new(40.0, -50.0);
    spawn_item(commands, room, asset_server, id, CarriableKind::Treadmill, treadmill, 0.0);
    spawn_character(
        commands,
        room,
        asset_server,
        id,
        VirtualPet::new("Tama".to_string()),
        treadmill,
        Color::srgb(1.0, 0.8, 0.6),
    );
    spawn_item(commands, room, asset_server, id, CarriableKind::Plate, Vec2::new(0.0, -70.0), PLATE_FOOD);
    spawn_item(commands, room, asset_server, id, CarriableKind::FishTank, FISH_TANK_POS, 0.0);
}

fn populate_outside(commands: &mut Commands, asset_server: &AssetServer, room: Entity, id: RoomId) {
    spawn_character(
        commands,
        room,
        asset_server,
        id,
        VirtualPet::new("Mochi".to_string()),
        Vec2::new(0.0, -40.0),
        Color::srgb(0.8, 1.0, 0.7),
    );
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    automation: Option<Res<AutomationActive>>,
) {
    let auto = automation.is_some();

    commands.spawn((
        Camera2d,
        CameraController {
            offset: Vec2::ZERO,
            scale: 0.5,
        },
    ));

    let defs = world_rooms();
    let links = world_links();
    let mut rooms = spawn_rooms(&mut commands, &asset_server, &defs, &links);

    // A readable save takes over the world; otherwise start a fresh game by
    // populating each room with its authored entities. Scenario runs always
    // start fresh (ignoring any save on disk) so they are deterministic.
    let loaded = if auto {
        None
    } else if save::save_exists() {
        save::read_save()
    } else {
        None
    };
    if let Some(data) = loaded {
        rooms.current = RoomId(data.current);
        rooms.laid_out = true; // positions come from the save, not the solver
        commands.insert_resource(save::PendingLoad(data));
    } else {
        for def in &defs {
            if let (Some(populate), Some(&room)) = (def.populate, rooms.by_id.get(&def.id)) {
                populate(&mut commands, &asset_server, room, def.id);
            }
        }
    }

    commands.insert_resource(rooms);
    commands.insert_resource(WorldDefs { defs, links });

    // The welcome textbox covers the play area; hide it during scenario captures.
    if !auto {
        commands.spawn(textbox(&asset_server));
    }
}

/// Spawns a selectable character as a child of `room`, positioned in room-local
/// space, with idle/walking animations. Used both for a new game and to restore
/// a saved pet (hence the [`VirtualPet`] and `tint` are passed in).
pub(crate) fn spawn_character(
    commands: &mut Commands,
    room: Entity,
    asset_server: &AssetServer,
    room_id: RoomId,
    pet: VirtualPet,
    local_pos: Vec2,
    tint: Color,
) {
    commands.spawn((
        Sprite {
            color: tint,
            ..default()
        },
        BaseTint(tint),
        PetActivity::default(),
        Anchor(Vec2::new(0.0, -0.5)),
        Transform::from_xyz(local_pos.x, local_pos.y, 1.0),
        NavigationDestination(None),
        Selectable,
        // Sprites are not pickable unless they carry `Pickable`; without this the
        // click/hover observers never fire.
        Pickable::default(),
        SpriteAnimator::new(vec![
            SpriteAnimation::new(
                0.5,
                vec![
                    asset_server.load("obj/girl_idle1.png"),
                    asset_server.load("obj/girl_idle2.png"),
                ],
            ),
            SpriteAnimation::new(
                0.3,
                vec![
                    asset_server.load("obj/girl_walk1.png"),
                    asset_server.load("obj/girl_walk2.png"),
                ],
            ),
        ]),
        pet,
        room_id,
        ChildOf(room),
    ));
}

/// Belt animation frames in `obj/treadmill_<n>.png`.
const TREADMILL_FRAMES: usize = 3;
/// Where the runner stands in the 64x52 treadmill art: the centre of pixel
/// column 31, on the bottom edge of belt row 39 (12px up from the bottom).
const TREADMILL_ANCHOR: Vec2 = Vec2::new(31.5 / 64.0 - 0.5, 12.0 / 52.0 - 0.5);

/// Spawns a carriable item as a child of `room` at a room-local position.
/// `food` only matters for a plate.
pub(crate) fn spawn_item(
    commands: &mut Commands,
    room: Entity,
    asset_server: &AssetServer,
    room_id: RoomId,
    kind: CarriableKind,
    local_pos: Vec2,
    food: f32,
) {
    match kind {
        CarriableKind::Plate => {
            commands.spawn((
                Sprite {
                    image: asset_server.load("obj/plate.png"),
                    ..default()
                },
                Transform::from_xyz(local_pos.x, local_pos.y, 0.5),
                Carriable { weight: 1 },
                // Carriables must be `Pickable` to receive the click that lifts them.
                Pickable::default(),
                Hitbox::new(10.0, 10.0),
                CarriableKind::Plate,
                Plate { food },
                room_id,
                ChildOf(room),
                children![(
                    Sprite {
                        image: asset_server.load("obj/food_pellets.png"),
                        ..default()
                    },
                    Transform::from_xyz(0.0, 0.0, 0.5),
                    // Marked so it can be hidden once the plate is eaten empty.
                    FoodPellets,
                )],
            ));
        }
        CarriableKind::Treadmill => {
            // Pets standing on it run for gold (see `behavior::pet_behavior`).
            // Its position is the runner's spot on the belt. The near handrail
            // is repeated on a child layer above the pets, so a runner is drawn
            // between the two rails.
            let frames: Vec<Handle<Image>> = (0..TREADMILL_FRAMES)
                .map(|i| asset_server.load(format!("obj/treadmill_{i}.png")))
                .collect();
            commands.spawn((
                Sprite::from_image(frames[0].clone()),
                Anchor(TREADMILL_ANCHOR),
                Transform::from_xyz(local_pos.x, local_pos.y, 0.4),
                Carriable { weight: 3 },
                Pickable::default(),
                Treadmill::default(),
                BeltFrames::new(frames),
                CarriableKind::Treadmill,
                room_id,
                ChildOf(room),
                children![(
                    Sprite::from_image(asset_server.load("obj/treadmill_front.png")),
                    Anchor(TREADMILL_ANCHOR),
                    // 0.4 + 0.7 puts the rail just above pets (z 1.0).
                    Transform::from_xyz(0.0, 0.0, 0.7),
                )],
            ));
        }
        CarriableKind::FishTank => {
            // Anchored at its base, so its position is where it stands on the
            // floor — that's the point checked when it is set down. A fish
            // swims inside, behind the plants and rock of the front layer.
            commands.spawn((
                Sprite::from_image(asset_server.load("obj/fish_tank.png")),
                Anchor::BOTTOM_CENTER,
                Transform::from_xyz(local_pos.x, local_pos.y, 0.45),
                Carriable { weight: 4 },
                Pickable::default(),
                CarriableKind::FishTank,
                room_id,
                ChildOf(room),
                children![
                    fish_bundle(asset_server, local_pos),
                    (
                        Sprite::from_image(asset_server.load("obj/fish_tank_front.png")),
                        Anchor::BOTTOM_CENTER,
                        Transform::from_xyz(0.0, 0.0, FRONT_Z),
                    ),
                ],
            ));
        }
    }
}

/// Returns whether `pos` (room-local) lies on a walkable (opaque) pixel of the
/// collision map. The map is centered on the room origin like the background;
/// local `+y` is up while image `+y` is down. Points outside the map are not
/// walkable.
fn is_walkable(pos: Vec2, collision: &Image) -> bool {
    let w = collision.width() as f32;
    let h = collision.height() as f32;
    let px = pos.x + w / 2.0;
    let py = h / 2.0 - pos.y;
    if px < 0.0 || py < 0.0 || px >= w || py >= h {
        return false;
    }
    match collision.get_color_at(px as u32, py as u32) {
        Ok(color) => color.alpha() > 0.1,
        Err(_) => false,
    }
}

fn sprite_movement(
    time: Res<Time>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    mut movers: Query<(&mut Transform, &mut NavigationDestination, &RoomId)>,
) {
    for (mut transform, mut target, room_id) in &mut movers {
        let Some(dest) = target.0 else {
            continue;
        };
        let current = transform.translation.truncate();
        if current.distance_squared(dest) < 1.0 {
            target.0 = None;
            continue;
        }
        let next = current.move_towards(dest, 75. * time.delta_secs());
        // Movement happens in the room's local space; the room's collision map is
        // centered on that origin too. Stay on walkable pixels: try the full
        // step, then slide along a single axis, and stop only if both are
        // blocked. While the map is still loading, movement is free.
        let map = rooms
            .by_id
            .get(room_id)
            .and_then(|e| room_q.get(*e).ok())
            .and_then(|r| images.get(&r.collision));
        let resolved = match map {
            None => Some(next),
            Some(map) if is_walkable(next, map) => Some(next),
            Some(map) if is_walkable(Vec2::new(next.x, current.y), map) => {
                Some(Vec2::new(next.x, current.y))
            }
            Some(map) if is_walkable(Vec2::new(current.x, next.y), map) => {
                Some(Vec2::new(current.x, next.y))
            }
            Some(_) => None,
        };
        match resolved {
            Some(pos) => {
                transform.translation.x = pos.x;
                transform.translation.y = pos.y;
            }
            None => target.0 = None,
        }
    }
}

fn animate_walk(
    mut sprite_position: Query<(
        &Transform,
        &NavigationDestination,
        &PetActivity,
        &mut SpriteAnimator,
    )>,
) {
    for (transform, target, activity, mut animator) in &mut sprite_position {
        // Travelling plays the walk cycle toward the destination; running on a
        // treadmill plays it in place, facing the console.
        if let Some(dest) = target.0 {
            let dir = (dest - transform.translation.truncate()).normalize_or_zero();
            animator.direction = Dir2::from_xy(dir.x, dir.y).unwrap_or(animator.direction);
            animator.animation_index = AnimationIndex::Walking;
        } else if *activity == PetActivity::Running {
            // Face the console, which is on the right of the treadmill art.
            animator.direction = Dir2::X;
            animator.animation_index = AnimationIndex::Walking;
        } else {
            animator.set_animation_index(AnimationIndex::Idle);
        }
    }
}

fn textbox(asset_server: &AssetServer) -> impl Bundle + use<> {
    (
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            align_items: AlignItems::FlexStart,
            justify_content: JustifyContent::Center,
            ..default()
        },
        // This container fills the whole screen; without IGNORE it would block
        // picking for every sprite behind it.
        Pickable::IGNORE,
        children![(
            Node {
                width: Val::Percent(80.0),
                min_width: Val::Px(480.0),
                height: Val::Percent(20.0),
                max_height: Val::Px(480.0),
                min_height: Val::Px(240.0),
                border: UiRect::all(Val::Px(4.0)),
                margin: UiRect::all(Val::Px(50.0)),
                padding: UiRect::all(Val::Px(50.0)),
                justify_content: JustifyContent::Start,
                align_items: AlignItems::Start,
                ..default()
            },
            BorderColor::all(Color::srgb(0.6, 0.7, 0.8)),
            BackgroundColor(Color::WHITE.darker(0.1)),
            children![(
                Text::new("Welcome to VirtualPet!\nゲームが下手ですね。\nありがとうございました"),
                TextFont {
                    font: asset_server.load("fonts/unifont-16.0.03.otf").into(),
                    font_size: FontSize::Px(32.0),
                    ..default()
                },
                TextColor(Color::srgb(0.1, 0.05, 0.02)),
            )]
        )],
    )
}

/// Height at which a dragged item is rendered so it stays above the room's
/// contents (but below the dim overlay of other rooms).
const CARRIED_Z: f32 = 10.0;

/// Converts the current cursor position into a world-space point via the camera.
fn cursor_world_position(
    window: &Window,
    camera: &Camera,
    camera_transform: &GlobalTransform,
) -> Option<Vec2> {
    window
        .cursor_position()
        .and_then(|cursor| camera.viewport_to_world(camera_transform, cursor).ok())
        .map(|ray| ray.origin.truncate())
}

fn handle_click(
    mouse_button_input: Res<ButtonInput<MouseButton>>,
    camera: Single<(&Camera, &GlobalTransform)>,
    windows: Query<&Window>,
    mut commands: Commands,
) {
    if !mouse_button_input.just_pressed(MouseButton::Right) {
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let (camera, camera_transform) = *camera;
    if let Some(pos) = cursor_world_position(window, camera, camera_transform) {
        commands.trigger(MoveClick { pos });
    }
}

/// Centre (world space) of the room `id`, or the origin if it isn't loaded.
fn room_center(rooms: &Rooms, room_q: &Query<&room::Room>, id: &RoomId) -> Vec2 {
    rooms
        .by_id
        .get(id)
        .and_then(|e| room_q.get(*e).ok())
        .map_or(Vec2::ZERO, |r| r.center)
}

/// Whether an item at room-local `pos` in room `id` may be set down there: only
/// on walkable floor. While the collision map is still loading, anywhere goes.
fn can_drop(
    pos: Vec2,
    id: &RoomId,
    rooms: &Rooms,
    room_q: &Query<&room::Room>,
    images: &Assets<Image>,
) -> bool {
    rooms
        .by_id
        .get(id)
        .and_then(|e| room_q.get(*e).ok())
        .and_then(|r| images.get(&r.collision))
        .is_none_or(|map| is_walkable(pos, map))
}

/// Tint mixed into a dragged item while it is over a spot it can't be dropped.
const BLOCKED_TINT: Color = Color::srgb(1.0, 0.3, 0.3);

/// Press the left button on a [`Carriable`] to pick it up; it is dragged while
/// the button is held ([`carry_follow_cursor`]) and set down on release
/// ([`carry_release`]).
fn carry_on_press(
    press: On<PointerPress>,
    mut commands: Commands,
    mut cursor: ResMut<Cursor>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    items: Query<(&Carriable, &RoomId, &Transform, &Sprite), Without<CarriedByCursor>>,
) {
    // A single click fires a press for every entity under the pointer (and
    // their ancestors), so only act when it targets something liftable.
    if press.button != PointerButton::Primary || cursor.carrying.is_some() {
        return;
    }
    let target = press.entity;
    let Ok((carriable, room_id, transform, sprite)) = items.get(target) else {
        return;
    };
    if carriable.weight > cursor.max_weight {
        return;
    }
    let local = transform.translation.truncate();
    // Hold the item by the point that was clicked.
    let grab_offset = press.hit.position.map_or(Vec2::ZERO, |hit| {
        local - (hit.truncate() - room_center(&rooms, &room_q, room_id))
    });
    cursor.carrying = Some(target);
    commands.entity(target).insert(CarriedByCursor {
        ground_z: transform.translation.z,
        origin: local,
        grab_offset,
        color: sprite.color,
    });
}

/// Keeps the dragged item under the cursor, in its room's local space, rendered
/// on top of everything and tinted when it can't be dropped where it is.
fn carry_follow_cursor(
    cursor: Res<Cursor>,
    windows: Query<&Window>,
    camera: Single<(&Camera, &GlobalTransform)>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    mut carried: Query<(&CarriedByCursor, &RoomId, &mut Transform, &mut Sprite)>,
) {
    let Some(entity) = cursor.carrying else {
        return;
    };
    let Ok((carry, room_id, mut transform, mut sprite)) = carried.get_mut(entity) else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    let (camera, camera_transform) = *camera;
    let Some(world) = cursor_world_position(window, camera, camera_transform) else {
        return;
    };
    let local = world - room_center(&rooms, &room_q, room_id) + carry.grab_offset;
    transform.translation = local.extend(CARRIED_Z);
    sprite.color = if can_drop(local, room_id, &rooms, &room_q, &images) {
        carry.color
    } else {
        carry.color.mix(&BLOCKED_TINT, 0.6)
    };
}

/// Sets the dragged item down once the left button is up: where it is if that's
/// walkable floor, otherwise back where it was picked up. Checks "not pressed"
/// rather than "just released" so a release the window never saw (e.g. let go
/// outside it) still ends the drag.
fn carry_release(
    mouse: Res<ButtonInput<MouseButton>>,
    mut commands: Commands,
    mut cursor: ResMut<Cursor>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    mut carried: Query<(&CarriedByCursor, &RoomId, &mut Transform, &mut Sprite)>,
) {
    let Some(entity) = cursor.carrying else {
        return;
    };
    if mouse.pressed(MouseButton::Left) {
        return;
    }
    cursor.carrying = None;
    let Ok((carry, room_id, mut transform, mut sprite)) = carried.get_mut(entity) else {
        return;
    };
    let pos = transform.translation.truncate();
    let rest = if can_drop(pos, room_id, &rooms, &room_q, &images) {
        pos
    } else {
        carry.origin
    };
    transform.translation = rest.extend(carry.ground_z);
    sprite.color = carry.color;
    commands.entity(entity).remove::<CarriedByCursor>();
}

#[derive(Event)]
struct MoveClick {
    pos: Vec2,
}

fn testevent(
    trigger: On<MoveClick>,
    controller: Res<RtsController>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    mut navigators: Query<(&mut NavigationDestination, &RoomId)>,
) {
    let Some(selected) = controller.selected_entity else {
        return;
    };
    let Ok((mut nav, room_id)) = navigators.get_mut(selected) else {
        return;
    };
    // The click is in world space; the selected pet navigates in its room's
    // local space, so rebase the destination onto the room centre.
    nav.0 = Some(trigger.event().pos - room_center(&rooms, &room_q, room_id));
}

fn update_pet_visuals(
    time: Res<Time>,
    mut pet_query: Query<(&mut VirtualPet, &BaseTint, &mut Sprite)>,
) {
    for (mut pet, base, mut sprite) in &mut pet_query {
        pet.update_stats(time.delta_secs());

        // Higher hunger = hungrier (time raises it, eating lowers it). A hungry
        // pet reddens; a fed one returns to its base colour. Always recomputed
        // from `base` so the tint never compounds frame to frame.
        sprite.color = if pet.hunger > 8.0 {
            Color::srgb(1.0, 0.2, 0.2).mix(&base.0, 0.5)
        } else if pet.hunger > 6.0 {
            Color::srgb(1.0, 0.8, 0.0).mix(&base.0, 0.4)
        } else {
            base.0
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

    const GROUND_Z: f32 = 0.4;
    const ORIGIN: Vec2 = Vec2::new(-3.0, -2.0);
    const TINT: Color = Color::srgb(0.2, 0.3, 0.4);

    /// One 20x20 room whose collision map is entirely floor (`walkable`) or
    /// entirely wall, holding a single item mid-drag at `held` (room-local),
    /// picked up from [`ORIGIN`]. Returns the app and the item.
    fn drag_app(walkable: bool, held: Vec2) -> (App, Entity) {
        let mut app = App::new();
        let alpha = if walkable { 255 } else { 0 };
        let map = Image::new_fill(
            Extent3d { width: 20, height: 20, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[255, 0, 0, alpha],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::all(),
        );
        let mut images = Assets::<Image>::default();
        let collision = images.add(map);
        app.insert_resource(images);
        app.init_resource::<ButtonInput<MouseButton>>();

        let room = app
            .world_mut()
            .spawn(room::Room {
                id: RoomId(0),
                center: Vec2::new(500.0, 0.0),
                half_size: Vec2::splat(10.0),
                collision,
            })
            .id();
        let mut rooms = Rooms::default();
        rooms.by_id.insert(RoomId(0), room);
        app.insert_resource(rooms);

        let item = app
            .world_mut()
            .spawn((
                Transform::from_translation(held.extend(CARRIED_Z)),
                Sprite { color: TINT.mix(&BLOCKED_TINT, 0.6), ..default() },
                RoomId(0),
                CarriedByCursor {
                    ground_z: GROUND_Z,
                    origin: ORIGIN,
                    grab_offset: Vec2::ZERO,
                    color: TINT,
                },
            ))
            .id();
        app.insert_resource(Cursor { carrying: Some(item), max_weight: 5 });
        app.add_systems(Update, carry_release);
        (app, item)
    }

    fn assert_set_down(app: &App, item: Entity, at: Vec2) {
        let tf = app.world().get::<Transform>(item).unwrap();
        assert_eq!(tf.translation, at.extend(GROUND_Z), "item not set down at {at}");
        assert_eq!(app.world().get::<Sprite>(item).unwrap().color, TINT, "tint not restored");
        assert!(app.world().get::<CarriedByCursor>(item).is_none(), "still marked carried");
        assert_eq!(app.world().resource::<Cursor>().carrying, None);
    }

    #[test]
    fn releasing_over_floor_drops_item_there() {
        let held = Vec2::new(4.0, 5.0);
        let (mut app, item) = drag_app(true, held);
        app.update();
        assert_set_down(&app, item, held);
    }

    #[test]
    fn releasing_over_wall_returns_item_to_pickup_spot() {
        let (mut app, item) = drag_app(false, Vec2::new(4.0, 5.0));
        app.update();
        assert_set_down(&app, item, ORIGIN);
    }

    #[test]
    fn releasing_outside_the_room_returns_item() {
        // Off the edge of the collision map counts as not walkable.
        let (mut app, item) = drag_app(true, Vec2::new(40.0, 0.0));
        app.update();
        assert_set_down(&app, item, ORIGIN);
    }

    #[test]
    fn item_stays_held_while_button_is_down() {
        let held = Vec2::new(4.0, 5.0);
        let (mut app, item) = drag_app(true, held);
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Left);
        app.update();
        assert!(app.world().get::<CarriedByCursor>(item).is_some(), "dropped while held");
        assert_eq!(app.world().resource::<Cursor>().carrying, Some(item));
        let tf = app.world().get::<Transform>(item).unwrap();
        assert_eq!(tf.translation, held.extend(CARRIED_Z));
    }
}
