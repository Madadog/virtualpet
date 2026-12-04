//! Rooms, doors, and the room-aware camera.
//!
//! A room is an entity that carries its background sprite and acts as the
//! transform anchor for everything inside it — characters, items, doors and a
//! dimming overlay are all parented to it. Because of that, relocating a room is
//! a single transform write ([`move_room`]); Bevy's transform propagation drags
//! the contents along. Rooms are placed automatically by the packing solver in
//! [`crate::layout`]. Clicking a door, or anywhere on a dimmed (unfocused)
//! room, focuses that room and glides the camera to it.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::layout::{LayoutLink, LayoutNode, solve};

/// Gap kept between packed rooms, and how long the solver relaxes for.
const LAYOUT_MARGIN: f32 = 24.0;
const LAYOUT_ITERATIONS: usize = 600;
/// Fraction of the remaining distance the camera covers per second while gliding.
const CAMERA_GLIDE: f32 = 8.0;
/// Z of the per-room dimming overlay: above all room contents, below the UI.
const DIM_Z: f32 = 50.0;

pub struct RoomPlugin;

impl Plugin for RoomPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Rooms>()
            .add_systems(Update, (size_rooms, run_layout, update_dim, camera_control).chain())
            .add_observer(door_clicked)
            .add_observer(dimmed_room_clicked);
    }
}

/// Stable room identifier — authored as a constant, never an array index, so
/// adding or reordering rooms never shifts existing ids (keeps saves valid).
#[derive(
    Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize,
)]
pub struct RoomId(pub u32);

/// The room entity (also holds the background [`Sprite`]). `center`/`half_size`
/// mirror the transform and background size so other systems can read them
/// without touching the room's `Transform` (avoids borrow clashes). They are
/// kept in sync by [`move_room`] and [`size_rooms`].
#[derive(Component, Clone, Debug)]
pub struct Room {
    pub id: RoomId,
    pub center: Vec2,
    /// Half the background size; `ZERO` until the image finishes loading.
    pub half_size: Vec2,
    pub collision: Handle<Image>,
}

/// Lookup table of live rooms plus which one the camera is focused on.
#[derive(Resource, Default)]
pub struct Rooms {
    pub current: RoomId,
    pub by_id: HashMap<RoomId, Entity>,
    /// Set once the solver has placed the rooms (or a save supplied positions),
    /// so layout runs exactly once.
    pub laid_out: bool,
}

/// A clickable door, parented to its room. `target` is the room it leads to;
/// `target_anchor` is the partner door's local position there, so the camera can
/// glide to the doorway you arrive at.
#[derive(Component, Clone, Copy, Debug)]
pub struct Door {
    pub target: RoomId,
    pub target_anchor: Vec2,
    pub wall: Wall,
}

/// Which wall of a room a door is set into. Rooms are drawn in one-point
/// perspective, so this picks the door's art: a flat door faces you on the back
/// wall, and the side walls get the slanted door (mirrored for the right wall).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wall {
    #[allow(dead_code, reason = "no back-wall door is linked yet; ready for when one is")]
    Back,
    Left,
    Right,
}

impl Wall {
    /// The door sprite for this wall and whether it is mirrored.
    pub fn door_art(self) -> (&'static str, bool) {
        match self {
            Wall::Back => ("obj/door.png", false),
            Wall::Left => ("obj/door_diagonal.png", false),
            Wall::Right => ("obj/door_diagonal.png", true),
        }
    }
}

/// Z of doors: on the wall, behind items and pets standing on the floor.
const DOOR_Z: f32 = 0.2;

/// The clear-colour overlay shown over a room while it is not focused. It is
/// pickable and covers the whole room, so while a room is dimmed a click
/// anywhere on it focuses it (see [`dimmed_room_clicked`]) rather than reaching
/// its contents. Hidden over the focused room, where it can't be picked.
#[derive(Component)]
pub struct DimOverlay;

/// 2D camera state. `offset` is the *target* centre — manual panning and door
/// clicks move it, it is clamped each frame to the current room, and the
/// camera's actual transform glides toward it.
#[derive(Component, Clone, Debug)]
pub struct CameraController {
    pub offset: Vec2,
    pub scale: f32,
}

