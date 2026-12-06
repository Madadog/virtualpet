//! Putting gear on pets, and showing it on them (see [`crate::gear`]).
//!
//! - With a piece of gear in hand, click a pet to put it on; whatever it
//!   replaces takes its place in hand.
//! - Or drag it out of the inventory onto a pet, or onto the matching slot of
//!   the gear panel.
//! - The gear panel, at the bottom left, shows the selected pet's four slots.
//!   Click a slot to take the piece off into the inventory, or drag it onto
//!   an inventory slot or onto another pet.
//!
//! Hats show wherever a pet is; weapons and armour only in the tower. A pet
//! holds the weapon it's using, swinging or firing it as it attacks.

use bevy::picking::hover::{HoverMap, Hovered};
use bevy::prelude::*;
use bevy::sprite::Anchor;

use crate::animation::SpriteAnimator;
use crate::gear::{ANCHORS, Gear, GearKind, GearSlot, HeadPoint, look_index, overlay_cell};
use crate::inventory::{Icon, Inventory, InventorySet, Item, ItemFlight, Slot, SlotDropped, Stack, Tool};
use crate::room::{RoomId, Rooms};
use crate::rts::{RtsController, RtsSelected, SelectionIndicator, deselect};
use crate::tower::floor_of;
use crate::virtualpet::VirtualPet;

const PANEL_BG: Color = Color::srgba(0.18, 0.14, 0.08, 0.85);
const SLOT_BG: Color = Color::srgba(1.0, 1.0, 1.0, 0.08);
const SLOT_HOVER: Color = Color::srgba(1.0, 0.9, 0.6, 0.25);
const TITLE: Color = Color::srgb(1.0, 0.86, 0.3);
const GHOST: Color = Color::srgba(1.0, 1.0, 1.0, 0.22);
const SLOT: f32 = 44.0;
const GAP: f32 = 4.0;
const PAD: f32 = 6.0;
/// A press has to move this far (screen px) to start dragging.
const DRAG_START: f32 = 5.0;

const TIP_BG: Color = Color::srgba(0.16, 0.12, 0.08, 0.92);
const TIP_BORDER: Color = Color::srgb(0.55, 0.42, 0.2);
const TIP_TEXT: Color = Color::srgb(0.93, 0.9, 0.85);

/// Draw order on a pet: armour over it, the hat over that, the weapon on top.
const ARMOUR_Z: f32 = crate::depth::OVER * 0.2;
const HAT_Z: f32 = crate::depth::OVER * 0.4;
const WEAPON_Z: f32 = crate::depth::OVER * 0.6;

pub struct EquipPlugin;

impl Plugin for EquipPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShownPet>()
            .init_resource::<EquipDrag>()
            .add_systems(Startup, setup_panel)
            .add_systems(
                Update,
                ((show_panel, drag_equipment, dropped_on_pets, gear_tooltip).chain().after(InventorySet), (dress_pets, pose_gear).chain()),
            )
            .add_observer(equip_on_press)
            .add_observer(equip_slot_pressed);
    }
}

/// The pet whose gear the panel shows: the selected one, in view.
#[derive(Resource, Default)]
pub struct ShownPet(pub Option<Entity>);

/// What a pet is doing with its weapons; the tower keeps it up to date.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Wielding {
    /// Shooting (closing in) rather than in melee.
    pub ranged: bool,
    /// Seconds since the last attack started.
    pub swing: f32,
    /// How long that attack's swing or recoil lasts.
    pub length: f32,
}

impl Wielding {
    /// Starts an attack's animation.
    pub fn attack(&mut self, ranged: bool, cooldown: f32) {
        self.ranged = ranged;
        self.swing = 0.0;
        self.length = (cooldown * 0.8).clamp(0.08, 0.35);
    }

    /// How far through its attack animation: 0 to 1, or 1 at rest.
    pub fn progress(&self) -> f32 {
        if self.length <= 0.0 { 1.0 } else { (self.swing / self.length).min(1.0) }
    }
}

