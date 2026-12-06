//! Walls you can buy and put down: a low panel standing across the floor
//! that pets can't walk through (they slide along it, or stop at it). It
//! blocks nothing else: items go over it, and the cursor reaches past it.

use bevy::prelude::*;
use bevy::sprite::Anchor;

use crate::depth::{ShadowCaster, YSort};
use crate::room::RoomId;
use crate::{Carriable, CarriableKind, CarriedByCursor};

/// The floor a wall stands on, from its spot (the middle of its bottom
/// edge): its width, and from a little in front of it to a little behind.
const HALF_WIDTH: f32 = 21.0;
const FRONT: f32 = 2.0;
const BACK: f32 = 5.0;

/// A wall standing in a room.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Barrier;

pub fn spawn_wall(commands: &mut Commands, room: Entity, assets: &AssetServer, room_id: RoomId, at: Vec2) {
    commands.spawn((
        Sprite::from_image(assets.load("obj/wall.png")),
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(at.x, at.y, 0.45),
        YSort::default(),
        ShadowCaster { width: 44 },
        Carriable { weight: 3 },
        Pickable::default(),
        Barrier,
        CarriableKind::Wall,
        room_id,
        ChildOf(room),
    ));
}

/// Whether a wall standing at `wall` covers the floor at `p`.
pub fn covers(wall: Vec2, p: Vec2) -> bool {
    let d = p - wall;
    d.x.abs() <= HALF_WIDTH && d.y >= -FRONT && d.y <= BACK
}

/// The walls standing in each room (not one being dragged), for movement.
pub type Walls<'w, 's> =
    Query<'w, 's, (&'static Transform, &'static RoomId), (With<Barrier>, Without<CarriedByCursor>)>;

/// Whether any wall standing in `room` covers `p` (room-local).
pub fn blocked(walls: &Walls, room: RoomId, p: Vec2) -> bool {
    walls.iter().any(|(tf, r)| *r == room && covers(tf.translation.truncate(), p))
}

/// The nearest spot to `p` off every wall in `room`: straight out in front
/// of or behind the wall it's in, whichever is nearer.
pub fn step_off(walls: &Walls, room: RoomId, p: Vec2) -> Vec2 {
    let mut at = p;
    for _ in 0..4 {
        let Some((tf, _)) = walls.iter().find(|(tf, r)| **r == room && covers(tf.translation.truncate(), at)) else {
            break;
        };
        let wall = tf.translation.truncate();
        let (front, back) = (wall.y - FRONT - 1.0, wall.y + BACK + 1.0);
        at.y = if at.y - front < back - at.y { front } else { back };
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_covers_a_strip_of_floor() {
        let wall = Vec2::new(10.0, -40.0);
        assert!(covers(wall, wall));
        assert!(covers(wall, wall + Vec2::new(-20.0, 4.0)));
        assert!(!covers(wall, wall + Vec2::new(23.0, 0.0)), "past its end");
        assert!(!covers(wall, wall + Vec2::new(0.0, -6.0)), "in front");
        assert!(!covers(wall, wall + Vec2::new(0.0, 8.0)), "behind");
    }
}
