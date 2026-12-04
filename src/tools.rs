//! The tool menu at the bottom of the screen, and what each tool does.
//!
//! - **Hand** (the default): pick up and drag items, select pets, go through
//!   doors.
//! - **Food**: click the floor of the current room to put down a full plate.
//! - **Trash**: click a pet or an item to throw it away. Everything thrown
//!   away lands in the Trash room ([`crate::ROOM_TRASH`]); throwing away
//!   something that's already there gets rid of it for good.
//!
//! Tools are picked by clicking the menu or with the number keys (Esc goes
//! back to the hand). While a tool other than the hand is out, its icon
//! follows the cursor. Doors and dimmed rooms work the same with every tool.

use bevy::picking::hover::{HoverMap, Hovered};
use bevy::prelude::*;

use crate::behavior::PLATE_FOOD;
use crate::gold::{CoinArt, CoinRng, burst};
use crate::room::{DimOverlay, Door, Room, RoomId, Rooms};
use crate::rts::{NavigationDestination, RtsController, SelectionIndicator, deselect};
use crate::virtualpet::VirtualPet;
use crate::{CarriableKind, CarriedByCursor, ROOM_TRASH, is_walkable, spawn_item};

const BAR_BG: Color = Color::srgba(0.18, 0.14, 0.08, 0.75);
const BUTTON_BG: Color = Color::srgba(1.0, 1.0, 1.0, 0.08);
const BUTTON_HOVER: Color = Color::srgba(1.0, 0.9, 0.6, 0.25);
const BUTTON_ON: Color = Color::srgba(1.0, 0.8, 0.3, 0.55);
const BORDER_OFF: Color = Color::srgba(0.0, 0.0, 0.0, 0.0);
const BORDER_ON: Color = Color::srgb(1.0, 0.86, 0.3);
/// Side of a tool button, in screen px; icons are drawn at 2x.
const BUTTON: f32 = 48.0;
/// The held tool's icon sits this far from the cursor's tip.
const CURSOR_ICON_OFFSET: Vec2 = Vec2::new(10.0, 12.0);

pub struct ToolPlugin;

impl Plugin for ToolPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Tool>()
            .add_systems(Startup, setup_toolbar)
            .add_systems(Update, (tool_keys, style_toolbar, tool_cursor, place_food).chain())
            .add_observer(tool_button_pressed)
            .add_observer(trash_on_press);
    }
}

/// The tool in the player's hand.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Hand,
    Food,
    Trash,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Hand, Tool::Food, Tool::Trash];

    fn icon(self) -> (&'static str, Vec2) {
        match self {
            Tool::Hand => ("ui/tool_hand.png", Vec2::new(16.0, 16.0)),
            Tool::Food => ("ui/tool_food.png", Vec2::new(22.0, 14.0)),
            Tool::Trash => ("ui/tool_trash.png", Vec2::new(16.0, 16.0)),
        }
    }

    fn key(self) -> KeyCode {
        match self {
            Tool::Hand => KeyCode::Digit1,
            Tool::Food => KeyCode::Digit2,
            Tool::Trash => KeyCode::Digit3,
        }
    }
}

/// A button of the tool menu.
#[derive(Component)]
pub struct ToolButton(pub Tool);

/// The held tool's icon, following the cursor.
#[derive(Component)]
struct ToolCursor;

