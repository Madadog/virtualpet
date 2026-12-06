//! Pixel-perfect outlines around sprites.
//!
//! Done on the CPU rather than in a shader: for each source image (every
//! animation frame included) we build, once, an outline image one pixel larger
//! on every side whose opaque pixels are exactly the empty pixels outside the
//! sprite that touch its silhouette (4-neighbour dilation of its alpha).
//! Enclosed holes, like the space under the fish tank's glass lid, aren't
//! "outside" and stay unoutlined. It is
//! drawn as a tinted child sprite just behind the original, so the outline sits
//! on the art's own pixel grid at any zoom, follows animation and flipping, and
//! needs no custom render pipeline (Bevy sprites can't take custom materials;
//! a shader outline would mean replacing them with `Mesh2d` + `Material2d` and
//! losing sprite anchors, flipping and sprite picking). The images are tiny and
//! cached by source, so the cost is a one-off scan per frame image.
//!
//! Add [`Outline`] to any [`Sprite`] entity to outline it; remove it to stop.
//! [`update_outlines`] decides who gets one: selected pets and dragged items get
//! the strong selection colour, and pets or items under the cursor a softer one.

use std::collections::HashMap;

use bevy::asset::{AssetId, RenderAssetUsages};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite::Anchor;

use crate::rts::{RtsSelected, Selectable};
use crate::{Carriable, CarriedByCursor};

/// Outline of a selected pet or a held item.
pub const SELECTED: Color = Color::srgb(1.0, 0.68, 0.08);
/// Outline of something under the cursor that can be clicked.
pub const HOVERED: Color = Color::srgba(1.0, 0.82, 0.4, 0.75);
/// Alpha at or below which a source pixel counts as empty.
const ALPHA_CUTOFF: f32 = 0.1;
/// The outline is drawn this far behind its sprite.
const OUTLINE_Z: f32 = -crate::depth::OVER * 0.1;

pub struct OutlinePlugin;

impl Plugin for OutlinePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OutlineCache>()
            .add_systems(Update, (track_hover, drop_stale_outlines))
            .add_systems(PostUpdate, (update_outlines, sync_outlines).chain());
    }
}

/// Outline this sprite in `0`.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Outline(pub Color);

/// A part of its parent drawn as a sprite of its own (a pile's upper
/// plates): outlined whenever its parent is, its outline behind the whole of
/// the parent, so the two make one silhouette.
#[derive(Component)]
pub struct OutlineWithParent;

/// The child sprite that draws an [`Outline`].
#[derive(Component)]
pub struct OutlineSprite;

/// Outline images by the image they outline, and the part of it drawn (a
/// sprite sheet's cell, from [`Sprite::rect`]).
#[derive(Resource, Default)]
struct OutlineCache(HashMap<(AssetId<Image>, Option<URect>), Handle<Image>>);

/// Asks picking to track hover on pets and items (it only does so for
/// entities carrying [`Hovered`]).
fn track_hover(
    mut commands: Commands,
    new: Query<Entity, (Or<(With<Selectable>, With<Carriable>)>, Without<Hovered>)>,
) {
    for entity in &new {
        commands.entity(entity).insert(Hovered::default());
    }
}

/// Gives selected pets, dragged items and hovered pets/items their outline.
fn update_outlines(
    mut commands: Commands,
    targets: Query<
        (Entity, Has<RtsSelected>, Has<CarriedByCursor>, Option<&Hovered>, Option<&Outline>),
        Or<(With<Selectable>, With<Carriable>)>,
    >,
    parts: Query<(Entity, &ChildOf, Option<&Outline>), With<OutlineWithParent>>,
) {
    // Parts follow their parent as it was last frame (its own change is
    // only applied below).
    for (entity, parent, current) in &parts {
        let wanted = targets.get(parent.parent()).ok().and_then(|(.., o)| o.copied());
        if wanted != current.copied() {
            match wanted {
                Some(o) => commands.entity(entity).try_insert(o),
                None => commands.entity(entity).try_remove::<Outline>(),
            };
        }
    }
    for (entity, selected, carried, hovered, current) in &targets {
        let wanted = if selected || carried {
            Some(SELECTED)
        } else if hovered.is_some_and(|h| h.0) {
            Some(HOVERED)
        } else {
            None
        };
        match (wanted, current) {
            (Some(color), Some(c)) if c.0 == color => {}
            (Some(color), _) => {
                commands.entity(entity).insert(Outline(color));
            }
            (None, Some(_)) => {
                commands.entity(entity).remove::<Outline>();
            }
            (None, None) => {}
        }
    }
}