/// Authoring description of one room: stable id, art, and a hook that spawns its
/// entities as children at room-local coordinates.
#[derive(Clone)]
pub struct RoomDef {
    pub id: RoomId,
    pub background: &'static str,
    pub collision: &'static str,
    pub populate: Option<fn(&mut Commands, &AssetServer, Entity, RoomId)>,
}

/// A bidirectional door between two rooms. Each end is the room-local centre of
/// the door sprite and the wall it sits on.
#[derive(Clone, Copy)]
pub struct DoorLink {
    pub a: RoomId,
    pub a_anchor: Vec2,
    pub a_wall: Wall,
    pub b: RoomId,
    pub b_anchor: Vec2,
    pub b_wall: Wall,
}

/// The authored world kept around for the solver and for rebuilding on load.
#[derive(Resource)]
pub struct WorldDefs {
    pub defs: Vec<RoomDef>,
    pub links: Vec<DoorLink>,
}

/// Spawns the room entities (background, dim overlay) and their door children
/// from the authoring data, registering each in the returned [`Rooms`]. Does not
/// position or populate them — that is left to the solver / save load.
pub fn spawn_rooms(
    commands: &mut Commands,
    assets: &AssetServer,
    defs: &[RoomDef],
    links: &[DoorLink],
) -> Rooms {
    let mut rooms = Rooms::default();
    for (i, def) in defs.iter().enumerate() {
        // Seed centres spread along x so the solver starts non-degenerate;
        // overwritten once it settles (or by a loaded save).
        let seed = Vec2::new(i as f32 * 400.0, 0.0);
        let room = commands
            .spawn((
                Sprite::from_image(assets.load(def.background)),
                Transform::from_translation(seed.extend(0.0)),
                // The background must not eat clicks meant for doors/characters.
                Pickable::IGNORE,
                Room {
                    id: def.id,
                    center: seed,
                    half_size: Vec2::ZERO,
                    collision: assets.load(def.collision),
                },
                def.id,
            ))
            .with_children(|parent| {
                parent.spawn((
                    Sprite {
                        color: Color::srgba(0.9, 0.9, 0.9, 0.5),
                        custom_size: Some(Vec2::ZERO),
                        ..default()
                    },
                    Transform::from_xyz(0.0, 0.0, DIM_Z),
                    Pickable::default(),
                    DimOverlay,
                    def.id,
                ));
            })
            .id();
        rooms.by_id.insert(def.id, room);
    }

    // Each link becomes a door child in both of its rooms.
    for link in links {
        if let Some(&room) = rooms.by_id.get(&link.a) {
            let door = Door { target: link.b, target_anchor: link.b_anchor, wall: link.a_wall };
            spawn_door(commands, assets, room, link.a, link.a_anchor, door);
        }
        if let Some(&room) = rooms.by_id.get(&link.b) {
            let door = Door { target: link.a, target_anchor: link.a_anchor, wall: link.b_wall };
            spawn_door(commands, assets, room, link.b, link.b_anchor, door);
        }
    }

    rooms.current = defs.first().map(|d| d.id).unwrap_or_default();
    rooms
}

fn spawn_door(
    commands: &mut Commands,
    assets: &AssetServer,
    room: Entity,
    room_id: RoomId,
    anchor: Vec2,
    door: Door,
) {
    let (image, flip_x) = door.wall.door_art();
    commands.spawn((
        Sprite {
            image: assets.load(image),
            flip_x,
            ..default()
        },
        Transform::from_translation(anchor.extend(DOOR_Z)),
        Pickable::default(),
        door,
        room_id,
        ChildOf(room),
    ));
}

/// Relocates a room to `center`. Every entity in the room is parented to it, so
/// transform propagation carries them along — this is the whole "move a room and
/// its contents" primitive.
pub fn move_room(room: &mut Room, transform: &mut Transform, center: Vec2) {
    room.center = center;
    transform.translation.x = center.x;
    transform.translation.y = center.y;
}

/// Records each room's half-size once its background image is available, and
/// stretches the dim overlay to cover the room.
fn size_rooms(
    images: Res<Assets<Image>>,
    mut rooms: Query<(&mut Room, &Sprite, &Children), Without<DimOverlay>>,
    mut overlays: Query<&mut Sprite, (With<DimOverlay>, Without<Room>)>,
) {
    for (mut room, sprite, children) in &mut rooms {
        if room.half_size != Vec2::ZERO {
            continue;
        }
        let Some(image) = images.get(&sprite.image) else {
            continue;
        };
        let size = image.size_f32();
        room.half_size = size / 2.0;
        for child in children.iter() {
            if let Ok(mut overlay) = overlays.get_mut(child) {
                overlay.custom_size = Some(size);
            }
        }
    }
}

