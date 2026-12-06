//! Stat cards: a little panel above a pet's head with its name, level and its
//! health, energy, happiness and XP bars. Each pet has one. It shows while
//! the pet's under the cursor or selected (in the focused room), while any
//! of its health, energy or happiness is run right down, and for a few
//! seconds after something happens to it ([`raise`]): a meal, a level, a
//! change of mood (see [`crate::moods`]).

use std::collections::HashMap;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::behavior::PetActivity;
use crate::room::{RoomId, Rooms};
use crate::rts::RtsController;
use crate::virtualpet::{STAT_MAX, VirtualPet, xp_to_next};

const CARD_BG: Color = Color::srgba(0.16, 0.12, 0.08, 0.88);
const CARD_BORDER: Color = Color::srgb(0.55, 0.42, 0.2);
const CARD_BORDER_SELECTED: Color = Color::srgb(1.0, 0.86, 0.3);
/// The border of a card raised because a stat has run out.
const CARD_BORDER_ALERT: Color = Color::srgb(0.9, 0.3, 0.25);
/// How long a raised card stays up, in seconds.
const RAISE_SECS: f32 = 3.0;
const NAME: Color = Color::srgb(1.0, 0.86, 0.3);
const TEXT: Color = Color::srgb(0.93, 0.9, 0.85);
const BAR_BG: Color = Color::srgba(0.0, 0.0, 0.0, 0.45);
const BAR_WIDTH: f32 = 72.0;
const BAR_HEIGHT: f32 = 8.0;
/// Gap between the top of the pet's sprite and the card, in screen px.
const ABOVE_HEAD: f32 = 6.0;

pub struct PetCardPlugin;

impl Plugin for PetCardPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (add_cards, raise_on_news))
            .add_systems(PostUpdate, (count_down, update_cards).chain());
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stat {
    Health,
    Energy,
    Happiness,
    /// XP toward the next level.
    Xp,
}

impl Stat {
    const ALL: [Stat; 4] = [Stat::Health, Stat::Energy, Stat::Happiness, Stat::Xp];

    fn icon(self) -> &'static str {
        match self {
            Stat::Health => "♥",
            Stat::Energy => "⚡",
            Stat::Happiness => "☺",
            Stat::Xp => "★",
        }
    }

    fn color(self) -> Color {
        match self {
            Stat::Health => Color::srgb_u8(230, 70, 70),
            Stat::Energy => Color::srgb_u8(250, 200, 60),
            Stat::Happiness => Color::srgb_u8(240, 120, 180),
            Stat::Xp => Color::srgb_u8(120, 180, 255),
        }
    }

    fn max(self, pet: &VirtualPet) -> f32 {
        match self {
            Stat::Health => pet.max_health(),
            Stat::Energy => pet.max_energy(),
            Stat::Happiness => STAT_MAX,
            Stat::Xp => xp_to_next(pet.level) as f32,
        }
    }

    fn of(self, pet: &VirtualPet) -> f32 {
        match self {
            Stat::Health => pet.health,
            Stat::Energy => pet.energy,
            Stat::Happiness => pet.happiness,
            Stat::Xp => pet.xp as f32,
        }
    }
}

/// The card of `pet`.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct PetCard {
    pet: Entity,
}

/// A pet whose card is up for another this many seconds.
#[derive(Component, Clone, Copy)]
struct Raised(f32);

/// Puts `pet`'s card up for a few seconds.
pub fn raise(commands: &mut Commands, pet: Entity) {
    commands.entity(pet).try_insert(Raised(RAISE_SECS));
}

#[derive(Component)]
struct CardName;
#[derive(Component)]
struct StatFill(Stat);
#[derive(Component)]
struct StatValue(Stat);

/// Makes a card for each new pet.
fn add_cards(mut commands: Commands, assets: Res<AssetServer>, pets: Query<Entity, Added<VirtualPet>>) {
    let font = TextFont {
        font: assets.load("fonts/unifont-16.0.03.otf").into(),
        font_size: FontSize::Px(16.0),
        ..default()
    };
    for pet in &pets {
        let root = commands
            .spawn((
                Node {
                    display: Display::None,
                    position_type: PositionType::Absolute,
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                    row_gap: Val::Px(1.0),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..default()
                },
                BackgroundColor(CARD_BG),
                BorderColor::all(CARD_BORDER),
                GlobalZIndex(10),
                Pickable::IGNORE,
                PetCard { pet },
            ))
            .id();
        commands.spawn((Text::default(), font.clone(), TextColor(NAME), Pickable::IGNORE, CardName, ChildOf(root)));
        for stat in Stat::ALL {
            commands.spawn((
                Node { align_items: AlignItems::Center, column_gap: Val::Px(4.0), ..default() },
                Pickable::IGNORE,
                ChildOf(root),
                children![
                    (
                        Text::new(stat.icon()),
                        font.clone(),
                        TextColor(stat.color()),
                        Node { width: Val::Px(16.0), ..default() },
                        Pickable::IGNORE,
                    ),
                    (
                        Node { width: Val::Px(BAR_WIDTH), height: Val::Px(BAR_HEIGHT), ..default() },
                        BackgroundColor(BAR_BG),
                        Pickable::IGNORE,
                        children![(
                            Node { width: Val::Percent(0.0), height: Val::Percent(100.0), ..default() },
                            BackgroundColor(stat.color()),
                            Pickable::IGNORE,
                            StatFill(stat),
                        )],
                    ),
                    (
                        Text::default(),
                        font.clone(),
                        TextColor(TEXT),
                        Node { width: Val::Px(36.0), justify_content: JustifyContent::End, ..default() },
                        Pickable::IGNORE,
                        StatValue(stat),
                    ),
                ],
            ));
        }
    }
}

