//! Locked rooms: which rooms the player has opened, buying the rest with gold,
//! and the tooltip that says what lies behind a door.
//!
//! Every room has a name, a short description and a price ([`RoomDef`]). A
//! door into a locked room carries a padlock; clicking it buys the room if
//! there's enough [`Gold`] (with a flash of light and a chime) and goes in,
//! and otherwise buzzes and the tooltip shakes. A locked room is hidden under
//! a thick haze with a big padlock, and clicking it doesn't focus it. Hovering
//! a door, or a room that isn't the current one, shows the tooltip.

use std::collections::HashSet;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::gold::{CoinArt, Gold, burst};
use crate::room::{
    CameraController, DimOverlay, Door, Padlock, Room, RoomDef, RoomId, Rooms, WorldDefs, focus_room,
};

/// Haze over a room that isn't focused, and the thicker one over a locked room.
const DIM: Color = Color::srgba(0.9, 0.9, 0.9, 0.5);
const DIM_LOCKED: Color = Color::srgba(0.8, 0.8, 0.84, 0.9);
/// Tooltip colours.
const TIP_BG: Color = Color::srgba(0.16, 0.12, 0.08, 0.92);
const TIP_BORDER: Color = Color::srgb(0.55, 0.42, 0.2);
const TIP_NAME: Color = Color::srgb(1.0, 0.86, 0.3);
const TIP_TEXT: Color = Color::srgb(0.93, 0.9, 0.85);
const TIP_OK: Color = Color::srgb(0.55, 0.95, 0.5);
const TIP_NO: Color = Color::srgb(1.0, 0.45, 0.4);
const TIP_HINT: Color = Color::srgb(0.7, 0.68, 0.64);
/// Gap between the cursor and the tooltip, in screen px.
const TIP_OFFSET: Vec2 = Vec2::new(14.0, 18.0);
const TIP_WIDTH: f32 = 230.0;

pub struct UnlockPlugin;

impl Plugin for UnlockPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UnlockedRooms>()
            .init_resource::<Denied>()
            .add_systems(Startup, setup_tooltip)
            .add_systems(Update, (sync_locks, update_tooltip))
            .add_observer(door_clicked)
            .add_observer(dimmed_room_clicked);
    }
}

/// Rooms the player can go into.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct UnlockedRooms(pub HashSet<RoomId>);

impl UnlockedRooms {
    /// The rooms a new game starts with.
    pub fn starting(defs: &[RoomDef]) -> Self {
        Self(defs.iter().filter(|d| d.starts_unlocked).map(|d| d.id).collect())
    }

    pub fn contains(&self, id: RoomId) -> bool {
        self.0.contains(&id)
    }
}

/// Counts down after a refused purchase: the tooltip shakes and its price
/// shows red meanwhile.
#[derive(Resource, Default)]
struct Denied(f32);

/// Pays for room `def` out of `gold` and unlocks it. Already unlocked costs
/// nothing; short of gold, returns how much more is needed and changes nothing.
pub fn buy_room(def: &RoomDef, gold: &mut Gold, unlocked: &mut UnlockedRooms) -> Result<(), u32> {
    if unlocked.contains(def.id) {
        return Ok(());
    }
    let price = def.price as f32;
    if gold.0 + 1e-3 < price {
        return Err((price - gold.0).ceil() as u32);
    }
    gold.0 = (gold.0 - price).max(0.0);
    unlocked.0.insert(def.id);
    Ok(())
}

/// Clicking a door goes through it, buying the room first if it's locked.
fn door_clicked(
    press: On<PointerPress>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
    world: Res<WorldDefs>,
    doors: Query<(&Door, &GlobalTransform)>,
    room_q: Query<&Room>,
    mut unlocked: ResMut<UnlockedRooms>,
    mut gold: ResMut<Gold>,
    mut denied: ResMut<Denied>,
    mut rooms: ResMut<Rooms>,
    mut cam: Query<&mut CameraController>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let Ok((door, door_tf)) = doors.get(press.entity) else {
        return;
    };
    let Some(def) = world.get(door.target) else {
        return;
    };
    if !unlocked.contains(def.id) {
        if buy_room(def, &mut gold, &mut unlocked).is_err() {
            denied.0 = 0.5;
            play(&mut commands, &assets, "sfx/denied.ogg");
            return;
        }
        play(&mut commands, &assets, "sfx/confirm.ogg");
        burst(&mut commands, &art, door_tf.translation().truncate(), 1.0);
        if let Some(room) = rooms.by_id.get(&def.id).and_then(|e| room_q.get(*e).ok()) {
            burst(&mut commands, &art, room.center, 2.0);
        }
        info!("unlocked {}", def.name);
    }
    let Some(center) = rooms.by_id.get(&door.target).and_then(|e| room_q.get(*e).ok()).map(|r| r.center)
    else {
        return;
    };
    focus_room(&mut rooms, &mut cam, door.target, center + door.target_anchor);
}

