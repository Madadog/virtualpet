//! Right-click to send the selected pet somewhere: anywhere on the floor of
//! an open room, or through a door. A pet sent to another room finds the way
//! there door by door ([`route`]), walking to each door and coming out of its
//! partner in the next room.

use std::collections::{HashMap, VecDeque};

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use crate::room::{Door, DoorLink, Room, RoomId, Rooms, Wall, WorldDefs};
use crate::rts::{NavigationDestination, RtsController};
use crate::tower::floor_of;
use crate::unlock::UnlockedRooms;
use crate::virtualpet::VirtualPet;
use crate::{is_walkable, nearest_walkable};

/// How close (px) a pet must get to a door's floor spot to go through.
const AT_DOOR: f32 = 12.0;
/// How far into the room from a door's foot a pet stands, in or out.
const STEP_IN: f32 = 6.0;

pub struct TravelPlugin;

impl Plugin for TravelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, handle_click).add_observer(send_pet).add_systems(
            FixedUpdate,
            follow_route.after(crate::sprite_movement).before(crate::behavior::pet_behavior),
        );
    }
}

/// A right-click at `pos` (world space), on `door` if there was one under it.
#[derive(Event)]
pub struct MoveClick {
    pub pos: Vec2,
    pub door: Option<Entity>,
}

/// One door on the way: walk to `exit` (room-local) in `from`, come out at
/// `arrive` in `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    pub from: RoomId,
    pub exit: Vec2,
    pub to: RoomId,
    pub arrive: Vec2,
}

/// A pet on its way to `goal` in another room.
#[derive(Component, Debug)]
pub struct Travel {
    pub legs: VecDeque<Leg>,
    pub goal: Vec2,
}

/// The doors, each as `(from, from anchor, from wall, to, to anchor, to
/// wall)`, of the fewest-doors way from `from` to `to` through rooms that
/// `open` allows. Empty if already there; `None` if there is no way.
pub fn route(
    links: &[DoorLink],
    from: RoomId,
    to: RoomId,
    open: impl Fn(RoomId) -> bool,
) -> Option<Vec<(RoomId, Vec2, Wall, RoomId, Vec2, Wall)>> {
    let mut came: HashMap<RoomId, (RoomId, Vec2, Wall, RoomId, Vec2, Wall)> = HashMap::new();
    let mut queue = VecDeque::from([from]);
    while let Some(room) = queue.pop_front() {
        if room == to {
            let mut path = Vec::new();
            let mut at = to;
            while at != from {
                let step = came[&at];
                path.push(step);
                at = step.0;
            }
            path.reverse();
            return Some(path);
        }
        for l in links {
            let ends = [
                (l.a, l.a_anchor, l.a_wall, l.b, l.b_anchor, l.b_wall),
                (l.b, l.b_anchor, l.b_wall, l.a, l.a_anchor, l.a_wall),
            ];
            for step in ends {
                if step.0 == room && step.3 != from && !came.contains_key(&step.3) && open(step.3) {
                    came.insert(step.3, step);
                    queue.push_back(step.3);
                }
            }
        }
    }
    None
}

/// The floor just inside a door: the walkable spot nearest its sprite, a few
/// steps further into the room.
fn door_spot(anchor: Vec2, wall: Wall, map: Option<&Image>) -> Vec2 {
    let Some(map) = map else {
        return anchor;
    };
    let foot = nearest_walkable(anchor, map).unwrap_or(anchor);
    let inside = foot - wall.outward() * STEP_IN;
    if is_walkable(inside, map) { inside } else { foot }
}

