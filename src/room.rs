//! Rooms, doors, and the room-aware camera.
//!
//! A room is an entity that carries its background sprite and acts as the
//! transform anchor for everything inside it — characters, items, doors and a
//! dimming overlay are all parented to it. Because of that, relocating a room is
//! a single transform write ([`move_room`]); Bevy's transform propagation drags
//! the contents along. Rooms are placed automatically by the packing solver in
//! [`crate::layout`], starting from where their doors say they go. Clicking a
//! door, or anywhere on a dimmed (unfocused) room, focuses that room and
//! glides the camera to it — once it is unlocked (see [`crate::unlock`]).
//! Tab toggles an overview of the whole house.

use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::picking::hover::{HoverMap, Hovered};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::layout::{LayoutLink, LayoutNode, place_tree, solve};
use crate::roomgen::RoomShape;

/// Gap kept between packed rooms, and how long the solver relaxes for.
const LAYOUT_MARGIN: f32 = 24.0;
const LAYOUT_ITERATIONS: usize = 600;
/// Fraction of the remaining distance the camera covers per second while gliding.
const CAMERA_GLIDE: f32 = 8.0;
/// Z of the per-room dimming overlay: above all room contents, below the UI.
pub const DIM_Z: f32 = 50.0;
/// Room edge left showing around the house in the overview.
const OVERVIEW_PAD: f32 = 16.0;
/// Holding the cursor this close to the window's edge (px) pans the view
/// across a room that's bigger than it, at `EDGE_PAN_SPEED` screen px/s.
const EDGE_PAN: f32 = 16.0;
/// How much of the view must still show some open room, along each axis: the
/// camera may look past a room's edge until only this fraction of the view is
/// left on it.
const ROOM_SHOWING: f32 = 0.1;
const EDGE_PAN_SPEED: f32 = 500.0;
/// Arrow-key pan speed, in screen px/s.
const KEY_PAN_SPEED: f32 = 1000.0;
/// The zoom steps the scroll wheel moves between (world px per screen px);
/// whole-pixel ratios keep the pixel art crisp.
pub const ZOOM_STEPS: [f32; 5] = [0.25, 1.0 / 3.0, 0.5, 1.0, 2.0];
/// A press must move this far (screen px) before it counts as a drag-pan.
const PAN_THRESHOLD: f32 = 4.0;

pub struct RoomPlugin;

impl Plugin for RoomPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Rooms>()
            .init_resource::<CameraDrag>()
            .add_systems(
                Update,
                (
                    size_rooms,
                    run_layout,
                    update_dim,
                    // The view stays put while a menu's up.
                    (scroll_zoom, drag_pan, camera_control).run_if(crate::menu::menu_closed),
                )
                    .chain()
                    .in_set(CameraSet),
            );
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
    /// Set once the solver has placed the rooms, so layout runs once per build
    /// of the world (a new game or a load).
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
/// wall, the side walls get the slanted door (mirrored for the right wall), and
/// the way out toward the viewer is a doormat on the front edge of the floor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wall {
    Back,
    Left,
    Right,
    Front,
}

impl Wall {
    /// The door sprite for this wall and whether it is mirrored.
    pub fn door_art(self) -> (&'static str, bool) {
        match self {
            Wall::Back => ("obj/door.png", false),
            Wall::Left => ("obj/door_diagonal.png", false),
            Wall::Right => ("obj/door_diagonal.png", true),
            Wall::Front => ("obj/door_front.png", false),
        }
    }

    /// Unit direction out of the room through this wall, as seen on the map:
    /// the back wall leads up, the front (the viewer's side) down.
    pub fn outward(self) -> Vec2 {
        match self {
            Wall::Back => Vec2::Y,
            Wall::Front => Vec2::NEG_Y,
            Wall::Left => Vec2::NEG_X,
            Wall::Right => Vec2::X,
        }
    }