#[derive(Component)]
struct GearPanel;
#[derive(Component)]
struct PanelTitle;
#[derive(Component)]
pub struct EquipSlot(pub GearSlot);
#[derive(Component)]
struct EquipIcon(GearSlot);
#[derive(Component)]
struct EquipDragIcon;
#[derive(Component)]
struct GearTip;
#[derive(Component)]
struct TipName;
#[derive(Component)]
struct TipLine;

/// A press on a gear panel slot, which becomes a drag once the cursor moves.
#[derive(Resource, Default)]
struct EquipDrag(Option<DragState>);

#[derive(Clone, Copy)]
struct DragState {
    slot: GearSlot,
    start: Vec2,
    dragging: bool,
}

fn setup_panel(mut commands: Commands, assets: Res<AssetServer>) {
    let font = TextFont {
        font: assets.load("fonts/unifont-16.0.03.otf").into(),
        font_size: FontSize::Px(16.0),
        ..default()
    };
    let panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(6.0),
                bottom: Val::Px(6.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(PAD)),
                row_gap: Val::Px(GAP),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                display: Display::None,
                ..default()
            },
            BackgroundColor(PANEL_BG),
            GearPanel,
        ))
        .id();
    commands.spawn((
        Text::new("Gear"),
        font.clone(),
        TextColor(TITLE),
        TextShadow::default(),
        Node { align_self: AlignSelf::Center, ..default() },
        Pickable::IGNORE,
        PanelTitle,
        ChildOf(panel),
    ));
    for row in GearSlot::ALL.chunks(2) {
        let line = commands
            .spawn((Node { column_gap: Val::Px(GAP), ..default() }, Pickable::IGNORE, ChildOf(panel)))
            .id();
        for &slot in row {
            let cell = commands
                .spawn((
                    Node {
                        width: Val::Px(SLOT),
                        height: Val::Px(SLOT),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..default()
                    },
                    BackgroundColor(SLOT_BG),
                    Hovered::default(),
                    EquipSlot(slot),
                    ChildOf(line),
                ))
                .id();
            commands.spawn((ImageNode::default(), Node::default(), Pickable::IGNORE, EquipIcon(slot), ChildOf(cell)));
        }
    }
    commands.spawn((
        ImageNode::default(),
        Node { position_type: PositionType::Absolute, display: Display::None, ..default() },
        GlobalZIndex(30),
        Pickable::IGNORE,
        EquipDragIcon,
    ));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Column,
            padding: UiRect::axes(Val::Px(6.0), Val::Px(3.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(4.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(TIP_BG),
        BorderColor::all(TIP_BORDER),
        GlobalZIndex(40),
        Pickable::IGNORE,
        GearTip,
        children![
            (Text::default(), font.clone(), TextColor(TITLE), Pickable::IGNORE, TipName),
            (Text::default(), font, TextColor(TIP_TEXT), Pickable::IGNORE, TipLine),
        ],
    ));
}

/// The gear in a panel slot, as an icon: the piece, or the slot's outline.
fn slot_icon(gear: Option<Gear>, slot: GearSlot) -> (Icon, Color) {
    match gear {
        Some(g) => (g.icon(), Color::WHITE),
        None => {
            let (path, size) = slot.ghost();
            (Icon::new(path, size), GHOST)
        }
    }
}

/// Shows the panel for the selected pet (while it's in the focused room)
/// and keeps its slots in step with what the pet's wearing.
fn show_panel(
    controller: Res<RtsController>,
    rooms: Res<Rooms>,
    drag: Res<EquipDrag>,
    assets: Res<AssetServer>,
    mut shown: ResMut<ShownPet>,
    pets: Query<(&VirtualPet, &RoomId)>,
    mut panel: Query<&mut Node, With<GearPanel>>,
    mut title: Query<&mut Text, With<PanelTitle>>,
    mut slots: Query<(&Hovered, &mut BackgroundColor), With<EquipSlot>>,
    mut icons: Query<(&EquipIcon, &mut ImageNode, &mut Node), Without<GearPanel>>,
) {
    let pet = controller.selected_entity.and_then(|e| pets.get(e).ok().filter(|(_, r)| **r == rooms.current).map(|p| (e, p.0)));
    shown.0 = pet.map(|(e, _)| e);
    let Ok(mut node) = panel.single_mut() else {
        return;
    };
    let Some((_, pet)) = pet else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    if node.display != Display::Flex {
        node.display = Display::Flex;
    }
    if let Ok(mut text) = title.single_mut() {
        text.set_if_neq(Text::new(format!("{}'s gear", pet.name)));
    }
    for (hovered, mut bg) in &mut slots {
        bg.set_if_neq(BackgroundColor(if hovered.0 { SLOT_HOVER } else { SLOT_BG }));
    }
    let dragged = drag.0.filter(|d| d.dragging).map(|d| d.slot);
    for (icon, mut image, mut node) in &mut icons {
        let (art, mut color) = slot_icon(pet.gear.get(icon.0), icon.0);
        if dragged == Some(icon.0) {
            color = color.with_alpha(0.35);
        }
        art.apply(&mut image, &assets);
        if image.color != color {
            image.color = color;
        }
        let size = art.shown();
        let (w, h) = (Val::Px(size.x), Val::Px(size.y));
        if node.width != w || node.height != h {
            node.width = w;
            node.height = h;
        }
    }
}