/// Clicking a dimmed room focuses it, centring the camera on the clicked spot.
/// A click (press and release on the same room) rather than a press, so letting
/// go of a dragged item over another room doesn't count. Locked rooms stay
/// shut: they're opened through their doors.
fn dimmed_room_clicked(
    click: On<PointerClick>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    overlays: Query<(&RoomId, &GlobalTransform), With<DimOverlay>>,
    unlocked: Res<UnlockedRooms>,
    mut denied: ResMut<Denied>,
    mut rooms: ResMut<Rooms>,
    mut cam: Query<&mut CameraController>,
) {
    if click.button != PointerButton::Primary {
        return;
    }
    let Ok((&id, overlay_tf)) = overlays.get(click.entity) else {
        return;
    };
    if !unlocked.contains(id) {
        denied.0 = 0.5;
        play(&mut commands, &assets, "sfx/blocked.ogg");
        return;
    }
    let at = click.hit.position.map_or(overlay_tf.translation().truncate(), |p| p.truncate());
    focus_room(&mut rooms, &mut cam, id, at);
}

fn play(commands: &mut Commands, assets: &AssetServer, sound: &'static str) {
    commands.spawn((AudioPlayer::new(assets.load(sound)), PlaybackSettings::DESPAWN));
}

/// Shows padlocks on locked rooms and the doors into them, and thickens the
/// haze over locked rooms.
fn sync_locks(
    unlocked: Res<UnlockedRooms>,
    mut padlocks: Query<(&Padlock, &mut Visibility)>,
    mut overlays: Query<(&RoomId, &mut Sprite), With<DimOverlay>>,
) {
    for (padlock, mut vis) in &mut padlocks {
        let want = if unlocked.contains(padlock.room) { Visibility::Hidden } else { Visibility::Inherited };
        vis.set_if_neq(want);
    }
    for (id, mut sprite) in &mut overlays {
        let want = if unlocked.contains(*id) { DIM } else { DIM_LOCKED };
        if sprite.color != want {
            sprite.color = want;
        }
    }
}

#[derive(Component)]
struct Tooltip;
#[derive(Component)]
struct TipName;
#[derive(Component)]
struct TipDesc;
#[derive(Component)]
struct TipStatus;

fn setup_tooltip(mut commands: Commands, assets: Res<AssetServer>) {
    let font = TextFont {
        font: assets.load("fonts/unifont-16.0.03.otf").into(),
        font_size: FontSize::Px(16.0),
        ..default()
    };
    commands.spawn((
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            width: Val::Px(TIP_WIDTH),
            flex_direction: FlexDirection::Column,
            padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
            row_gap: Val::Px(2.0),
            border: UiRect::all(Val::Px(2.0)),
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(TIP_BG),
        BorderColor::all(TIP_BORDER),
        // Drawn over the gold panel and the rest of the HUD.
        GlobalZIndex(10),
        Pickable::IGNORE,
        Tooltip,
        children![
            (Text::default(), font.clone(), TextColor(TIP_NAME), Pickable::IGNORE, TipName),
            (Text::default(), font.clone(), TextColor(TIP_TEXT), Pickable::IGNORE, TipDesc),
            (Text::default(), font, TextColor(TIP_HINT), Pickable::IGNORE, TipStatus),
        ],
    ));
}

/// What the tooltip says about room `def`, reached through a door if `door`.
/// Returns the status line and its colour.
fn status_line(def: &RoomDef, door: bool, unlocked: &UnlockedRooms, gold: f32, denied: bool) -> (String, Color) {
    if unlocked.contains(def.id) {
        let hint = if door { "Click to go in" } else { "Click to go here" };
        return (hint.to_string(), TIP_HINT);
    }
    let price = def.price;
    let short = (price as f32 - gold).ceil().max(0.0) as u32;
    if short == 0 && !denied {
        let how = if door { "click to unlock for" } else { "unlock at its door for" };
        (format!("Locked · {how} {price} gold"), TIP_OK)
    } else if short == 0 {
        (format!("Locked · {price} gold"), TIP_NO)
    } else {
        (format!("Locked · {price} gold (need {short} more)"), TIP_NO)
    }
}

