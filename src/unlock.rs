//! Locked rooms: which rooms the player has opened, buying the rest with gold,
//! and the tooltip that says what lies behind a door.
//!
//! Every room has a name, a short description and a price ([`RoomDef`]). A
//! door into a locked room carries a padlock; clicking it buys the room if
//! there's enough [`Gold`] (with a flash of light and a chime) and goes in,
//! and otherwise buzzes and the tooltip shakes. Locked rooms aren't shown at
//! all, and the camera keeps to the rooms that are open. Hovering a door, or
//! a room that isn't the current one, shows the tooltip.

use std::collections::{HashMap, HashSet};

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::gold::{CoinArt, Gold, burst};
use crate::room::{
    CameraController, DimOverlay, Door, Padlock, Room, RoomDef, RoomId, Rooms, WorldDefs, focus_room,
};

/// Tooltip colours.
const TIP_BG: Color = Color::srgba(0.16, 0.12, 0.08, 0.92);
const TIP_BORDER: Color = Color::srgb(0.55, 0.42, 0.2);
const TIP_NAME: Color = Color::srgb(1.0, 0.86, 0.3);
const TIP_TEXT: Color = Color::srgb(0.93, 0.9, 0.85);
const TIP_OK: Color = Color::srgb(0.55, 0.95, 0.5);
const TIP_NO: Color = Color::srgb(1.0, 0.45, 0.4);
const TIP_HINT: Color = Color::srgb(0.7, 0.68, 0.64);
const TIP_WIDTH: f32 = 230.0;

pub struct UnlockPlugin;

impl Plugin for UnlockPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UnlockedRooms>()
            .init_resource::<Denied>()
            .add_systems(Startup, setup_tooltip)
            .init_resource::<DoorNotes>()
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
        let mut unlocked = Self(defs.iter().filter(|d| d.starts_unlocked).map(|d| d.id).collect());
        unlocked.open_dependents(defs);
        unlocked
    }

    pub fn contains(&self, id: RoomId) -> bool {
        self.0.contains(&id)
    }

    /// Opens `id` and every room that opens with it.
    pub fn open(&mut self, id: RoomId, defs: &[RoomDef]) {
        self.0.insert(id);
        self.open_dependents(defs);
    }

    /// Opens every room whose [`RoomDef::unlocked_with`] room is open (and
    /// theirs, and so on). Saves from before a dependent room existed get it
    /// this way too.
    pub fn open_dependents(&mut self, defs: &[RoomDef]) {
        loop {
            let more: Vec<RoomId> = defs
                .iter()
                .filter(|d| !self.contains(d.id) && d.unlocked_with.is_some_and(|w| self.contains(w)))
                .map(|d| d.id)
                .collect();
            if more.is_empty() {
                return;
            }
            self.0.extend(more);
        }
    }
}

/// On a door that does something else when clicked (the tower's entrance):
/// [`door_clicked`] leaves it alone.
#[derive(Component)]
pub struct ScriptedDoor;

/// What the tooltip's last line says over particular doors, instead of the
/// usual: the text and whether it reads as good news.
#[derive(Resource, Default)]
pub struct DoorNotes(pub HashMap<Entity, (String, bool)>);

/// Counts down after a refused purchase: the tooltip shakes and its price
/// shows red meanwhile.
#[derive(Resource, Default)]
struct Denied(f32);

/// Pays for room `def` out of `gold` and unlocks it. Already unlocked costs
/// nothing; short of gold, returns how much more is needed and changes nothing.
pub fn buy_room(def: &RoomDef, defs: &[RoomDef], gold: &mut Gold, unlocked: &mut UnlockedRooms) -> Result<(), u32> {
    if unlocked.contains(def.id) {
        return Ok(());
    }
    if !def.for_sale() {
        return Err(0);
    }
    let price = def.price as f32;
    if gold.0 + 1e-3 < price {
        return Err((price - gold.0).ceil() as u32);
    }
    gold.0 = (gold.0 - price).max(0.0);
    unlocked.open(def.id, defs);
    Ok(())
}