fn equip_slot_pressed(
    press: On<PointerPress>,
    slots: Query<&EquipSlot>,
    shown: Res<ShownPet>,
    pets: Query<&VirtualPet>,
    windows: Query<&Window>,
    mut drag: ResMut<EquipDrag>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let (Ok(slot), Some(cursor)) = (slots.get(press.entity), windows.single().ok().and_then(|w| w.cursor_position()))
    else {
        return;
    };
    let worn = shown.0.and_then(|e| pets.get(e).ok()).and_then(|p| p.gear.get(slot.0));
    if worn.is_some() {
        drag.0 = Some(DragState { slot: slot.0, start: cursor, dragging: false });
    }
}

/// The pet under the cursor, if any.
fn pet_under_cursor(hover: &HoverMap, pets: &Query<&mut VirtualPet>) -> Option<Entity> {
    hover.values().flat_map(|hits| hits.keys()).copied().find(|e| pets.contains(*e))
}

/// A gear panel slot dragged: onto an inventory slot takes the piece off
/// into it (swapping with gear for the same slot there), onto another pet
/// hands it over. A click takes it off into the first free inventory slot.
fn drag_equipment(
    ui: Res<UiScale>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window>,
    hover: Res<HoverMap>,
    shown: Res<ShownPet>,
    mut drag: ResMut<EquipDrag>,
    mut inv: ResMut<Inventory>,
    inv_slots: Query<(&Slot, &Hovered)>,
    mut pets: Query<&mut VirtualPet>,
    mut icon: Query<(&mut ImageNode, &mut Node), With<EquipDragIcon>>,
    mut flights: MessageWriter<ItemFlight>,
) {
    let cursor = windows.single().ok().and_then(|w| w.cursor_position());
    let Ok((mut image, mut node)) = icon.single_mut() else {
        return;
    };
    let worn = |pets: &Query<&mut VirtualPet>, slot| shown.0.and_then(|e| pets.get(e).ok()).and_then(|p| p.gear.get(slot));
    let Some(state) = drag.0 else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let Some(gear) = worn(&pets, state.slot) else {
        drag.0 = None;
        return;
    };
    if mouse.pressed(MouseButton::Left) {
        let Some(c) = cursor else {
            return;
        };
        if !state.dragging && c.distance(state.start) >= DRAG_START {
            drag.0 = Some(DragState { dragging: true, ..state });
        }
        if drag.0.is_some_and(|d| d.dragging) {
            let art = gear.icon();
            art.apply(&mut image, &assets);
            let size = art.shown();
            node.display = Display::Flex;
            node.width = Val::Px(size.x);
            node.height = Val::Px(size.y);
            node.left = Val::Px(c.x / ui.0 - size.x / 2.0);
            node.top = Val::Px(c.y / ui.0 - size.y / 2.0);
        }
        return;
    }
    // Let go.
    drag.0 = None;
    node.display = Display::None;
    let Some(owner) = shown.0 else {
        return;
    };
    let took_off = if !state.dragging {
        inv.add(Item::Gear(gear), 1)
    } else if let Some((target, _)) = inv_slots.iter().find(|(_, h)| h.0) {
        match inv.slots.get(target.0).copied().flatten() {
            // Gear for the same slot, and the only one of it: swap them.
            Some(Stack { item: Item::Gear(other), count: 1 })
                if other.kind.slot() == state.slot && inv.count(Item::Gear(gear)) == 0 =>
            {
                inv.slots[target.0] = Some(Stack { item: Item::Gear(gear), count: 1 });
                if let Ok(mut pet) = pets.get_mut(owner) {
                    pet.gear.set(state.slot, Some(other));
                }
                play(&mut commands, &assets, "sfx/take.ogg");
                return;
            }
            // Anything else: onto its stack, or the slot if that's free.
            _ => match inv.put(Item::Gear(gear), 1, Some(target.0)) {
                Some(went) => {
                    if went != target.0
                        && let Some(c) = cursor
                    {
                        flights.write(ItemFlight { item: Item::Gear(gear), from: c, slot: went });
                    }
                    true
                }
                None => false,
            },
        }
    } else if let Some(other) = pet_under_cursor(&hover, &pets).filter(|e| *e != owner) {
        // Handed to another pet, who hands back what it had there.
        let back = pets.get_mut(other).ok().and_then(|mut p| p.gear.equip(gear));
        if let Ok(mut pet) = pets.get_mut(owner) {
            pet.gear.set(state.slot, back);
        }
        play(&mut commands, &assets, "sfx/take.ogg");
        return;
    } else {
        // Dropped on nothing: stays on.
        return;
    };
    if took_off {
        if let Ok(mut pet) = pets.get_mut(owner) {
            pet.gear.set(state.slot, None);
        }
        play(&mut commands, &assets, "sfx/take.ogg");
    } else {
        play(&mut commands, &assets, "sfx/blocked.ogg");
    }
}