/// Once every room knows its size (and a save hasn't already placed them), runs
/// the packing solver and moves each room to its solved centre.
fn run_layout(
    mut rooms_res: ResMut<Rooms>,
    world: Res<WorldDefs>,
    mut q: Query<(&mut Room, &mut Transform)>,
) {
    if rooms_res.laid_out {
        return;
    }
    if q.iter().any(|(room, _)| room.half_size == Vec2::ZERO) {
        return; // sizes not all known yet
    }

    let mut nodes: Vec<LayoutNode> = q
        .iter()
        .map(|(room, _)| LayoutNode {
            id: room.id,
            half_size: room.half_size,
            center: room.center,
        })
        .collect();
    let links: Vec<LayoutLink> = world
        .links
        .iter()
        .map(|l| LayoutLink { a: l.a, a_anchor: l.a_anchor, b: l.b, b_anchor: l.b_anchor })
        .collect();
    solve(&mut nodes, &links, LAYOUT_MARGIN, LAYOUT_ITERATIONS);

    let centers: HashMap<RoomId, Vec2> = nodes.into_iter().map(|n| (n.id, n.center)).collect();
    for (mut room, mut transform) in &mut q {
        if let Some(&center) = centers.get(&room.id) {
            move_room(&mut room, &mut transform, center);
        }
    }
    rooms_res.laid_out = true;
}