/// Raised cards come down when their time's up.
fn count_down(mut commands: Commands, time: Res<Time>, mut raised: Query<(Entity, &mut Raised)>) {
    for (entity, mut raised) in &mut raised {
        raised.0 -= time.delta_secs();
        if raised.0 <= 0.0 {
            commands.entity(entity).remove::<Raised>();
        }
    }
}

/// Raises a pet's card when it sits down to a meal or goes up a level.
fn raise_on_news(
    mut commands: Commands,
    pets: Query<(Entity, &VirtualPet, &PetActivity)>,
    mut last: Local<HashMap<Entity, (u32, PetActivity)>>,
) {
    last.retain(|e, _| pets.contains(*e));
    for (entity, pet, &activity) in &pets {
        let now = (pet.level, activity);
        if let Some((level, was)) = last.insert(entity, now) {
            if pet.level > level || (activity == PetActivity::Eating && was != PetActivity::Eating) {
                raise(&mut commands, entity);
            }
        }
    }
}

/// Whether any of `pet`'s health, energy or happiness has run out.
fn run_out(pet: &VirtualPet) -> bool {
    pet.health <= 0.0 || pet.energy <= 0.0 || pet.happiness <= 0.0
}

/// Shows the cards that should be up, fills in their stats and keeps each
/// above its pet's head.
fn update_cards(
    ui: Res<UiScale>,
    mut commands: Commands,
    controller: Res<RtsController>,
    rooms: Res<Rooms>,
    camera: Query<(&Camera, &GlobalTransform), With<crate::room::CameraController>>,
    images: Res<Assets<Image>>,
    pets: Query<(&VirtualPet, &RoomId, &GlobalTransform, &Sprite, Option<&Hovered>, Has<Raised>)>,
    mut cards: Query<(Entity, &PetCard, &mut Node, &ComputedNode, &mut BorderColor, &mut GlobalZIndex)>,
    children: Query<&Children>,
    mut names: Query<&mut Text, (With<CardName>, Without<StatValue>)>,
    mut fills: Query<(&StatFill, &mut Node), Without<PetCard>>,
    mut values: Query<(&StatValue, &mut Text), Without<CardName>>,
) {
    let Ok((cam, cam_tf)) = camera.single() else {
        return;
    };
    for (card_entity, card, mut node, computed, mut border, mut z) in &mut cards {
        let Ok((pet, room, tf, sprite, hovered, raised)) = pets.get(card.pet) else {
            // Its pet's gone.
            commands.entity(card_entity).despawn();
            continue;
        };
        let hovered = hovered.is_some_and(|h| h.0);
        let selected = controller.selected_entity == Some(card.pet) && *room == rooms.current;
        let alert = run_out(pet);
        if !(hovered || selected || raised || alert) {
            if node.display != Display::None {
                node.display = Display::None;
            }
            continue;
        }
        let want = if selected {
            CARD_BORDER_SELECTED
        } else if alert {
            CARD_BORDER_ALERT
        } else {
            CARD_BORDER
        };
        if border.top != want {
            *border = BorderColor::all(want);
        }
        // The card under the cursor goes on top, then the selected one.
        let layer = GlobalZIndex(if hovered { 12 } else if selected { 11 } else { 10 });
        if *z != layer {
            *z = layer;
        }
        // Pets stand on their feet (bottom-centre anchor); the card sits over
        // the top of the sprite.
        let height = images.get(&sprite.image).map_or(32.0, |i| i.height() as f32);
        let head = tf.translation() + Vec3::new(0.0, height * tf.scale().y, 0.0);
        let Ok(at) = cam.world_to_viewport(cam_tf, head).map(|at| at / ui.0) else {
            if node.display != Display::None {
                node.display = Display::None;
            }
            continue;
        };
        let size = computed.size() * computed.inverse_scale_factor();
        node.display = Display::Flex;
        node.left = Val::Px((at.x - size.x / 2.0).round());
        node.top = Val::Px((at.y - size.y - ABOVE_HEAD).round());

        for child in children.iter_descendants(card_entity) {
            if let Ok(mut text) = names.get_mut(child) {
                let want = format!("{} · Lv {}", pet.name, pet.level);
                if text.0 != want {
                    text.0 = want;
                }
            }
            if let Ok((fill, mut fill_node)) = fills.get_mut(child) {
                let pct = (fill.0.of(pet) / fill.0.max(pet) * 100.0).clamp(0.0, 100.0);
                if fill_node.width != Val::Percent(pct) {
                    fill_node.width = Val::Percent(pct);
                }
            }
            if let Ok((value, mut text)) = values.get_mut(child) {
                let want = format!("{:.0}", value.0.of(pet).clamp(0.0, value.0.max(pet)));
                if text.0 != want {
                    text.0 = want;
                }
            }
        }
    }
}