/// Puts one `gear` from inventory slot `from` on `pet`; what it replaces goes
/// onto its stack, or into that slot if it's left empty.
fn put_on(inv: &mut Inventory, from: usize, pet: &mut VirtualPet, gear: Gear) {
    if inv.take_one(from) != Some(Item::Gear(gear)) {
        return;
    }
    if let Some(old) = pet.gear.equip(gear) {
        inv.put(Item::Gear(old), 1, Some(from));
    }
    info!("{} put on the {}", pet.name, gear.name());
}

/// Gear dragged out of the inventory onto a pet, or onto any slot of its
/// gear panel, goes on.
fn dropped_on_pets(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut dropped: MessageReader<SlotDropped>,
    hover: Res<HoverMap>,
    shown: Res<ShownPet>,
    mut inv: ResMut<Inventory>,
    equip_slots: Query<(&EquipSlot, &Hovered)>,
    mut pets: Query<&mut VirtualPet>,
) {
    for drop in dropped.read() {
        let Some(gear) = inv.slots.get(drop.slot).copied().flatten().and_then(|s| s.item.gear()) else {
            continue;
        };
        // Any of the panel's slots takes any gear: it goes where it's worn.
        let target = match equip_slots.iter().find(|(_, h)| h.0) {
            Some(_) => shown.0,
            None => pet_under_cursor(&hover, &pets),
        };
        let Some(mut pet) = target.and_then(|e| pets.get_mut(e).ok()) else {
            continue;
        };
        put_on(&mut inv, drop.slot, &mut pet, gear);
        play(&mut commands, &assets, "sfx/take.ogg");
    }
}

/// With gear in hand, clicking a pet puts it on (and selects the pet, to
/// show its gear).
fn equip_on_press(
    press: On<PointerPress>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    tool: Res<Tool>,
    mut inv: ResMut<Inventory>,
    mut pets: Query<&mut VirtualPet>,
    mut controller: ResMut<RtsController>,
    children: Query<&Children>,
    indicators: Query<(), With<SelectionIndicator>>,
) {
    let Item::Gear(gear) = tool.0 else {
        return;
    };
    if press.button != PointerButton::Primary {
        return;
    }
    let target = press.entity;
    let Ok(mut pet) = pets.get_mut(target) else {
        return;
    };
    let from = inv.selected;
    put_on(&mut inv, from, &mut pet, gear);
    play(&mut commands, &assets, "sfx/take.ogg");
    if controller.selected_entity != Some(target) {
        deselect(&mut commands, &mut controller, &children, &indicators);
        controller.selected_entity = Some(target);
        commands.entity(target).insert(RtsSelected);
    }
}

