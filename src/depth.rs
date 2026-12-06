//! Depth: what's drawn over what in a room, and shadows.
//!
//! Things in a room stand on its floor at their position (their sprites are
//! anchored at the bottom), and whatever stands nearer the front (lower `y`)
//! is drawn over what stands behind it ([`YSort`]). Their children keep small
//! offsets from them (food on its plate, a hat on a head), well under the
//! gap one pixel of floor makes, so a thing and its parts sort as one.
//!
//! Shadows ([`ShadowCaster`]) and other marks on the floor ([`FloorDecal`])
//! are drawn on the floor, under everything standing on it.
//!
//! Bevy draws sprites in the order of their depth as it was when it last
//! queued them, which is only when they're first seen or their look changes,
//! not when they move ([`requeue_moved_sprites`] makes it look again).

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite::Anchor;
use bevy::sprite_render::{MeshMaterial2d, SpriteMeshMaterial, check_entities_needing_specialization};
use bevy::transform::TransformSystems;

use crate::CarriedByCursor;

/// Sorted things get `z` from `SORT_BASE - y * SORT_SCALE`: rooms are a few
/// hundred px tall, so this stays between the room's own art (z < 1) and the
/// dragged item and other rooms' dimming (z 40 and up).
const SORT_BASE: f32 = 20.0;
const SORT_SCALE: f32 = 0.02;
/// Where marks on the floor are drawn: over the room's art, under anything
/// standing in it.
pub const FLOOR_Z: f32 = 5.0;
/// A child drawn just over or under its parent (a pixel of floor is
/// `SORT_SCALE`).
pub const OVER: f32 = 0.002;

/// The `z` of something standing at room-local `y`.
pub fn sort_z(y: f32) -> f32 {
    SORT_BASE - y * SORT_SCALE
}

/// Drawn in front of what stands behind it. `bias` breaks ties: a pet
/// standing on a treadmill's spot is over the treadmill but under its near
/// rail.
#[derive(Component, Clone, Copy, Default)]
pub struct YSort {
    pub bias: f32,
}

/// Lies flat on the floor under its parent, whatever the parent's depth or
/// turn.
#[derive(Component, Clone, Copy, Default)]
pub struct FloorDecal;

/// Casts a shadow `width` px wide at its feet.
#[derive(Component, Clone, Copy)]
pub struct ShadowCaster {
    pub width: u32,
}

/// The shadow drawn under a [`ShadowCaster`].
#[derive(Component)]
pub struct Shadow;

/// Shadow ellipses, by width.
#[derive(Resource, Default)]
struct ShadowArt(HashMap<u32, Handle<Image>>);

pub struct DepthPlugin;

impl Plugin for DepthPlugin {
    fn build(&self, app: &mut App) {
        // Shadows are added once the frame's despawns have gone through, so
        // a shot that's gone as soon as it's fired doesn't get one.
        app.init_resource::<ShadowArt>().add_systems(
            PostUpdate,
            (
                (add_shadows, sort_depth, pin_decals).chain().before(TransformSystems::Propagate),
                requeue_moved_sprites
                    .after(TransformSystems::Propagate)
                    .before(check_entities_needing_specialization::<SpriteMeshMaterial>),
            ),
        );
    }
}

/// A soft dark ellipse `width` px wide, a third as tall.
fn shadow_image(width: u32) -> Image {
    let w = width.max(3);
    let h = (w / 3).max(2);
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let dx = (x as f32 + 0.5) / w as f32 * 2.0 - 1.0;
            let dy = (y as f32 + 0.5) / h as f32 * 2.0 - 1.0;
            let r = dx * dx + dy * dy;
            // Darker in the middle, a step lighter round the rim.
            let a = if r <= 0.45 { 70 } else if r <= 1.0 { 40 } else { 0 };
            data.extend_from_slice(&[20, 16, 24, a]);
        }
    }
    Image::new(
        Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    )
}

/// Gives each new shadow caster its shadow.
fn add_shadows(
    mut commands: Commands,
    mut art: ResMut<ShadowArt>,
    mut images: ResMut<Assets<Image>>,
    casters: Query<(Entity, &ShadowCaster), Added<ShadowCaster>>,
) {
    for (entity, caster) in &casters {
        let image = art.0.entry(caster.width).or_insert_with(|| images.add(shadow_image(caster.width))).clone();
        // Unless it's gone already (a shot that hit as it was fired).
        commands.entity(entity).queue_silenced(move |mut caster: EntityWorldMut| {
            caster.with_child((
                Sprite::from_image(image),
                Anchor::CENTER,
                Transform::default(),
                Pickable::IGNORE,
                FloorDecal,
                Shadow,
            ));
        });
    }
}

/// Sets every sorted thing's depth from where it stands. Something being
/// dragged is drawn over the room instead (see [`crate::carry_follow_cursor`]).
fn sort_depth(mut things: Query<(&mut Transform, &YSort), Without<CarriedByCursor>>) {
    for (mut tf, sort) in &mut things {
        let z = sort_z(tf.translation.y) + sort.bias;
        if tf.translation.z != z {
            tf.translation.z = z;
        }
    }
}

/// Has Bevy queue again any sprite whose depth changed since it was last
/// queued, so it's drawn in its new place among the others.
///
/// Bevy works out a sprite's place in the draw order when it queues it to be
/// drawn, and only queues a sprite again when it's first seen or its
/// material changes (a new image, colour, flip...), not when it moves. A
/// pet's animation changes its image every few frames, but its hat doesn't
/// change at all: the hat kept the place it had when it was put on, and
/// could end up drawn under the pet it's on. Marking the material changed is
/// what makes Bevy queue it again.
fn requeue_moved_sprites(
    mut sprites: Query<(Entity, &GlobalTransform, &mut MeshMaterial2d<SpriteMeshMaterial>), Changed<GlobalTransform>>,
    mut queued: Local<HashMap<Entity, f32>>,
    mut removed: RemovedComponents<MeshMaterial2d<SpriteMeshMaterial>>,
) {
    for entity in removed.read() {
        queued.remove(&entity);
    }
    for (entity, tf, mut material) in &mut sprites {
        let z = tf.translation().z;
        if queued.insert(entity, z).is_some_and(|was| was != z) {
            material.set_changed();
        }
    }
}

/// Keeps floor marks on the floor under their parent: at [`FLOOR_Z`], and
/// level however the parent is turned (a pet lying down).
fn pin_decals(
    parents: Query<&Transform, Without<FloorDecal>>,
    mut decals: Query<(&ChildOf, &mut Transform), With<FloorDecal>>,
) {
    for (parent, mut tf) in &mut decals {
        let Ok(p) = parents.get(parent.parent()) else {
            continue;
        };
        let z = FLOOR_Z - p.translation.z;
        let turn = p.rotation.inverse();
        if tf.translation.z != z {
            tf.translation.z = z;
        }
        if tf.rotation != turn {
            tf.rotation = turn;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearer_things_are_drawn_over_further_ones() {
        assert!(sort_z(-50.0) > sort_z(-49.0));
        // A pixel apart is more than a child's offset.
        assert!(sort_z(-50.0) - sort_z(-49.0) > OVER * 4.0);
        // Rooms' contents stay over the floor marks and under the dimming.
        for y in [-300.0, 300.0] {
            assert!(sort_z(y) > FLOOR_Z && sort_z(y) < crate::room::DIM_Z && sort_z(y) < crate::CARRIED_Z);
        }
    }
}