/// Fills in and places the tooltip for the door or room under the cursor.
fn update_tooltip(
    time: Res<Time>,
    world: Res<WorldDefs>,
    rooms: Res<Rooms>,
    unlocked: Res<UnlockedRooms>,
    gold: Res<Gold>,
    mut denied: ResMut<Denied>,
    windows: Query<&Window>,
    doors: Query<(&Door, &Hovered)>,
    overlays: Query<(&RoomId, &Hovered, &InheritedVisibility), With<DimOverlay>>,
    mut tip: Query<(&mut Node, &ComputedNode), With<Tooltip>>,
    mut name: Query<&mut Text, (With<TipName>, Without<TipDesc>, Without<TipStatus>)>,
    mut desc: Query<&mut Text, (With<TipDesc>, Without<TipName>, Without<TipStatus>)>,
    mut status: Query<(&mut Text, &mut TextColor), (With<TipStatus>, Without<TipName>, Without<TipDesc>)>,
) {
    denied.0 = (denied.0 - time.delta_secs()).max(0.0);
    let Ok((mut node, computed)) = tip.single_mut() else {
        return;
    };
    // A door wins over the room it's in; rooms count only while dimmed.
    let hovered = doors.iter().find(|(_, h)| h.0).map(|(d, _)| (d.target, true)).or_else(|| {
        overlays
            .iter()
            .find(|(id, h, vis)| h.0 && vis.get() && **id != rooms.current)
            .map(|(id, _, _)| (*id, false))
    });
    let cursor = windows.single().ok().and_then(|w| w.cursor_position().map(|c| (c, w.size())));
    let (Some((id, door)), Some((cursor, window))) = (hovered, cursor) else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let Some(def) = world.get(id) else {
        node.display = Display::None;
        return;
    };
    let (line, color) = status_line(def, door, &unlocked, gold.0, denied.0 > 0.0);
    for mut t in &mut name {
        t.set_if_neq(Text::new(def.name));
    }
    for mut t in &mut desc {
        t.set_if_neq(Text::new(def.description));
    }
    for (mut t, mut c) in &mut status {
        t.set_if_neq(Text::new(line.clone()));
        c.set_if_neq(TextColor(color));
    }
    // Next to the cursor, flipped to the other side near the window's right
    // and bottom edges; shaking while a purchase is refused.
    let size = computed.size() * computed.inverse_scale_factor();
    let mut pos = cursor + TIP_OFFSET;
    if pos.x + size.x > window.x {
        pos.x = cursor.x - TIP_OFFSET.x - size.x;
    }
    if pos.y + size.y > window.y {
        pos.y = cursor.y - TIP_OFFSET.y - size.y;
    }
    let shake = if denied.0 > 0.0 { (denied.0 * 60.0).sin() * 3.0 } else { 0.0 };
    let (left, top) = (Val::Px((pos.x + shake).round()), Val::Px(pos.y.round()));
    if node.display != Display::Flex || node.left != left || node.top != top {
        node.display = Display::Flex;
        node.left = left;
        node.top = top;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::RoomArt;

    fn def(id: u32, price: u32) -> RoomDef {
        RoomDef {
            id: RoomId(id),
            name: "Test",
            description: "A room.",
            price,
            starts_unlocked: false,
            art: RoomArt::Painted { background: "", collision: "" },
            populate: None,
            decorate: None,
        }
    }

    #[test]
    fn buying_a_room_costs_its_price_once() {
        let room = def(3, 50);
        let mut unlocked = UnlockedRooms::default();
        let mut gold = Gold(60.0);
        assert_eq!(buy_room(&room, &mut gold, &mut unlocked), Ok(()));
        assert!(unlocked.contains(RoomId(3)));
        assert_eq!(gold.0, 10.0);
        // Already open: free.
        assert_eq!(buy_room(&room, &mut gold, &mut unlocked), Ok(()));
        assert_eq!(gold.0, 10.0);
    }

    #[test]
    fn short_of_gold_changes_nothing() {
        let room = def(4, 100);
        let mut unlocked = UnlockedRooms::default();
        let mut gold = Gold(64.5);
        assert_eq!(buy_room(&room, &mut gold, &mut unlocked), Err(36));
        assert!(!unlocked.contains(RoomId(4)));
        assert_eq!(gold.0, 64.5);
    }

    #[test]
    fn status_says_what_a_door_costs() {
        let room = def(5, 100);
        let unlocked = UnlockedRooms::default();
        let (line, color) = status_line(&room, true, &unlocked, 120.0, false);
        assert_eq!(line, "Locked · click to unlock for 100 gold");
        assert_eq!(color, TIP_OK);
        let (line, color) = status_line(&room, true, &unlocked, 30.0, false);
        assert_eq!(line, "Locked · 100 gold (need 70 more)");
        assert_eq!(color, TIP_NO);
        let open = UnlockedRooms([RoomId(5)].into());
        assert_eq!(status_line(&room, true, &open, 0.0, false).0, "Click to go in");
    }

    #[test]
    fn new_games_start_with_the_marked_rooms() {
        let mut a = def(0, 0);
        a.starts_unlocked = true;
        let b = def(1, 10);
        let unlocked = UnlockedRooms::starting(&[a, b]);
        assert!(unlocked.contains(RoomId(0)) && !unlocked.contains(RoomId(1)));
    }
}