/// Describes the gear under the cursor: in an inventory slot or the panel.
fn gear_tooltip(
    ui: Res<UiScale>,
    windows: Query<&Window>,
    inv: Res<Inventory>,
    shown: Res<ShownPet>,
    drag: Res<EquipDrag>,
    inv_slots: Query<(&Slot, &Hovered)>,
    equip_slots: Query<(&EquipSlot, &Hovered)>,
    pets: Query<&VirtualPet>,
    mut tip: Query<(&mut Node, &ComputedNode), With<GearTip>>,
    mut name: Query<(&mut Text, &mut TextColor), (With<TipName>, Without<TipLine>)>,
    mut line: Query<&mut Text, (With<TipLine>, Without<TipName>)>,
    mouse: Res<ButtonInput<MouseButton>>,
) {
    let Ok((mut node, computed)) = tip.single_mut() else {
        return;
    };
    let from_inv = inv_slots
        .iter()
        .find(|(_, h)| h.0)
        .and_then(|(s, _)| inv.slots.get(s.0).copied().flatten())
        .and_then(|s| s.item.gear())
        .map(|g| (g.name(), g.describe(), g.color()));
    let from_panel = equip_slots.iter().find(|(_, h)| h.0).map(|(s, _)| {
        match shown.0.and_then(|e| pets.get(e).ok()).and_then(|p| p.gear.get(s.0)) {
            Some(g) => (g.name(), format!("{} · click to take off", g.describe()), g.color()),
            None => (s.0.name().to_string(), "Empty".to_string(), TIP_TEXT),
        }
    });
    let window = windows.single().ok();
    // In the UI's units (see `UiScale`), as the tooltip's placed in them.
    let cursor = window.and_then(|w| w.cursor_position()).map(|c| c / ui.0);
    let busy = mouse.pressed(MouseButton::Left) || drag.0.is_some();
    let (Some((title, about, color)), Some(cursor), false) = (from_inv.or(from_panel), cursor, busy) else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    if let Ok((mut text, mut tc)) = name.single_mut() {
        text.set_if_neq(Text::new(title));
        tc.set_if_neq(TextColor(color));
    }
    if let Ok(mut text) = line.single_mut() {
        text.set_if_neq(Text::new(about));
    }
    let size = computed.size() * computed.inverse_scale_factor();
    let screen = window.map_or(Vec2::new(640.0, 480.0), |w| w.size()) / ui.0;
    let at = crate::tooltip::place(cursor, size, screen);
    node.display = Display::Flex;
    node.left = Val::Px(at.x.round());
    node.top = Val::Px(at.y.round());
}

// --- Worn gear on pets -----------------------------------------------------

/// A sprite on a pet showing a piece it's wearing.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Worn {
    Armour,
    Hat,
    Weapon,
}

/// On a pet once its [`Worn`] sprites are in place.
#[derive(Component)]
struct Dressed;

/// Gives each new pet the sprites its gear is drawn with. A pet can be gone
/// by the time that happens (one loaded already starved, say): then there's
/// nothing to dress.
fn dress_pets(mut commands: Commands, pets: Query<Entity, (With<VirtualPet>, Without<Dressed>)>) {
    for pet in &pets {
        commands.entity(pet).queue_silenced(|mut pet: EntityWorldMut| {
            pet.insert((Dressed, Wielding::default()));
            pet.with_children(|parts| {
                for (worn, z) in [(Worn::Armour, ARMOUR_Z), (Worn::Hat, HAT_Z), (Worn::Weapon, WEAPON_Z)] {
                    parts.spawn((
                        Sprite::default(),
                        Anchor::default(),
                        Transform::from_xyz(0.0, 0.0, z),
                        Visibility::Hidden,
                        Pickable::IGNORE,
                        worn,
                    ));
                }
            });
        });
    }
}