    /// The point on the room's edge a door at `anchor` leads out through: the
    /// door's position moved onto the wall's side of the room rectangle. Linked
    /// rooms are laid out by bringing these edge points together, so rooms sit
    /// next to each other the way their doors face.
    pub fn edge_point(self, anchor: Vec2, half_size: Vec2) -> Vec2 {
        match self {
            Wall::Back => Vec2::new(anchor.x, half_size.y),
            Wall::Front => Vec2::new(anchor.x, -half_size.y),
            Wall::Left => Vec2::new(-half_size.x, anchor.y),
            Wall::Right => Vec2::new(half_size.x, anchor.y),
        }
    }
}

/// The padlock shown on a door whose room is locked, and over the locked room
/// itself (see [`crate::unlock`]).
#[derive(Component)]
pub struct Padlock {
    /// The locked room this padlock stands for.
    pub room: RoomId,
}

/// Z of doors: on the wall, behind items and pets standing on the floor.
const DOOR_Z: f32 = 0.2;

/// The clear-colour overlay shown over a room while it is not focused. It is
/// pickable and covers the whole room, so while a room is dimmed a click
/// anywhere on it focuses it (see [`dimmed_room_clicked`]) rather than reaching
/// its contents. Hidden over the focused room, where it can't be picked.
#[derive(Component)]
pub struct DimOverlay;

/// Rooms laid out, and the camera moved for the frame.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CameraSet;

/// 2D camera state. `offset` is the *target* centre — manual panning and door
/// clicks move it, it is clamped each frame to the current room, and the
/// camera's actual transform glides toward it. `scale` is the zoom used inside
/// a room; in the `overview` the camera instead frames the whole house.
#[derive(Component, Clone, Debug)]
pub struct CameraController {
    pub offset: Vec2,
    pub scale: f32,
    pub overview: bool,
    /// Set when a room was just focused: the next update fits `offset` into
    /// that room, so the view frames it. After that the view may roam all the
    /// open rooms.
    pub settle: bool,
}

impl CameraController {
    pub fn new(scale: f32) -> Self {
        Self { offset: Vec2::ZERO, scale, overview: false, settle: true }
    }
}

/// Spawns a room's entities as children at room-local coordinates.
pub type PopulateFn = fn(&mut Commands, &AssetServer, Entity, RoomId);

/// Where a room's background and collision map come from.
#[derive(Clone)]
pub enum RoomArt {
    /// Painted image files.
    Painted { background: &'static str, collision: &'static str },
    /// Drawn by [`crate::roomgen`].
    Generated(RoomShape),
}

