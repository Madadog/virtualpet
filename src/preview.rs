//! With something to put down in hand, a faded copy of it shows where a
//! click would put it: on the floor spot under the cursor, or in red where
//! it can't go (see [`crate::tools`] for the putting down itself).

use bevy::picking::hover::HoverMap;
use bevy::prelude::*;
use bevy::sprite::Anchor;

use crate::inventory::{Inventory, Item, SlotDrag, Tool};
use crate::tools::{Busy, Floors, footprint, hovering, pointer_busy};
use crate::virtualpet::{PetLook, VirtualPet};

/// Drawn over everything in the world, dimmed rooms included, like a dragged
/// item's ghost.
const PREVIEW_Z: f32 = crate::room::DIM_Z + 4.0;
const PREVIEW_ALPHA: f32 = 0.55;
/// Where it can't go.
const PREVIEW_NO: Color = Color::srgba(1.0, 0.25, 0.2, 0.55);

pub struct PreviewPlugin;

impl Plugin for PreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, preview_placement.after(crate::inventory::InventorySet));
    }
}

/// The preview, and what it's a preview of.
#[derive(Component)]
struct PlacePreview(Item);

/// One sprite of a thing as it stands in the world: its art, the part of it
/// drawn, how it's anchored, and how it's set on the thing.
struct Layer {
    path: String,
    rect: Option<Rect>,
    anchor: Vec2,
    offset: Vec3,
    turn: f32,
    flip_y: bool,
}

impl Layer {
    fn new(path: impl Into<String>, anchor: Vec2) -> Self {
        Self { path: path.into(), rect: None, anchor, offset: Vec3::ZERO, turn: 0.0, flip_y: false }
    }

    fn over(mut self, z: f32) -> Self {
        self.offset.z = z;
        self
    }
}

/// How `item` looks put down: the sprites the real thing is drawn with (see
/// [`crate::spawn_item`] and friends), without what moves (the fish).
fn layers(item: Item) -> Vec<Layer> {
    let bottom = Anchor::BOTTOM_CENTER.0;
    match item {
        Item::Hand | Item::Trash => vec![],
        Item::Food => vec![
            Layer::new("obj/plate.png", bottom),
            Layer::new("obj/food_pellets.png", bottom).over(crate::depth::OVER),
        ],
        Item::Plate => vec![Layer::new("obj/plate.png", bottom)],
        Item::Treadmill => vec![
            Layer::new("obj/treadmill_0.png", crate::TREADMILL_ANCHOR),
            Layer::new("obj/treadmill_front.png", crate::TREADMILL_ANCHOR).over(crate::depth::OVER * 3.0),
        ],
        Item::FishTank => vec![
            Layer::new("obj/fish_tank.png", bottom),
            Layer::new("obj/fish_tank_front.png", bottom).over(crate::fish::FRONT_Z),
        ],
        Item::Feeder => vec![Layer::new("obj/feeder.png", bottom)],
        Item::Wall => vec![Layer::new("obj/wall.png", bottom)],
        Item::Shard => vec![Layer::new("obj/plate_shard_0.png", bottom)],
        Item::Remains(look, _) => {
            // Lying down, as `habits::spawn_remains` lays them.
            let path = format!("obj/{}_idle1.png", look.sprite_prefix());
            if look == PetLook::Retriever {
                vec![Layer { flip_y: true, ..Layer::new(path, Vec2::new(0.0, -0.5)) }]
            } else {
                vec![Layer { turn: std::f32::consts::FRAC_PI_2, ..Layer::new(path, Vec2::new(-0.3, 0.0)) }]
            }
        }
        Item::Gear(gear) => {
            let icon = gear.icon();
            vec![Layer { rect: icon.rect, ..Layer::new(icon.path, bottom) }]
        }
    }
}

/// Shows where the thing in hand would go: over the floor spot it would be
/// put down on, or red at the cursor where it can't be. Hidden over UI, doors
/// and the like, over a pet with gear in hand (it'd be put on), and while a
/// slot's being dragged (that has its own icon).
#[allow(clippy::too_many_arguments)]
fn preview_placement(
    mut commands: Commands,
    tool: Res<Tool>,
    inv: Res<Inventory>,
    drag: Res<SlotDrag>,
    hover: Res<HoverMap>,
    busy: Query<(), Busy>,
    pets: Query<(), With<VirtualPet>>,
    floors: Floors,
    assets: Res<AssetServer>,
    mut preview: Query<(Entity, &PlacePreview, &mut Transform, &mut Visibility)>,
    mut sprites: Query<&mut Sprite, With<PreviewPart>>,
) {
    let item = tool.0;
    let fits = footprint(item);
    let shown = fits.is_some()
        && inv.held() == item
        && drag.dragging().is_none()
        && !pointer_busy(&hover, &busy)
        && !(item.gear().is_some() && hovering(&hover, &pets));
    let cursor = floors.cursor();
    // Where it'd go, and whether it can.
    let spot = fits.and_then(|f| floors.under_cursor(f)).map(|(_, _, _, world)| world.round());
    let at = spot.or(cursor);

    // A preview of something else: start again.
    let current = preview.iter().next().map(|(e, p, ..)| (e, p.0));
    if let Some((e, was)) = current
        && (was != item || !shown)
    {
        commands.entity(e).try_despawn();
    }
    let Some(at) = at.filter(|_| shown) else {
        return;
    };
    let tint = if spot.is_some() { Color::WHITE.with_alpha(PREVIEW_ALPHA) } else { PREVIEW_NO };
    if let Some((e, was)) = current
        && was == item
    {
        if let Ok((_, _, mut tf, mut vis)) = preview.get_mut(e) {
            tf.translation = at.extend(PREVIEW_Z);
            vis.set_if_neq(Visibility::Inherited);
        }
        for mut sprite in &mut sprites {
            if sprite.color != tint {
                sprite.color = tint;
            }
        }
        return;
    }
    commands
        .spawn((
            PlacePreview(item),
            Transform::from_translation(at.extend(PREVIEW_Z)),
            Visibility::Inherited,
            Pickable::IGNORE,
        ))
        .with_children(|root| {
            for layer in layers(item) {
                root.spawn((
                    Sprite {
                        image: assets.load(layer.path),
                        rect: layer.rect,
                        flip_y: layer.flip_y,
                        color: tint,
                        ..default()
                    },
                    Anchor(layer.anchor),
                    Transform::from_translation(layer.offset).with_rotation(Quat::from_rotation_z(layer.turn)),
                    Pickable::IGNORE,
                    PreviewPart,
                ));
            }
        });
}

/// One of a [`PlacePreview`]'s sprites.
#[derive(Component)]
struct PreviewPart;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_can_be_put_down_has_a_look() {
        use crate::gear::{Gear, GearKind};
        let things = [
            Item::Food,
            Item::Plate,
            Item::Treadmill,
            Item::FishTank,
            Item::Feeder,
            Item::Wall,
            Item::Shard,
            Item::Remains(PetLook::Girl, 1),
            Item::Remains(PetLook::Retriever, 2),
            Item::Gear(Gear::new(GearKind::Dagger, 1)),
        ];
        for item in things {
            assert!(footprint(item).is_some(), "{item:?} can be put down");
            assert!(!layers(item).is_empty(), "{item:?} has a preview");
        }
        assert!(layers(Item::Hand).is_empty() && layers(Item::Trash).is_empty());
    }
}