/// How a weapon sits in hand partway (`t`, 0 to 1) through an attack: how far
/// forward (px) and its angle up from level (radians). At rest when t is 1.
fn weapon_pose(kind: GearKind, t: f32) -> (f32, f32) {
    let deg = f32::to_radians;
    let bump = (t * std::f32::consts::PI).sin();
    match kind {
        GearKind::Dagger => (4.0 * bump, deg(25.0) * (1.0 - bump)),
        GearKind::Spear => (8.0 * bump, deg(12.0) * (1.0 - bump)),
        GearKind::Sword => {
            // A downward arc, then back up.
            let a = if t < 0.5 { 80.0 - 240.0 * t } else { -40.0 + 180.0 * (t - 0.5) };
            (bump * 2.0, deg(if t >= 1.0 { 50.0 } else { a }))
        }
        GearKind::Hammer => {
            let a = if t < 0.4 { 70.0 + 75.0 * t } else { 100.0 - 220.0 * ((t - 0.4) / 0.6).min(1.0).sqrt() };
            (0.0, deg(if t >= 1.0 { 65.0 } else { a.max(-20.0) }))
        }
        // Recoil.
        GearKind::Rocket => (-3.0 * (1.0 - t), deg(4.0) * (1.0 - t)),
        GearKind::Minigun => (-1.0 * (1.0 - t), 0.0),
        GearKind::Pistol => (-2.0 * (1.0 - t), deg(15.0) * (1.0 - t)),
        GearKind::Sling | GearKind::Bow => (-1.5 * (1.0 - t), 0.0),
        _ => (0.0, 0.0),
    }
}

/// Places each pet's worn gear on it for the frame it's showing, facing its
/// way. Hats always show; armour and weapons only in the tower.
fn pose_gear(
    images: Res<Assets<Image>>,
    pets: Query<(&VirtualPet, &Sprite, &SpriteAnimator, &RoomId, Option<&Wielding>, &Children)>,
    mut worn: Query<(&Worn, &mut Sprite, &mut Anchor, &mut Transform, &mut Visibility), Without<VirtualPet>>,
    assets: Res<AssetServer>,
) {
    for (pet, sprite, animator, room, wielding, children) in &pets {
        let anim = animator.animation_index as usize;
        // Sitting is the first idle frame's head, lower down.
        let sitting = animator.animation_index as usize == crate::animation::AnimationIndex::Sitting as usize;
        let frame = if sitting { 0 } else { (anim * 2 + animator.animations.get(anim).map_or(0, |a| a.frame_index)).min(3) };
        let look = look_index(pet.look);
        let points = ANCHORS[look][frame].map(|p| if sitting { p + SIT_SHIFT } else { p });
        let flip = sprite.flip_x;
        let m = if flip { -1.0 } else { 1.0 };
        let mirror = |v: Vec2| Vec2::new(v.x * m, v.y);
        let in_tower = floor_of(*room).is_some();
        let wielding = wielding.copied().unwrap_or_default();
        for child in children.iter() {
            let Ok((part, mut s, mut anchor, mut tf, mut vis)) = worn.get_mut(child) else {
                continue;
            };
            // (image, rect, anchor, position, angle)
            let shown: Option<(&'static str, Rect, Vec2, Vec2, f32)> = match part {
                Worn::Hat => pet.gear.hat.and_then(|h| h.kind.fit().map(|fit| (h, fit))).map(|(h, fit)| {
                    let at = match fit.at {
                        HeadPoint::Top => points[0],
                        HeadPoint::Eyes => points[1],
                    };
                    (h.kind.art().0, h.rect(), fit.anchor, at + fit.offset, 0.0)
                }),
                Worn::Armour => pet.gear.armour.filter(|_| in_tower).and_then(|a| {
                    let path = a.kind.overlay(pet.look)?;
                    let size = images.get(&sprite.image)?.size().as_vec2();
                    let cell = overlay_cell(pet.look);
                    let corner = Vec2::new(a.tier_index() as f32 * cell.x, frame as f32 * cell.y);
                    Some((path, Rect::from_corners(corner, corner + size), Vec2::new(0.0, -0.5), Vec2::ZERO, 0.0))
                }),
                Worn::Weapon => {
                    let gear = if wielding.ranged { pet.gear.ranged } else { pet.gear.melee };
                    gear.filter(|_| in_tower).map(|g| {
                        let size = g.kind.art().1.as_vec2();
                        let grip = g.kind.grip();
                        let (ahead, angle) = weapon_pose(g.kind, wielding.progress());
                        let anchor = Vec2::new((grip.x + 0.5) / size.x - 0.5, 0.5 - (grip.y + 0.5) / size.y);
                        (g.kind.art().0, g.rect(), anchor, points[2] + Vec2::new(ahead, 0.0), angle)
                    })
                }
            };
            let Some((path, rect, a, at, angle)) = shown else {
                vis.set_if_neq(Visibility::Hidden);
                continue;
            };
            let handle = assets.load(path);
            if s.image != handle {
                s.image = handle;
            }
            if s.rect != Some(rect) {
                s.rect = Some(rect);
            }
            if s.flip_x != flip {
                s.flip_x = flip;
            }
            anchor.set_if_neq(Anchor(mirror(a)));
            let at = mirror(at);
            tf.translation.x = at.x;
            tf.translation.y = at.y;
            tf.rotation = Quat::from_rotation_z(angle * m);
            vis.set_if_neq(Visibility::Inherited);
        }
    }
}