/// Clicking a door goes through it, buying the room first if it's locked.
fn door_clicked(
    press: On<PointerPress>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
    world: Res<WorldDefs>,
    doors: Query<(&Door, &GlobalTransform), Without<ScriptedDoor>>,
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
        if buy_room(def, &world.defs, &mut gold, &mut unlocked).is_err() {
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
    drag: Res<crate::room::CameraDrag>,
) {
    // A drag across a dimmed room pans the camera rather than going there.
    if click.button != PointerButton::Primary || drag.panned {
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

/// Shows padlocks on the doors into locked rooms that are for sale (rooms
/// that open some other way, like the tower's floors and the trash, don't
/// show one), and hides locked rooms (with everything in them).
fn sync_locks(
    unlocked: Res<UnlockedRooms>,
    world: Option<Res<WorldDefs>>,
    mut padlocks: Query<(&Padlock, &mut Visibility), Without<Room>>,
    mut rooms: Query<(&RoomId, &mut Visibility), With<Room>>,
) {
    for (padlock, mut vis) in &mut padlocks {
        let earned = world.as_ref().and_then(|w| w.get(padlock.room)).is_some_and(|d| d.earned);
        let want = if unlocked.contains(padlock.room) || earned { Visibility::Hidden } else { Visibility::Inherited };
        vis.set_if_neq(want);
    }
    for (id, mut vis) in &mut rooms {
        let want = if unlocked.contains(*id) { Visibility::Inherited } else { Visibility::Hidden };
        vis.set_if_neq(want);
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
fn status_line(
    def: &RoomDef,
    with: Option<&RoomDef>,
    door: bool,
    unlocked: &UnlockedRooms,
    gold: f32,
    denied: bool,
) -> (String, Color) {
    if unlocked.contains(def.id) {
        let hint = if door { "Click to go in" } else { "Click to go here" };
        return (hint.to_string(), TIP_HINT);
    }
    if let Some(with) = with {
        return (format!("Locked · opens with the {}", with.name), TIP_NO);
    }
    if def.earned && crate::tower::floor_of(def.id).is_some() {
        return ("Locked · clear the floor below to open".to_string(), TIP_NO);
    }
    if def.earned {
        return ("Locked · opens once something's thrown away".to_string(), TIP_NO);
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
    ui: Res<UiScale>,
    time: Res<Time>,
    world: Res<WorldDefs>,
    rooms: Res<Rooms>,
    unlocked: Res<UnlockedRooms>,
    gold: Res<Gold>,
    mut denied: ResMut<Denied>,
    windows: Query<&Window>,
    notes: Res<DoorNotes>,
    doors: Query<(Entity, &Door, &Hovered)>,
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
    let hovered_door = doors.iter().find(|(.., h)| h.0);
    let note = hovered_door.and_then(|(e, ..)| notes.0.get(&e));
    let hovered = hovered_door.map(|(_, d, _)| (d.target, true)).or_else(|| {
        overlays
            .iter()
            .find(|(id, h, vis)| h.0 && vis.get() && **id != rooms.current)
            .map(|(id, _, _)| (*id, false))
    });
    // In the UI's units (see `UiScale`), as the tooltip's placed in them.
    let cursor = windows.single().ok().and_then(|w| w.cursor_position().map(|c| (c / ui.0, w.size() / ui.0)));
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
    let with = def.unlocked_with.and_then(|w| world.get(w));
    let (line, color) = match note {
        Some((text, good)) => (text.clone(), if *good { TIP_OK } else { TIP_NO }),
        None => status_line(def, with, door, &unlocked, gold.0, denied.0 > 0.0),
    };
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
    // Up and left of the cursor (see [`crate::tooltip::place`]); shaking
    // while a purchase is refused.
    let size = computed.size() * computed.inverse_scale_factor();
    let pos = crate::tooltip::place(cursor, size, window);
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
            unlocked_with: None,
            earned: false,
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
        assert_eq!(buy_room(&room, &[], &mut gold, &mut unlocked), Ok(()));
        assert!(unlocked.contains(RoomId(3)));
        assert_eq!(gold.0, 10.0);
        // Already open: free.
        assert_eq!(buy_room(&room, &[], &mut gold, &mut unlocked), Ok(()));
        assert_eq!(gold.0, 10.0);
    }

    #[test]
    fn short_of_gold_changes_nothing() {
        let room = def(4, 100);
        let mut unlocked = UnlockedRooms::default();
        let mut gold = Gold(64.5);
        assert_eq!(buy_room(&room, &[], &mut gold, &mut unlocked), Err(36));
        assert!(!unlocked.contains(RoomId(4)));
        assert_eq!(gold.0, 64.5);
    }

    #[test]
    fn status_says_what_a_door_costs() {
        let room = def(5, 100);
        let unlocked = UnlockedRooms::default();
        let (line, color) = status_line(&room, None, true, &unlocked, 120.0, false);
        assert_eq!(line, "Locked · click to unlock for 100 gold");
        assert_eq!(color, TIP_OK);
        let (line, color) = status_line(&room, None, true, &unlocked, 30.0, false);
        assert_eq!(line, "Locked · 100 gold (need 70 more)");
        assert_eq!(color, TIP_NO);
        let open = UnlockedRooms([RoomId(5)].into());
        assert_eq!(status_line(&room, None, true, &open, 0.0, false).0, "Click to go in");
    }

    #[test]
    fn new_games_start_with_the_marked_rooms() {
        let mut a = def(0, 0);
        a.starts_unlocked = true;
        let b = def(1, 10);
        let unlocked = UnlockedRooms::starting(&[a, b]);
        assert!(unlocked.contains(RoomId(0)) && !unlocked.contains(RoomId(1)));
    }

    #[test]
    fn rooms_open_with_the_room_they_hang_off() {
        let hall = def(3, 50);
        let mut west = def(9, 0);
        west.unlocked_with = Some(RoomId(3));
        let mut floor = def(100, 0);
        floor.unlocked_with = Some(RoomId(9));
        let defs = [hall.clone(), west.clone(), floor.clone()];
        let mut unlocked = UnlockedRooms::default();
        // Not for sale on their own.
        assert_eq!(buy_room(&west, &defs, &mut Gold(999.0), &mut unlocked), Err(0));
        assert!(!unlocked.contains(RoomId(9)));
        assert_eq!(status_line(&west, Some(&hall), true, &unlocked, 999.0, false).0, "Locked · opens with the Test");
        // Buying the hall opens the chain.
        assert_eq!(buy_room(&hall, &defs, &mut Gold(60.0), &mut unlocked), Ok(()));
        assert!(unlocked.contains(RoomId(9)) && unlocked.contains(RoomId(100)));
        // An old save with just the hall open gets them too.
        let mut old = UnlockedRooms([RoomId(3)].into());
        old.open_dependents(&defs);
        assert_eq!(old, unlocked);
    }

    #[test]
    fn earned_rooms_cant_be_bought() {
        let mut floor = def(101, 0);
        floor.earned = true;
        let mut unlocked = UnlockedRooms::default();
        assert_eq!(buy_room(&floor, &[], &mut Gold(999.0), &mut unlocked), Err(0));
        assert_eq!(status_line(&floor, None, true, &unlocked, 999.0, false).0, "Locked · clear the floor below to open");
    }
}