/// Despawns the outline children that [`sync_outlines`] hid last frame
/// because their owner lost its [`Outline`].
///
/// Not done straight away in `PostUpdate`: Bevy's sprite renderer queues a
/// material insert there for every sprite that changed, and a despawn applied
/// first makes that insert fail (and panic). Here, in `Update`, they're gone
/// before it looks.
fn drop_stale_outlines(
    mut commands: Commands,
    outlined: Query<(), With<Outline>>,
    outline_sprites: Query<(Entity, &ChildOf), With<OutlineSprite>>,
) {
    for (entity, parent) in &outline_sprites {
        if !outlined.contains(parent.parent()) {
            commands.entity(entity).despawn();
        }
    }
}

/// Keeps each outlined sprite's outline child matching its current frame,
/// flip and anchor, and hides outline children whose parent lost [`Outline`]
/// (until [`drop_stale_outlines`] despawns them).
fn sync_outlines(
    mut commands: Commands,
    mut cache: ResMut<OutlineCache>,
    mut images: ResMut<Assets<Image>>,
    outlined: Query<(Entity, &Outline, &Sprite, &Anchor, &Transform, Has<OutlineWithParent>, Option<&Children>)>,
    mut outline_sprites: Query<
        (&ChildOf, &mut Sprite, &mut Anchor, &mut Visibility),
        (With<OutlineSprite>, Without<Outline>),
    >,
) {
    for (parent, _, _, mut vis) in &mut outline_sprites {
        if !outlined.contains(parent.parent()) {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
    for (entity, outline, sprite, anchor, tf, part, kids) in &outlined {
        // A part's outline goes behind its parent, not just behind itself.
        let z = if part { OUTLINE_Z - tf.translation.z } else { OUTLINE_Z };
        let id = sprite.image.id();
        let Some(source) = images.get(id) else {
            continue; // not loaded yet
        };
        // Only the part of the image the sprite draws, or a sheet's other
        // cells get outlined beside it.
        let region = sprite.rect.map(|r| r.as_urect());
        let full = URect::from_corners(UVec2::ZERO, source.size());
        let part = region.map_or(full, |r| r.intersect(full));
        let size = part.size().as_vec2();
        let key = (id, region);
        let handle = match cache.0.get(&key) {
            Some(h) => h.clone(),
            None => {
                let image = outline_region(source, part);
                let handle = images.add(image);
                cache.0.insert(key, handle.clone());
                handle
            }
        };
        let child_anchor = Anchor(padded_anchor(anchor.0, size));
        let existing = kids
            .into_iter()
            .flat_map(|k| k.iter())
            .find(|c| outline_sprites.contains(*c));
        match existing {
            Some(child) => {
                let (_, mut s, mut a, mut vis) = outline_sprites.get_mut(child).unwrap();
                // Only touch what differs, so the sprite isn't re-uploaded
                // every frame.
                if s.image != handle || s.flip_x != sprite.flip_x || s.flip_y != sprite.flip_y || s.color != outline.0 {
                    s.image = handle;
                    s.flip_x = sprite.flip_x;
                    s.flip_y = sprite.flip_y;
                    s.color = outline.0;
                }
                if *a != child_anchor {
                    *a = child_anchor;
                }
                vis.set_if_neq(Visibility::Inherited);
            }
            None => {
                commands.spawn((
                    Sprite {
                        image: handle,
                        color: outline.0,
                        flip_x: sprite.flip_x,
                        flip_y: sprite.flip_y,
                        ..default()
                    },
                    child_anchor,
                    Transform::from_xyz(0.0, 0.0, z),
                    OutlineSprite,
                    ChildOf(entity),
                ));
            }
        }
    }
}

/// The anchor that lines a 1px-padded copy of an image up with the original
/// drawn with `anchor`: the same point of the art lands on the transform.
fn padded_anchor(anchor: Vec2, size: Vec2) -> Vec2 {
    ((anchor + 0.5) * size + 1.0) / (size + 2.0) - 0.5
}

/// The whole of `source` outlined (see [`outline_region`]).
#[cfg(test)]
fn outline_image(source: &Image) -> Image {
    outline_region(source, URect::from_corners(UVec2::ZERO, source.size()))
}

/// White, 1px-padded outline of the outer silhouette of `part` of `source`
/// (a sprite sheet's cell, or all of it): empty pixels that can reach the
/// border through empty pixels, and touch a solid one.
fn outline_region(source: &Image, part: URect) -> Image {
    let (w, h) = (part.width() as i32, part.height() as i32);
    let solid = |x: i32, y: i32| {
        x >= 0
            && y >= 0
            && x < w
            && y < h
            && source
                .get_color_at(part.min.x + x as u32, part.min.y + y as u32)
                .is_ok_and(|c| c.alpha() > ALPHA_CUTOFF)
    };
    let (ow, oh) = (w + 2, h + 2);
    // Flood the empty space from the padding's corner (always empty).
    let index = |ox: i32, oy: i32| (oy * ow + ox) as usize;
    let mut outside = vec![false; (ow * oh) as usize];
    let mut stack = vec![(0, 0)];
    outside[0] = true;
    while let Some((ox, oy)) = stack.pop() {
        for (nx, ny) in [(ox - 1, oy), (ox + 1, oy), (ox, oy - 1), (ox, oy + 1)] {
            if nx < 0 || ny < 0 || nx >= ow || ny >= oh || outside[index(nx, ny)] {
                continue;
            }
            if !solid(nx - 1, ny - 1) {
                outside[index(nx, ny)] = true;
                stack.push((nx, ny));
            }
        }
    }
    let mut data = Vec::with_capacity((ow * oh * 4) as usize);
    for oy in 0..oh {
        for ox in 0..ow {
            let (x, y) = (ox - 1, oy - 1);
            let edge = outside[index(ox, oy)]
                && (solid(x - 1, y) || solid(x + 1, y) || solid(x, y - 1) || solid(x, y + 1));
            data.extend_from_slice(if edge { &[255, 255, 255, 255] } else { &[0, 0, 0, 0] });
        }
    }
    Image::new(
        Extent3d { width: ow as u32, height: oh as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::all(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: u32, h: u32, solid: &[(u32, u32)]) -> Image {
        let mut data = vec![0u8; (w * h * 4) as usize];
        for &(x, y) in solid {
            let i = ((y * w + x) * 4) as usize;
            data[i..i + 4].copy_from_slice(&[10, 20, 30, 255]);
        }
        Image::new(
            Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::all(),
        )
    }

    fn solid_pixels(img: &Image) -> Vec<(u32, u32)> {
        let mut out = vec![];
        for y in 0..img.height() {
            for x in 0..img.width() {
                if img.get_color_at(x, y).unwrap().alpha() > 0.5 {
                    out.push((x, y));
                }
            }
        }
        out
    }

    #[test]
    fn outline_is_the_four_neighbour_ring() {
        // One opaque pixel in the middle of a 3x3 image.
        let out = outline_image(&image(3, 3, &[(1, 1)]));
        assert_eq!((out.width(), out.height()), (5, 5));
        // Padded coordinates: the pixel is at (2,2); its ring is the 4 neighbours.
        assert_eq!(solid_pixels(&out), vec![(2, 1), (1, 2), (3, 2), (2, 3)]);
    }

    #[test]
    fn outline_hugs_shapes_touching_the_border() {
        // A full-width bar along the top edge: the outline runs above it in the
        // padding, beside its ends, and below it; never over the bar itself.
        let out = outline_image(&image(2, 2, &[(0, 0), (1, 0)]));
        assert_eq!(solid_pixels(&out), vec![(1, 0), (2, 0), (0, 1), (3, 1), (1, 2), (2, 2)]);
    }

    #[test]
    fn enclosed_holes_are_not_outlined() {
        // A 3x3 ring with a hole in the middle: only the outer ring is traced.
        let ring: Vec<_> =
            (0..3).flat_map(|y| (0..3).map(move |x| (x, y))).filter(|&p| p != (1, 1)).collect();
        let out = outline_image(&image(3, 3, &ring));
        // Padded centre (2,2) is the hole.
        assert!(!solid_pixels(&out).contains(&(2, 2)), "hole was outlined");
        assert_eq!(solid_pixels(&out).len(), 12, "outer ring should be 3 per side");
    }

    #[test]
    fn a_sheet_cell_is_outlined_alone() {
        // Two 3x3 cells side by side, a dot in the middle of each.
        let sheet = image(6, 3, &[(1, 1), (4, 1)]);
        let cell = outline_region(&sheet, URect::new(3, 0, 6, 3));
        assert_eq!((cell.width(), cell.height()), (5, 5), "one cell, padded");
        assert_eq!(solid_pixels(&cell), vec![(2, 1), (1, 2), (3, 2), (2, 3)], "only its own dot");
    }

    #[test]
    fn padded_anchor_keeps_the_art_aligned() {
        // Centre anchor stays the centre.
        assert_eq!(padded_anchor(Vec2::ZERO, Vec2::new(25.0, 54.0)), Vec2::ZERO);
        // Bottom-centre (pets): the original's bottom edge sits 1px above the
        // padded image's bottom edge.
        let a = padded_anchor(Vec2::new(0.0, -0.5), Vec2::new(25.0, 54.0));
        assert_eq!(a.x, 0.0);
        assert!(((a.y + 0.5) * 56.0 - 1.0).abs() < 1e-5);
    }
}