/// Where a sitting pet's head is from where it is standing: Tama sitting
/// (`obj/bob_sit.png`) is 39px tall to her standing 54, her head a pixel
/// further right.
const SIT_SHIFT: Vec2 = Vec2::new(1.0, -15.0);

fn play(commands: &mut Commands, assets: &AssetServer, sound: &'static str) {
    commands.spawn((AudioPlayer::new(assets.load(sound)), PlaybackSettings::DESPAWN));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapons_come_back_to_rest() {
        for kind in GearKind::ALL.into_iter().filter(|k| k.melee().is_some() || k.ranged().is_some()) {
            let (ahead, _) = weapon_pose(kind, 1.0);
            assert!(ahead.abs() < 1e-4, "{kind:?} doesn't come back");
            assert_eq!(weapon_pose(kind, 1.0), weapon_pose(kind, 1.0));
        }
        let w = Wielding::default();
        assert_eq!(w.progress(), 1.0);
        let mut w = Wielding::default();
        w.attack(false, 0.8);
        assert_eq!(w.progress(), 0.0);
    }

    /// A pet gone in the same frame it's dressed (a save loaded with its pets
    /// already starved) is left alone, rather than failing a command, which
    /// a release build panics over.
    #[test]
    fn a_pet_gone_before_it_is_dressed_is_no_error() {
        fn starve_all(mut commands: Commands, pets: Query<Entity, With<VirtualPet>>) {
            for pet in &pets {
                commands.entity(pet).despawn();
            }
        }
        let mut app = App::new();
        app.insert_resource(bevy::ecs::error::FallbackErrorHandler(bevy::ecs::error::panic));
        // Both see the pet; the despawn goes through first.
        app.add_systems(Update, (starve_all, dress_pets).chain_ignore_deferred());
        app.world_mut().spawn(VirtualPet::new("A", crate::virtualpet::PetLook::Bob));
        app.update();
        assert_eq!(app.world_mut().query::<&VirtualPet>().iter(app.world()).count(), 0);
        assert_eq!(app.world_mut().query::<&Worn>().iter(app.world()).count(), 0);
    }

    #[test]
    fn gear_moves_between_the_inventory_and_a_pet() {
        let mut inv = Inventory::default();
        let mut pet = VirtualPet::new("A", crate::virtualpet::PetLook::Girl);
        let sword = Gear::new(GearKind::Sword, 1);
        let dagger = Gear::new(GearKind::Dagger, 3);
        inv.slots[5] = Some(Stack { item: Item::Gear(sword), count: 1 });
        put_on(&mut inv, 5, &mut pet, sword);
        assert_eq!(pet.gear.melee, Some(sword));
        assert_eq!(inv.slots[5], None);
        inv.slots[6] = Some(Stack { item: Item::Gear(dagger), count: 1 });
        put_on(&mut inv, 6, &mut pet, dagger);
        assert_eq!(pet.gear.melee, Some(dagger));
        assert_eq!(inv.slots[6], Some(Stack { item: Item::Gear(sword), count: 1 }));
    }
}