/// Dims every room except the focused one.
fn update_dim(
    rooms: Res<Rooms>,
    mut overlays: Query<(&RoomId, &mut Visibility), With<DimOverlay>>,
) {
    for (id, mut visibility) in &mut overlays {
        *visibility = if *id == rooms.current {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
    }
}

fn camera_control(
    time: Res<Time>,
    key: Res<ButtonInput<KeyCode>>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    mut cam: Query<(&mut Transform, &mut CameraController)>,
) {
    let Some(room) = rooms.by_id.get(&rooms.current).and_then(|e| room_q.get(*e).ok()) else {
        return;
    };
    for (mut transform, mut controller) in &mut cam {
        // Manual zoom.
        if key.pressed(KeyCode::Equal) {
            controller.scale /= 1.0 + time.delta_secs();
        }
        if key.pressed(KeyCode::Minus) {
            controller.scale *= 1.0 + time.delta_secs();
        }
        if key.just_pressed(KeyCode::Digit0) {
            controller.scale = 1.0;
        }
        // Manual pan moves the target centre.
        let speed = 250.0 * controller.scale;
        if key.pressed(KeyCode::ArrowUp) {
            controller.offset.y += speed * time.delta_secs();
        }
        if key.pressed(KeyCode::ArrowDown) {
            controller.offset.y -= speed * time.delta_secs();
        }
        if key.pressed(KeyCode::ArrowRight) {
            controller.offset.x += speed * time.delta_secs();
        }
        if key.pressed(KeyCode::ArrowLeft) {
            controller.offset.x -= speed * time.delta_secs();
        }
        // Keep the camera centre within the current room's rect, so it can roam
        // the whole room but never leaves the background.
        let min = room.center - room.half_size;
        let max = room.center + room.half_size;
        controller.offset = controller.offset.clamp(min, max);
        // Glide the actual camera toward the (clamped) target.
        let t = (CAMERA_GLIDE * time.delta_secs()).min(1.0);
        let pos = transform.translation.truncate().lerp(controller.offset, t);
        transform.translation.x = pos.x;
        transform.translation.y = pos.y;
        transform.scale = Vec3::new(controller.scale, controller.scale, 1.0);
    }
}

/// Makes `target` the focused room and aims the camera at `at` (world space;
/// the camera clamps it into the room).
pub fn focus_room(
    rooms: &mut Rooms,
    cam: &mut Query<&mut CameraController>,
    target: RoomId,
    at: Vec2,
) {
    rooms.current = target;
    for mut controller in cam {
        controller.offset = at;
    }
}

/// Clicking a door focuses its target room and glides the camera to the partner
/// doorway.
fn door_clicked(
    press: On<PointerPress>,
    doors: Query<&Door>,
    room_q: Query<&Room>,
    mut rooms: ResMut<Rooms>,
    mut cam: Query<&mut CameraController>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let Ok(door) = doors.get(press.entity) else {
        return;
    };
    let Some(center) = rooms.by_id.get(&door.target).and_then(|e| room_q.get(*e).ok()).map(|r| r.center)
    else {
        return;
    };
    focus_room(&mut rooms, &mut cam, door.target, center + door.target_anchor);
}

/// Clicking a dimmed room focuses it, centring the camera on the clicked spot.
/// A click (press and release on the same room) rather than a press, so letting
/// go of a dragged item over another room doesn't count.
fn dimmed_room_clicked(
    click: On<PointerClick>,
    overlays: Query<(&RoomId, &GlobalTransform), With<DimOverlay>>,
    mut rooms: ResMut<Rooms>,
    mut cam: Query<&mut CameraController>,
) {
    if click.button != PointerButton::Primary {
        return;
    }
    let Ok((&id, overlay_tf)) = overlays.get(click.entity) else {
        return;
    };
    let at = click.hit.position.map_or(overlay_tf.translation().truncate(), |p| p.truncate());
    focus_room(&mut rooms, &mut cam, id, at);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_test_room(app: &mut App, id: u32, center: Vec2, half: Vec2) -> Entity {
        app.world_mut()
            .spawn((
                Room {
                    id: RoomId(id),
                    center,
                    half_size: half,
                    collision: Handle::default(),
                },
                Transform::from_translation(center.extend(0.0)),
            ))
            .id()
    }

    #[test]
    fn camera_offset_clamps_to_room_bounds() {
        let mut app = App::new();
        app.init_resource::<Time>();
        app.init_resource::<ButtonInput<KeyCode>>();

        let room = spawn_test_room(&mut app, 0, Vec2::ZERO, Vec2::new(100.0, 80.0));
        let mut rooms = Rooms::default();
        rooms.by_id.insert(RoomId(0), room);
        rooms.current = RoomId(0);
        app.insert_resource(rooms);

        // Camera target starts far outside the room.
        let cam = app
            .world_mut()
            .spawn((
                Transform::default(),
                CameraController {
                    offset: Vec2::new(500.0, 500.0),
                    scale: 1.0,
                },
            ))
            .id();
        app.add_systems(Update, camera_control);
        app.update();

        let controller = app.world().get::<CameraController>(cam).unwrap();
        assert!(
            controller.offset.x <= 100.001 && controller.offset.y <= 80.001,
            "offset not clamped into room rect: {:?}",
            controller.offset
        );
    }

    #[test]
    fn run_layout_places_rooms_without_overlap() {
        let mut app = App::new();

        let a = spawn_test_room(&mut app, 0, Vec2::ZERO, Vec2::new(100.0, 80.0));
        let b = spawn_test_room(&mut app, 1, Vec2::new(20.0, 0.0), Vec2::new(100.0, 80.0));
        let mut rooms = Rooms::default();
        rooms.by_id.insert(RoomId(0), a);
        rooms.by_id.insert(RoomId(1), b);
        app.insert_resource(rooms);
        app.insert_resource(WorldDefs {
            defs: vec![],
            links: vec![DoorLink {
                a: RoomId(0),
                a_anchor: Vec2::new(90.0, 0.0),
                a_wall: Wall::Right,
                b: RoomId(1),
                b_anchor: Vec2::new(-90.0, 0.0),
                b_wall: Wall::Left,
            }],
        });

        app.add_systems(Update, run_layout);
        app.update();

        assert!(app.world().resource::<Rooms>().laid_out, "layout did not run");
        let ca = app.world().get::<Room>(a).unwrap().center;
        let cb = app.world().get::<Room>(b).unwrap().center;
        let d = (ca - cb).abs();
        // The two 200x160 rooms started overlapping (centres 20px apart); after
        // layout their rectangles must no longer intersect. Two AABBs don't
        // overlap as soon as they're apart on *either* axis (the solver may
        // settle diagonally), and the door-link spring can eat into the soft
        // margin, so assert separation by the bare half-extents on some axis.
        let separated = d.x + 0.5 >= 200.0 || d.y + 0.5 >= 160.0;
        assert!(separated, "rooms still overlap after layout: {d:?}");
    }
}