/// Authoring description of one room: stable id, what the player is told
/// about it, its art, and hooks that spawn its contents.
#[derive(Clone)]
pub struct RoomDef {
    pub id: RoomId,
    pub name: &'static str,
    pub description: &'static str,
    /// Gold it costs to unlock.
    pub price: u32,
    /// Open in a new game, without paying.
    pub starts_unlocked: bool,
    /// Opens (free) whenever this other room does, and can't be bought on its
    /// own.
    pub unlocked_with: Option<RoomId>,
    /// Can't be bought: the game opens it (a tower floor, once the floor
    /// below is cleared).
    pub earned: bool,
    pub art: RoomArt,
    /// The room's starting pets and items. Runs for a new game only; after
    /// that they come from the save.
    pub populate: Option<PopulateFn>,
    /// Fixtures that are part of the room itself (not saved, never moved),
    /// spawned whenever the room is built.
    pub decorate: Option<PopulateFn>,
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

impl WorldDefs {
    pub fn get(&self, id: RoomId) -> Option<&RoomDef> {
        self.defs.iter().find(|d| d.id == id)
    }
}

impl RoomDef {
    /// Whether its door sells it for its price.
    pub fn for_sale(&self) -> bool {
        self.unlocked_with.is_none() && !self.earned
    }
}

/// Spawns the room entities (background, dim overlay, padlock, fixtures) and
/// their door children from the authoring data, registering each in the
/// returned [`Rooms`]. Generated rooms have their art drawn into `images`. Does
/// not position or populate them — that is left to the solver / save load.
pub fn spawn_rooms(
    commands: &mut Commands,
    assets: &AssetServer,
    images: &mut Assets<Image>,
    defs: &[RoomDef],
    links: &[DoorLink],
) -> Rooms {
    let mut rooms = Rooms::default();
    // Rooms of the same shape (the tower's floors) share their art.
    let mut drawn: Vec<(crate::roomgen::RoomShape, Handle<Image>, Handle<Image>)> = Vec::new();
    for (i, def) in defs.iter().enumerate() {
        // Seed centres spread along x until the solver places them.
        let seed = Vec2::new(i as f32 * 400.0, 0.0);
        let (background, collision) = match &def.art {
            RoomArt::Painted { background, collision } => (assets.load(*background), assets.load(*collision)),
            RoomArt::Generated(shape) => match drawn.iter().find(|(s, ..)| s == shape) {
                Some((_, bg, col)) => (bg.clone(), col.clone()),
                None => {
                    let (bg, col) = (images.add(shape.background()), images.add(shape.collision()));
                    drawn.push((*shape, bg.clone(), col.clone()));
                    (bg, col)
                }
            },
        };
        let room = commands
            .spawn((
                Sprite::from_image(background),
                Transform::from_translation(seed.extend(0.0)),
                // The background must not eat clicks meant for doors/characters.
                Pickable::IGNORE,
                Room { id: def.id, center: seed, half_size: Vec2::ZERO, collision },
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
                    // Hover is tracked so a locked room can say what it is.
                    Hovered::default(),
                    DimOverlay,
                    def.id,
                ));
            })
            .id();
        if let Some(decorate) = def.decorate {
            decorate(commands, assets, room, def.id);
        }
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
    // The padlock's body sits over the doorknob (its shackle pokes up above
    // it), or in the middle of a doormat.
    let lock_at = match door.wall {
        Wall::Back => Vec2::new(-10.0, 2.0),
        Wall::Left => Vec2::new(-5.0, -2.0),
        Wall::Right => Vec2::new(5.0, -2.0),
        Wall::Front => Vec2::new(0.0, 1.0),
    };
    commands.spawn((
        Sprite {
            image: assets.load(image),
            flip_x,
            ..default()
        },
        Transform::from_translation(anchor.extend(DOOR_Z)),
        Pickable::default(),
        Hovered::default(),
        door,
        room_id,
        ChildOf(room),
        children![(
            Sprite::from_image(assets.load("obj/padlock.png")),
            Transform::from_translation(lock_at.extend(0.01)),
            Pickable::IGNORE,
            Visibility::Hidden,
            Padlock { room: door.target },
        )],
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
    // Lay out in authoring order, so the first room anchors the house.
    let order: HashMap<RoomId, usize> =
        world.defs.iter().enumerate().map(|(i, d)| (d.id, i)).collect();
    nodes.sort_by_key(|n| order.get(&n.id).copied().unwrap_or(usize::MAX));
    let half: HashMap<RoomId, Vec2> = nodes.iter().map(|n| (n.id, n.half_size)).collect();
    let links: Vec<LayoutLink> = world
        .links
        .iter()
        .filter_map(|l| {
            Some(LayoutLink {
                a: l.a,
                a_anchor: l.a_wall.edge_point(l.a_anchor, *half.get(&l.a)?),
                b: l.b,
                b_anchor: l.b_wall.edge_point(l.b_anchor, *half.get(&l.b)?),
                a_out: l.a_wall.outward(),
            })
        })
        .collect();
    place_tree(&mut nodes, &links, LAYOUT_MARGIN);
    solve(&mut nodes, &links, LAYOUT_MARGIN, LAYOUT_ITERATIONS);

    let centers: HashMap<RoomId, Vec2> = nodes.into_iter().map(|n| (n.id, n.center)).collect();
    for (mut room, mut transform) in &mut q {
        if let Some(&center) = centers.get(&room.id) {
            // Put the room's corner on a whole pixel, so its art and contents
            // land on the screen's pixel grid.
            let snapped = (center - room.half_size).round() + room.half_size;
            move_room(&mut room, &mut transform, snapped);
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
    unlocked: Option<Res<crate::unlock::UnlockedRooms>>,
    windows: Query<&Window>,
    hover: Option<Res<HoverMap>>,
    ui: Query<(), With<ComputedNode>>,
    mut cam: Query<(&mut Transform, &mut CameraController, Option<&Camera>)>,
) {
    // Edge scrolling stops while the cursor's on the UI (the inventory runs
    // along the bottom edge).
    let on_ui = hover.is_some_and(|h| h.values().flat_map(|hits| hits.keys()).any(|e| ui.contains(*e)));
    let Some(room) = rooms.by_id.get(&rooms.current).and_then(|e| room_q.get(*e).ok()) else {
        return;
    };
    // The rooms the camera keeps to: the unlocked ones (every room if
    // nothing's tracking locks), and always the current one.
    let open: Vec<(Vec2, Vec2)> = room_q
        .iter()
        .filter(|r| r.id == room.id || unlocked.as_ref().is_none_or(|u| u.contains(r.id)))
        .map(|r| (r.center, r.half_size))
        .collect();
    let (mut min, mut max) = (room.center - room.half_size, room.center + room.half_size);
    for (c, h) in &open {
        min = min.min(*c - *h);
        max = max.max(*c + *h);
    }
    for (mut transform, mut controller, camera) in &mut cam {
        if key.just_pressed(KeyCode::Tab) {
            controller.overview = !controller.overview;
            if !controller.overview {
                controller.offset = room.center;
                controller.settle = true;
            }
        }
        let t = (CAMERA_GLIDE * time.delta_secs()).min(1.0);
        if controller.overview {
            // Frame the unlocked rooms.
            let view = camera.and_then(|c| c.logical_viewport_size()).unwrap_or(Vec2::new(640.0, 480.0));
            let fit = ((max - min + OVERVIEW_PAD * 2.0) / view).max_element();
            controller.offset = (min + max) / 2.0;
            let pos = transform.translation.truncate().lerp(controller.offset, t);
            let scale = transform.scale.x + (fit - transform.scale.x) * t;
            transform.translation.x = pos.x;
            transform.translation.y = pos.y;
            transform.scale = Vec3::new(scale, scale, 1.0);
            continue;
        }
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
        let speed = KEY_PAN_SPEED * controller.scale;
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
        // Edge scrolling.
        if let Some((c, size)) =
            windows.single().ok().and_then(|w| w.cursor_position().map(|c| (c, w.size()))).filter(|_| !on_ui)
        {
            let mut dir = Vec2::ZERO;
            dir.x += (c.x > size.x - EDGE_PAN) as i32 as f32 - (c.x < EDGE_PAN) as i32 as f32;
            dir.y += (c.y < EDGE_PAN) as i32 as f32 - (c.y > size.y - EDGE_PAN) as i32 as f32;
            let step = dir * EDGE_PAN_SPEED * controller.scale * time.delta_secs();
            controller.offset += step;
        }
        // Keep some open room in view: see [`clamp_to_rooms`].
        let view = camera.and_then(|c| c.logical_viewport_size()).unwrap_or(Vec2::new(640.0, 480.0));
        let half_view = view * controller.scale / 2.0;
        if std::mem::take(&mut controller.settle) {
            let slack = (room.half_size - half_view).max(Vec2::ZERO);
            controller.offset = controller.offset.clamp(room.center - slack, room.center + slack);
        }
        controller.offset = clamp_to_rooms(controller.offset, half_view, &open);
        // Glide the actual camera toward the (clamped) target, and back to the
        // room zoom after the overview; it snaps onto the zoom once close, so
        // the pixel art ends up crisp.
        let pos = transform.translation.truncate().lerp(controller.offset, t);
        transform.translation.x = pos.x;
        transform.translation.y = pos.y;
        let mut scale = transform.scale.x + (controller.scale - transform.scale.x) * t;
        if (scale - controller.scale).abs() < 0.002 || !scale.is_finite() || scale <= 0.0 {
            scale = controller.scale;
        }
        transform.scale = Vec3::new(scale, scale, 1.0);
    }
}

/// The camera centre nearest `offset` from which at least [`ROOM_SHOWING`] of
/// the view (`half_view` is half its size, in world units), along each axis,
/// still shows one of the `rooms` (centre, half size) — or all of that room,
/// if it is smaller than that.
fn clamp_to_rooms(offset: Vec2, half_view: Vec2, rooms: &[(Vec2, Vec2)]) -> Vec2 {
    rooms
        .iter()
        .map(|&(center, half)| {
            let keep = (half_view * 2.0 * ROOM_SHOWING).min(half * 2.0);
            let reach = half + half_view - keep;
            offset.clamp(center - reach, center + reach)
        })
        .min_by(|a, b| a.distance_squared(offset).total_cmp(&b.distance_squared(offset)))
        .unwrap_or(offset)
}

/// Whether the pointer is over something that takes a click of its own
/// (anything pickable but a dimmed room, or the window itself, which picking
/// reports under everything).
fn pointer_on_something(hover: &HoverMap, empty: &Query<(), Or<(With<DimOverlay>, With<Window>)>>) -> bool {
    hover.values().flat_map(|hits| hits.keys()).any(|e| !empty.contains(*e))
}

/// The scroll wheel steps through [`ZOOM_STEPS`], keeping the point under
/// the cursor where it is.
fn scroll_zoom(
    scroll: Res<AccumulatedMouseScroll>,
    windows: Query<&Window>,
    hover: Res<HoverMap>,
    ui: Query<(), With<ComputedNode>>,
    mut cam: Query<(&Transform, &mut CameraController)>,
) {
    let dir = scroll.delta.y;
    if dir == 0.0 || hover.values().flat_map(|hits| hits.keys()).any(|e| ui.contains(*e)) {
        return;
    }
    let Some((cursor, size)) = windows.single().ok().and_then(|w| w.cursor_position().map(|c| (c, w.size()))) else {
        return;
    };
    for (transform, mut controller) in &mut cam {
        let now = transform.scale.x;
        let target = if controller.overview { now } else { controller.scale };
        let next = if dir > 0.0 {
            ZOOM_STEPS.iter().rev().copied().find(|s| *s < target - 1e-3).unwrap_or(ZOOM_STEPS[0])
        } else {
            ZOOM_STEPS.iter().copied().find(|s| *s > target + 1e-3).unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
        };
        // The cursor's offset from the view's centre, in screen px (y up).
        let d = (cursor - size / 2.0) * Vec2::new(1.0, -1.0);
        let under = transform.translation.truncate() + d * now;
        controller.overview = false;
        controller.scale = next;
        controller.offset = under - d * next;
    }
}

/// Dragging empty space (or a dimmed room) with the left button, or anything
/// with the middle one, pans the camera.
#[derive(Resource, Default)]
pub struct CameraDrag {
    /// Screen position of the cursor last frame while a pan may be under way.
    last: Option<Vec2>,
    /// Distance moved since the press.
    moved: f32,
    /// The current (or just-ended) press became a pan, so its click shouldn't
    /// count as one.
    pub panned: bool,
}

fn drag_pan(
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window>,
    hover: Res<HoverMap>,
    empty: Query<(), Or<(With<DimOverlay>, With<Window>)>>,
    tool: Option<Res<crate::inventory::Tool>>,
    carrying: Option<Res<crate::Cursor>>,
    mut drag: ResMut<CameraDrag>,
    mut cam: Query<(&mut Transform, &mut CameraController)>,
) {
    let Some(cursor) = windows.single().ok().and_then(|w| w.cursor_position()) else {
        return;
    };
    let placing = tool.is_some_and(|t| matches!(t.0, crate::inventory::Item::Food | crate::inventory::Item::Treadmill));
    let left = mouse.just_pressed(MouseButton::Left)
        && !placing
        && !pointer_on_something(&hover, &empty)
        && carrying.is_none_or(|c| c.carrying.is_none());
    if mouse.just_pressed(MouseButton::Left) || mouse.just_pressed(MouseButton::Middle) {
        drag.panned = false;
        drag.moved = 0.0;
        drag.last = (left || mouse.just_pressed(MouseButton::Middle)).then_some(cursor);
    }
    let Some(last) = drag.last else {
        return;
    };
    if !mouse.pressed(MouseButton::Left) && !mouse.pressed(MouseButton::Middle) {
        drag.last = None;
        return;
    }
    let delta = cursor - last;
    drag.last = Some(cursor);
    drag.moved += delta.length();
    if drag.moved < PAN_THRESHOLD {
        return;
    }
    drag.panned = true;
    for (mut transform, mut controller) in &mut cam {
        // Grab the world: it follows the cursor exactly.
        let step = delta * Vec2::new(-1.0, 1.0) * transform.scale.x;
        if controller.overview {
            controller.overview = false;
            controller.scale = transform.scale.x;
            controller.offset = transform.translation.truncate();
        }
        controller.offset += step;
        transform.translation.x += step.x;
        transform.translation.y += step.y;
    }
}

/// Makes `target` the focused room and aims the camera at `at` (world space;
/// the camera fits it into the room). Leaves the overview.
pub fn focus_room(
    rooms: &mut Rooms,
    cam: &mut Query<&mut CameraController>,
    target: RoomId,
    at: Vec2,
) {
    rooms.current = target;
    for mut controller in cam {
        controller.offset = at;
        controller.overview = false;
        controller.settle = true;
    }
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
    fn camera_roams_open_rooms_but_not_locked_ones() {
        let mut app = App::new();
        app.init_resource::<Time>();
        app.init_resource::<ButtonInput<KeyCode>>();
        let half = Vec2::new(100.0, 80.0);
        let mut rooms = Rooms::default();
        for (id, x) in [(0, 0.0), (1, 1000.0), (2, -1000.0)] {
            let e = spawn_test_room(&mut app, id, Vec2::new(x, 0.0), half);
            rooms.by_id.insert(RoomId(id), e);
        }
        rooms.current = RoomId(0);
        app.insert_resource(rooms);
        app.insert_resource(crate::unlock::UnlockedRooms([RoomId(0), RoomId(1)].into_iter().collect()));
        let cam = app
            .world_mut()
            .spawn((
                Transform::default(),
                CameraController { offset: Vec2::new(-5000.0, 0.0), settle: false, ..CameraController::new(1.0) },
            ))
            .id();
        app.add_systems(Update, camera_control);
        app.update();
        // The view (640 wide without a window) goes no further left than
        // leaves a tenth of it on the open start room, not out to the locked one.
        let half_view = 320.0;
        let keep = 640.0 * ROOM_SHOWING;
        let left = app.world().get::<CameraController>(cam).unwrap().offset.x - half_view;
        assert_eq!(left, -100.0 - 640.0 + keep);

        // Far to the right: as far as the open room there.
        app.world_mut().get_mut::<CameraController>(cam).unwrap().offset.x = 5000.0;
        app.update();
        let right = app.world().get::<CameraController>(cam).unwrap().offset.x + half_view;
        assert_eq!(right, 1100.0 + 640.0 - keep);

        // Between the two open rooms, over nothing: back onto the nearer one.
        app.world_mut().get_mut::<CameraController>(cam).unwrap().offset = Vec2::new(480.0, 0.0);
        app.update();
        let x = app.world().get::<CameraController>(cam).unwrap().offset.x;
        assert_eq!(x, 100.0 + half_view - keep);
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
                CameraController { offset: Vec2::new(500.0, 500.0), ..CameraController::new(1.0) },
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
