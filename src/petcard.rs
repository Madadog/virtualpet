//! Stat cards: a little panel above a pet's head with its name, level and its
//! health, energy, happiness and XP bars. One follows the pet under the cursor, another
//! the selected pet while it's in the focused room.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::room::{RoomId, Rooms};
use crate::rts::RtsController;
use crate::virtualpet::{STAT_MAX, VirtualPet, xp_to_next};

const CARD_BG: Color = Color::srgba(0.16, 0.12, 0.08, 0.88);
const CARD_BORDER: Color = Color::srgb(0.55, 0.42, 0.2);
const CARD_BORDER_SELECTED: Color = Color::srgb(1.0, 0.86, 0.3);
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
        app.add_systems(Startup, setup_cards).add_systems(PostUpdate, update_cards);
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

/// Which pet a card follows.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum PetCard {
    Hovered,
    Selected,
}

#[derive(Component)]
struct CardName;
#[derive(Component)]
struct StatFill(Stat);
#[derive(Component)]
struct StatValue(Stat);

fn setup_cards(mut commands: Commands, assets: Res<AssetServer>) {
    let font = TextFont {
        font: assets.load("fonts/unifont-16.0.03.otf").into(),
        font_size: FontSize::Px(16.0),
        ..default()
    };
    for card in [PetCard::Selected, PetCard::Hovered] {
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
                BorderColor::all(if card == PetCard::Selected { CARD_BORDER_SELECTED } else { CARD_BORDER }),
                // The card under the cursor goes on top.
                GlobalZIndex(if card == PetCard::Hovered { 11 } else { 10 }),
                Pickable::IGNORE,
                card,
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

/// Picks each card's pet, fills in its stats and keeps it above the pet's head.
fn update_cards(
    controller: Res<RtsController>,
    rooms: Res<Rooms>,
    camera: Query<(&Camera, &GlobalTransform)>,
    images: Res<Assets<Image>>,
    pets: Query<(Entity, &VirtualPet, &RoomId, &GlobalTransform, &Sprite, Option<&Hovered>)>,
    mut cards: Query<(Entity, &PetCard, &mut Node, &ComputedNode)>,
    children: Query<&Children>,
    mut names: Query<&mut Text, (With<CardName>, Without<StatValue>)>,
    mut fills: Query<(&StatFill, &mut Node), Without<PetCard>>,
    mut values: Query<(&StatValue, &mut Text), Without<CardName>>,
) {
    let selected = controller
        .selected_entity
        .and_then(|e| pets.get(e).ok())
        .filter(|(_, _, room, ..)| **room == rooms.current)
        .map(|(e, ..)| e);
    let hovered = pets.iter().find(|(.., h)| h.is_some_and(|h| h.0)).map(|(e, ..)| e);
    let Ok((cam, cam_tf)) = camera.single() else {
        return;
    };
    for (card_entity, card, mut node, computed) in &mut cards {
        let target = match card {
            PetCard::Selected => selected,
            // The selected pet already has its card.
            PetCard::Hovered => hovered.filter(|h| Some(*h) != selected),
        };
        let Some((_, pet, _, tf, sprite, _)) = target.and_then(|e| pets.get(e).ok()) else {
            if node.display != Display::None {
                node.display = Display::None;
            }
            continue;
        };
        // Pets stand on their feet (bottom-centre anchor); the card sits over
        // the top of the sprite.
        let height = images.get(&sprite.image).map_or(32.0, |i| i.height() as f32);
        let head = tf.translation() + Vec3::new(0.0, height * tf.scale().y, 0.0);
        let Ok(at) = cam.world_to_viewport(cam_tf, head) else {
            node.display = Display::None;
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