/// Turns a right-click into a [`MoveClick`], noting a door under the cursor.
fn handle_click(
    mouse: Res<ButtonInput<MouseButton>>,
    camera: Single<(&Camera, &GlobalTransform), With<crate::room::CameraController>>,
    windows: Query<&Window>,
    hover: Res<HoverMap>,
    doors: Query<(), With<Door>>,
    mut commands: Commands,
) {
    if !mouse.just_pressed(MouseButton::Right) {
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let (camera, camera_transform) = *camera;
    let door = hover.values().flat_map(|hits| hits.keys()).copied().find(|e| doors.contains(*e));
    if let Some(pos) = crate::cursor_world_position(window, camera, camera_transform) {
        commands.trigger(MoveClick { pos, door });
    }
}

/// The rooms, their doors and maps: what a pet needs to find its way. (The
/// rooms are writable, for systems that also move the camera.)
#[derive(SystemParam)]
pub struct Ways<'w, 's> {
    pub rooms: ResMut<'w, Rooms>,
    pub room_q: Query<'w, 's, &'static Room>,
    pub images: Res<'w, Assets<Image>>,
    pub world: Res<'w, WorldDefs>,
    pub unlocked: Res<'w, UnlockedRooms>,
}

impl Ways<'_, '_> {
    pub fn room(&self, id: RoomId) -> Option<&Room> {
        self.rooms.by_id.get(&id).and_then(|e| self.room_q.get(*e).ok())
    }

    pub fn map(&self, id: RoomId) -> Option<&Image> {
        self.room(id).and_then(|r| self.images.get(&r.collision))
    }

    /// Whether pets can walk there: anywhere open, but not into (or out of)
    /// the tower, which is the entrance's business.
    pub fn open(&self, id: RoomId) -> bool {
        self.unlocked.contains(id) && floor_of(id).is_none()
    }

    /// Sends a pet in room `here` to `goal` (room-local) in `goal_room`: walks
    /// it there in its own room, or sets it off door by door ([`Travel`]).
    /// False, and nothing changed, if there's no way there.
    pub fn send(
        &self,
        commands: &mut Commands,
        pet: Entity,
        nav: &mut NavigationDestination,
        here: RoomId,
        goal_room: RoomId,
        goal: Vec2,
        avoid: impl Fn(RoomId) -> bool,
    ) -> bool {
        if goal_room == here {
            nav.0 = Some(goal);
            commands.entity(pet).remove::<Travel>();
            return true;
        }
        if floor_of(here).is_some() {
            return false;
        }
        let open = |id: RoomId| self.open(id) && (id == goal_room || !avoid(id));
        let Some(path) = route(&self.world.links, here, goal_room, open) else {
            return false;
        };
        let legs: VecDeque<Leg> = path
            .into_iter()
            .map(|(from, fa, fw, to, ta, tw)| Leg {
                from,
                exit: door_spot(fa, fw, self.map(from)),
                to,
                arrive: door_spot(ta, tw, self.map(to)),
            })
            .collect();
        nav.0 = legs.front().map(|l| l.exit);
        commands.entity(pet).insert(Travel { legs, goal });
        true
    }
}

/// Sends the selected pet where the player right-clicked.
fn send_pet(
    click: On<MoveClick>,
    mut commands: Commands,
    controller: Res<RtsController>,
    ways: Ways,
    doors: Query<(&Door, &RoomId)>,
    mut pets: Query<(&mut NavigationDestination, &RoomId), With<VirtualPet>>,
) {
    let Some(selected) = controller.selected_entity else {
        return;
    };
    let Ok((mut nav, &here)) = pets.get_mut(selected) else {
        return;
    };
    let (rooms, room_q, images, world) = (&ways.rooms, &ways.room_q, &ways.images, &ways.world);
    let room = |id: RoomId| ways.room(id);
    let map = |id: RoomId| ways.map(id);
    let open = |id: RoomId| ways.open(id);

    // Where to: through the door clicked, or the open room under the cursor.
    let through = click.door.and_then(|d| doors.get(d).ok()).filter(|(door, _)| open(door.target));
    let goal = if let Some((door, _)) = through {
        let wall = world
            .links
            .iter()
            .find_map(|l| {
                if l.a == door.target && l.a_anchor == door.target_anchor {
                    Some(l.a_wall)
                } else if l.b == door.target && l.b_anchor == door.target_anchor {
                    Some(l.b_wall)
                } else {
                    None
                }
            })
            .unwrap_or(Wall::Back);
        Some((door.target, door_spot(door.target_anchor, wall, map(door.target))))
    } else {
        room_q
            .iter()
            .filter(|r| open(r.id) || r.id == here)
            .filter(|r| {
                let d = (click.pos - r.center).abs();
                d.x <= r.half_size.x && d.y <= r.half_size.y
            })
            // Prefer the room whose floor was clicked, then the pet's own.
            .max_by_key(|r| {
                let local = click.pos - r.center;
                (images.get(&r.collision).is_some_and(|m| is_walkable(local, m)), r.id == here)
            })
            .map(|r| {
                let local = click.pos - r.center;
                (r.id, images.get(&r.collision).and_then(|m| nearest_walkable(local, m)).unwrap_or(local))
            })
    };
    let Some((goal_room, goal)) = goal else {
        // Not on any room: head that way within this one.
        if let Some(r) = room(here) {
            nav.0 = Some(click.pos - r.center);
        }
        commands.entity(selected).remove::<Travel>();
        return;
    };
    let _ = rooms;
    ways.send(&mut commands, selected, &mut nav, here, goal_room, goal, |_| false);
    commands.entity(selected).remove::<crate::tower::HeadingIn>();
}

/// Walks travelling pets through each door on their way.
fn follow_route(
    mut commands: Commands,
    rooms: Res<Rooms>,
    mut pets: Query<(Entity, &mut Transform, &mut NavigationDestination, &RoomId, &mut Travel)>,
) {
    for (entity, mut tf, mut nav, &room, mut travel) in &mut pets {
        if nav.0.is_some() {
            continue;
        }
        let Some(leg) = travel.legs.front().copied() else {
            commands.entity(entity).remove::<Travel>();
            continue;
        };
        let pos = tf.translation.truncate();
        let next_room = rooms.by_id.get(&leg.to).copied();
        // Moved elsewhere (thrown away, sent into the tower) or stuck short of
        // the door: the trip's off.
        let (true, Some(next_room)) = (room == leg.from && pos.distance(leg.exit) <= AT_DOOR, next_room) else {
            commands.entity(entity).remove::<Travel>();
            continue;
        };
        travel.legs.pop_front();
        tf.translation.x = leg.arrive.x;
        tf.translation.y = leg.arrive.y;
        nav.0 = Some(travel.legs.front().map_or(travel.goal, |l| l.exit));
        commands.entity(entity).insert((ChildOf(next_room), leg.to));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(a: u32, b: u32) -> DoorLink {
        DoorLink {
            a: RoomId(a),
            a_anchor: Vec2::new(a as f32, 0.0),
            a_wall: Wall::Right,
            b: RoomId(b),
            b_anchor: Vec2::new(b as f32, 1.0),
            b_wall: Wall::Left,
        }
    }

    #[test]
    fn routes_take_the_fewest_doors_through_open_rooms() {
        // 0 - 1 - 2 - 3, and a shortcut 0 - 4 - 3 through a locked room.
        let links = [link(0, 1), link(1, 2), link(2, 3), link(0, 4), link(4, 3)];
        let all = route(&links, RoomId(0), RoomId(3), |_| true).unwrap();
        assert_eq!(all.iter().map(|s| s.3.0).collect::<Vec<_>>(), vec![4, 3]);
        let without_4 = route(&links, RoomId(0), RoomId(3), |r| r != RoomId(4)).unwrap();
        assert_eq!(without_4.iter().map(|s| s.3.0).collect::<Vec<_>>(), vec![1, 2, 3]);
        // Walked backwards along a link, the ends swap.
        let back = route(&links, RoomId(2), RoomId(1), |_| true).unwrap();
        assert_eq!(back, vec![(RoomId(2), Vec2::new(2.0, 1.0), Wall::Left, RoomId(1), Vec2::new(1.0, 0.0), Wall::Right)]);
        assert_eq!(route(&links, RoomId(0), RoomId(0), |_| true), Some(vec![]));
        assert_eq!(route(&links, RoomId(0), RoomId(3), |r| r.0 < 2), None);
    }
}
