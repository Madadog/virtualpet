use animation::{AnimationIndex, SpriteAnimation, SpriteAnimator, tick_animations};
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::WindowResolution;
use serde::{Deserialize, Serialize};

use crate::room::{
    CameraController, DoorLink, RoomDef, RoomId, RoomPlugin, Rooms, WorldDefs, spawn_rooms,
};
use crate::rts::{NavigationDestination, RtsController, RtsPlugin, Selectable};
use crate::automation::{Action, AutomationActive, ScenarioPlugin, ScreenshotPlugin};
use crate::behavior::{
    EconomyPlugin, FoodPellets, PLATE_FOOD, PetActivity, Plate, Treadmill, pet_behavior, seek_food,
};
use crate::save::SavePlugin;
use crate::virtualpet::VirtualPet;

mod animation;
mod automation;
mod behavior;
mod layout;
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
    ))
    .insert_resource(ClearColor(Color::srgb(0.9, 0.9, 0.9)))
    .insert_resource(Cursor {
        carrying: None,
        max_weight: 5,
    })
    .add_systems(Startup, setup)
    .add_systems(Update, update_pet_visuals)
    .add_systems(Update, (handle_click, carry_follow_cursor))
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

/// Marker for the entity currently held by the cursor. Stores the entity's
/// original `z` so it can be restored to its layer when dropped.
#[derive(Clone, Debug, Component)]
pub struct CarriedByCursor(pub f32);

#[derive(Clone, Debug, Component)]
pub struct Carriable {
    pub weight: usize,
}

/// Identifies a saved object so it can be respawned from a save. Despite the
/// name, not everything here is liftable — a [`CarriableKind::Treadmill`] is
/// fixed furniture (see [`spawn_item`]); the enum is the shared save key.
#[derive(Clone, Copy, Debug, PartialEq, Component, Serialize, Deserialize)]
pub enum CarriableKind {
    Plate,
    Treadmill,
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

/// Authored door links. Anchors are room-local; the solver pulls linked doors
/// together, so the home's right-wall door ends up next to the outside's
/// left-wall door.
fn world_links() -> Vec<DoorLink> {
    vec![DoorLink {
        a: ROOM_HOME,
        a_anchor: Vec2::new(110.0, -20.0),
        b: ROOM_OUTSIDE,
        b_anchor: Vec2::new(-90.0, -20.0),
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

/// Spawns a carriable item as a child of `room` at a room-local position.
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
            // Fixed furniture: no `Carriable`/`Pickable`, so it can't be lifted —
            // pets run on it for gold (see `behavior::pet_behavior`). Drawn as a
            // simple base with a lighter belt stripe until it has real art.
            commands.spawn((
                Sprite {
                    color: Color::srgb(0.25, 0.25, 0.3),
                    custom_size: Some(Vec2::new(54.0, 30.0)),
                    ..default()
                },
                Transform::from_xyz(local_pos.x, local_pos.y, 0.4),
                Treadmill,
                CarriableKind::Treadmill,
                room_id,
                ChildOf(room),
                children![(
                    Sprite {
                        color: Color::srgb(0.5, 0.5, 0.55),
                        custom_size: Some(Vec2::new(50.0, 14.0)),
                        ..default()
                    },
                    Transform::from_xyz(0.0, 2.0, 0.1),
                )],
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
        // Running on a treadmill plays the walk cycle in place; otherwise the
        // animation follows whether the pet is travelling to a destination.
        if *activity == PetActivity::Running {
            animator.animation_index = AnimationIndex::Walking;
        } else if let Some(dest) = target.0 {
            let dir = (dest - transform.translation.truncate()).normalize_or_zero();
            animator.direction = Dir2::from_xy(dir.x, dir.y).unwrap_or(animator.direction);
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
            Button,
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
                    font: asset_server.load("fonts/unifont-16.0.03.otf"),
                    font_size: 32.0,
                    ..default()
                },
                TextColor(Color::srgb(0.1, 0.05, 0.02)),
            )]
        )],
    )
}

/// Height at which a carried item is rendered so it stays above everything else
/// — which also makes it the topmost pick, so the drop click lands on it.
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

/// Left-click a [`Carriable`] to lift it; left-click again to drop it. While
/// held, the item follows the cursor (see [`carry_follow_cursor`]) and renders
/// on top, so the drop click always lands on the held item rather than on
/// whatever is beneath it.
fn carry_on_press(
    press: On<Pointer<Press>>,
    mut commands: Commands,
    mut cursor: ResMut<Cursor>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    carriables: Query<&Carriable>,
    room_ids: Query<&RoomId>,
    carried: Query<&CarriedByCursor>,
    mut transforms: Query<&mut Transform>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let target = press.event_target();

    // A single click fires a press for every entity under the pointer (the
    // sprite *and* the window), so — like `select_on_press` — only act when the
    // press targets something we care about, never on every press.

    // Clicking the held item drops it — but only onto walkable ground.
    if cursor.carrying == Some(target) {
        let pos = transforms.get(target).map(|t| t.translation.truncate());
        let map = room_ids
            .get(target)
            .ok()
            .and_then(|id| rooms.by_id.get(id))
            .and_then(|e| room_q.get(*e).ok())
            .and_then(|r| images.get(&r.collision));
        let droppable = match (pos, map) {
            (Ok(p), Some(map)) => is_walkable(p, map),
            // No position or the map hasn't loaded: allow the drop.
            _ => true,
        };
        if !droppable {
            return; // over a wall — keep holding it
        }
        let ground_z = carried.get(target).map_or(0.5, |c| c.0);
        cursor.carrying = None;
        commands.entity(target).remove::<CarriedByCursor>();
        if let Ok(mut transform) = transforms.get_mut(target) {
            transform.translation.z = ground_z;
        }
        return;
    }

    // Empty-handed and clicked a liftable carriable: pick it up.
    if cursor.carrying.is_none() {
        if let Ok(carriable) = carriables.get(target) {
            if carriable.weight <= cursor.max_weight {
                let original_z = transforms.get(target).map_or(0.5, |t| t.translation.z);
                cursor.carrying = Some(target);
                commands.entity(target).insert(CarriedByCursor(original_z));
            }
        }
    }
}

/// Keeps the carried item glued to the cursor, in its room's local space.
fn carry_follow_cursor(
    cursor: Res<Cursor>,
    windows: Query<&Window>,
    camera: Single<(&Camera, &GlobalTransform)>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    room_ids: Query<&RoomId>,
    mut transforms: Query<&mut Transform>,
) {
    let Some(entity) = cursor.carrying else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    let (camera, camera_transform) = *camera;
    let Some(world) = cursor_world_position(window, camera, camera_transform) else {
        return;
    };
    let center = room_ids
        .get(entity)
        .ok()
        .and_then(|id| rooms.by_id.get(id))
        .and_then(|e| room_q.get(*e).ok())
        .map_or(Vec2::ZERO, |r| r.center);
    if let Ok(mut transform) = transforms.get_mut(entity) {
        let local = world - center;
        transform.translation.x = local.x;
        transform.translation.y = local.y;
        transform.translation.z = CARRIED_Z;
    }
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
    let center = rooms
        .by_id
        .get(room_id)
        .and_then(|e| room_q.get(*e).ok())
        .map_or(Vec2::ZERO, |r| r.center);
    nav.0 = Some(trigger.event().pos - center);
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