fn setup_toolbar(mut commands: Commands, assets: Res<AssetServer>) {
    let font = TextFont {
        font: assets.load("fonts/unifont-16.0.03.otf").into(),
        font_size: FontSize::Px(16.0),
        ..default()
    };
    let bar = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(8.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            // The full-width row is just for centring; only the panel and its
            // buttons take clicks.
            Pickable::IGNORE,
        ))
        .id();
    let panel = commands
        .spawn((
            Node {
                padding: UiRect::all(Val::Px(6.0)),
                column_gap: Val::Px(6.0),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(BAR_BG),
            ChildOf(bar),
        ))
        .id();
    for (i, tool) in Tool::ALL.into_iter().enumerate() {
        let (icon, size) = tool.icon();
        commands.spawn((
            Node {
                width: Val::Px(BUTTON),
                height: Val::Px(BUTTON),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(BUTTON_BG),
            BorderColor::all(BORDER_OFF),
            Hovered::default(),
            ToolButton(tool),
            ChildOf(panel),
            children![
                (
                    ImageNode::new(assets.load(icon)),
                    Node { width: Val::Px(size.x * 2.0), height: Val::Px(size.y * 2.0), ..default() },
                    Pickable::IGNORE,
                ),
                (
                    Text::new(format!("{}", i + 1)),
                    font.clone(),
                    TextColor(Color::srgba(1.0, 0.92, 0.75, 0.7)),
                    Node { position_type: PositionType::Absolute, top: Val::Px(0.0), left: Val::Px(3.0), ..default() },
                    Pickable::IGNORE,
                ),
            ],
        ));
    }
    commands.spawn((
        ImageNode::default(),
        Node { position_type: PositionType::Absolute, display: Display::None, ..default() },
        GlobalZIndex(20),
        Pickable::IGNORE,
        ToolCursor,
    ));
}

fn tool_button_pressed(press: On<PointerPress>, buttons: Query<&ToolButton>, mut tool: ResMut<Tool>) {
    if press.button != PointerButton::Primary {
        return;
    }
    if let Ok(button) = buttons.get(press.entity) {
        *tool = button.0;
    }
}

fn tool_keys(key: Res<ButtonInput<KeyCode>>, mut tool: ResMut<Tool>) {
    for t in Tool::ALL {
        if key.just_pressed(t.key()) {
            *tool = t;
        }
    }
    if key.just_pressed(KeyCode::Escape) {
        *tool = Tool::Hand;
    }
}

/// Lights up the tool in hand and the button under the cursor.
fn style_toolbar(
    tool: Res<Tool>,
    mut buttons: Query<(&ToolButton, &Hovered, &mut BackgroundColor, &mut BorderColor)>,
) {
    for (button, hovered, mut bg, mut border) in &mut buttons {
        let on = button.0 == *tool;
        let want = if on {
            BUTTON_ON
        } else if hovered.0 {
            BUTTON_HOVER
        } else {
            BUTTON_BG
        };
        bg.set_if_neq(BackgroundColor(want));
        border.set_if_neq(BorderColor::all(if on { BORDER_ON } else { BORDER_OFF }));
    }
}

/// Shows the held tool's icon by the cursor (none for the hand).
fn tool_cursor(
    tool: Res<Tool>,
    assets: Res<AssetServer>,
    windows: Query<&Window>,
    mut icon: Query<(&mut ImageNode, &mut Node), With<ToolCursor>>,
) {
    let Ok((mut image, mut node)) = icon.single_mut() else {
        return;
    };
    let cursor = windows.single().ok().and_then(|w| w.cursor_position());
    let (Some(cursor), false) = (cursor, *tool == Tool::Hand) else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let (path, size) = tool.icon();
    if tool.is_changed() || image.image == Handle::default() {
        image.image = assets.load(path);
        node.width = Val::Px(size.x * 2.0);
        node.height = Val::Px(size.y * 2.0);
    }
    node.display = Display::Flex;
    node.left = Val::Px(cursor.x + CURSOR_ICON_OFFSET.x);
    node.top = Val::Px(cursor.y + CURSOR_ICON_OFFSET.y);
}

/// Whether the cursor is over the menu (or other UI), a door or a dimmed
/// room — places where a click means something else.
fn pointer_busy(
    hover: &HoverMap,
    ui: &Query<(), Or<(With<ComputedNode>, With<Door>, With<DimOverlay>)>>,
) -> bool {
    hover.values().flat_map(|hits| hits.keys()).any(|e| ui.contains(*e))
}

/// With the food tool, a click on the floor of the current room puts down a
/// full plate there.
fn place_food(
    mut commands: Commands,
    tool: Res<Tool>,
    mouse: Res<ButtonInput<MouseButton>>,
    hover: Res<HoverMap>,
    busy: Query<(), Or<(With<ComputedNode>, With<Door>, With<DimOverlay>)>>,
    windows: Query<&Window>,
    camera: Query<(&Camera, &GlobalTransform)>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
) {
    if *tool != Tool::Food || !mouse.just_pressed(MouseButton::Left) || pointer_busy(&hover, &busy) {
        return;
    }
    let Some(world) = windows
        .single()
        .ok()
        .and_then(|w| w.cursor_position())
        .zip(camera.single().ok())
        .and_then(|(c, (cam, tf))| cam.viewport_to_world_2d(tf, c).ok())
    else {
        return;
    };
    let Some((&entity, room)) =
        rooms.by_id.get(&rooms.current).and_then(|e| room_q.get(*e).ok().map(|r| (e, r)))
    else {
        return;
    };
    let local = world - room.center;
    if !images.get(&room.collision).is_some_and(|map| is_walkable(local, map)) {
        play(&mut commands, &assets, "sfx/blocked.ogg");
        return;
    }
    spawn_item(&mut commands, entity, &assets, room.id, CarriableKind::Plate, local, PLATE_FOOD);
    burst(&mut commands, &art, world, 0.35);
    play(&mut commands, &assets, "sfx/menu_select.ogg");
}

/// With the trash tool, a click on a pet or an item throws it away.
fn trash_on_press(
    press: On<PointerPress>,
    mut commands: Commands,
    tool: Res<Tool>,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
    mut rng: ResMut<CoinRng>,
    rooms: Res<Rooms>,
    room_q: Query<&Room>,
    images: Res<Assets<Image>>,
    things: Query<
        (&RoomId, &Transform, &GlobalTransform),
        (Or<(With<CarriableKind>, With<VirtualPet>)>, Without<CarriedByCursor>),
    >,
    mut controller: ResMut<RtsController>,
    children: Query<&Children>,
    indicators: Query<(), With<SelectionIndicator>>,
) {
    if press.button != PointerButton::Primary || *tool != Tool::Trash {
        return;
    }
    let target = press.entity;
    let Ok((room_id, tf, global)) = things.get(target) else {
        return;
    };
    let at = global.translation().truncate();
    if *room_id == ROOM_TRASH {
        // Already in the trash: gone for good.
        if controller.selected_entity == Some(target) {
            deselect(&mut commands, &mut controller, &children, &indicators);
        }
        commands.entity(target).despawn();
        burst(&mut commands, &art, at, 0.6);
        play(&mut commands, &assets, "sfx/crush.ogg");
        return;
    }
    let Some((&trash, room)) = rooms.by_id.get(&ROOM_TRASH).and_then(|e| room_q.get(*e).ok().map(|r| (e, r)))
    else {
        return;
    };
    let spot = trash_spot(room, images.get(&room.collision), &mut rng);
    commands.entity(target).insert((
        ChildOf(trash),
        ROOM_TRASH,
        Transform::from_translation(spot.extend(tf.translation.z)),
        // Pets stop whatever they were walking to.
        NavigationDestination(None),
    ));
    burst(&mut commands, &art, at, 0.6);
    burst(&mut commands, &art, room.center + spot, 0.6);
    play(&mut commands, &assets, "sfx/take.ogg");
}

/// Floor around a landing spot that must be clear too, so wide things (the
/// dog, the treadmill) land whole on the floor rather than in a wall.
const LANDING_ROOM: [Vec2; 4] =
    [Vec2::new(-24.0, 0.0), Vec2::new(24.0, 0.0), Vec2::new(0.0, -6.0), Vec2::new(0.0, 10.0)];

/// A random spot on the floor of the trash room (room-local).
fn trash_spot(room: &Room, map: Option<&Image>, rng: &mut CoinRng) -> Vec2 {
    let half = room.half_size;
    for _ in 0..128 {
        let p = Vec2::new(rng.range(-half.x, half.x), rng.range(-half.y, half.y)).round();
        if map.is_some_and(|m| is_walkable(p, m) && LANDING_ROOM.iter().all(|d| is_walkable(p + *d, m))) {
            return p;
        }
    }
    // No map yet: the middle of the floor's front half.
    Vec2::new(0.0, -half.y * 0.6)
}

fn play(commands: &mut Commands, assets: &AssetServer, sound: &'static str) {
    commands.spawn((AudioPlayer::new(assets.load(sound)), PlaybackSettings::DESPAWN));
}
