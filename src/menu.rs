//! The menus: the title screen the game opens on, the pause menu (Esc), the
//! save slots, and the settings.
//!
//! While any of it's up the game stands still (virtual time is paused), the
//! world can't be clicked, and the keys that work the world (the slot
//! numbers, Tab, the arrows, F5 and F9) do nothing; see [`menu_closed`].
//!
//! - **Title**: carry on with the game behind it (the last one saved, loaded
//!   at start), start a new one in a slot, load one, settings, quit.
//! - **Pause**: back to the game, save it to a slot, load one, settings, back
//!   to the title, quit.
//! - **Slots**: each with its pets and gold and when it was saved. Saving
//!   writes the game to the slot picked, which it then belongs to; loading or
//!   starting a new game in one does the same the other way round (a new game
//!   replaces what's in its slot only when it's saved).
//! - **Settings**: the UI's scale, and pixel-perfect drawing (see
//!   [`crate::settings`]). They take effect at once and are kept.

use std::time::SystemTime;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use crate::automation::AutomationActive;
use crate::inventory::{Inventory, Item};
use crate::save::{CurrentSlot, LoadRequest, NewGameRequest, SLOTS, SaveRequest, SlotInfo, ago, slot_info};
use crate::settings::Settings;

const DIM: Color = Color::srgba(0.05, 0.04, 0.03, 0.55);
const PANEL_BG: Color = Color::srgba(0.16, 0.12, 0.08, 0.96);
const PANEL_BORDER: Color = Color::srgb(0.55, 0.42, 0.2);
const TITLE: Color = Color::srgb(1.0, 0.86, 0.3);
const TEXT: Color = Color::srgb(0.93, 0.9, 0.85);
const FAINT: Color = Color::srgb(0.62, 0.57, 0.5);
const NOTE: Color = Color::srgb(0.55, 0.95, 0.5);
const BUTTON: Color = Color::srgb(0.27, 0.2, 0.13);
const BUTTON_HOT: Color = Color::srgb(0.42, 0.31, 0.17);
const BUTTON_OFF: Color = Color::srgb(0.2, 0.16, 0.12);
const BUTTON_BORDER: Color = Color::srgb(0.4, 0.3, 0.16);
const BUTTON_BORDER_HOT: Color = Color::srgb(1.0, 0.86, 0.3);
/// Over everything else on screen.
const MENU_Z: i32 = 100;
const BUTTON_WIDTH: f32 = 220.0;
const SLOT_WIDTH: f32 = 360.0;

/// The menu screens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Title,
    Pause,
    /// Pick a slot to save to.
    Save,
    /// Pick a slot to load.
    Load,
    /// Pick a slot to start a new game in.
    NewGame,
    Settings,
}

/// The screen up, if any, and what Back (and Esc) goes back to.
#[derive(Resource, Clone, PartialEq, Debug, Default)]
pub struct Menu {
    pub screen: Option<Screen>,
    /// Whether it was opened from the title (else from the game).
    from_title: bool,
    /// A line to show along with it: "Saved to slot 2".
    note: Option<String>,
    /// There's a game to carry on with (none on a first start).
    pub can_continue: bool,
}

impl Menu {
    /// Puts up the title screen.
    pub fn show_title(&mut self) {
        self.note = None;
        self.open(Screen::Title);
    }

    fn open(&mut self, screen: Screen) {
        if screen == Screen::Title {
            self.from_title = true;
        } else if screen == Screen::Pause {
            self.from_title = false;
        }
        self.screen = Some(screen);
    }

    /// Where Back goes from here: the title or pause screen it came from, or
    /// out of the pause menu into the game.
    fn back(&mut self) {
        self.note = None;
        self.screen = match self.screen {
            Some(Screen::Title) => Some(Screen::Title),
            Some(Screen::Pause) | None => None,
            Some(_) if self.from_title => Some(Screen::Title),
            Some(_) => Some(Screen::Pause),
        };
    }
}

/// Run condition: no menu's up, so the world can be worked.
pub fn menu_closed(menu: Option<Res<Menu>>) -> bool {
    menu.is_none_or(|m| m.screen.is_none())
}

/// What a button does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Do {
    Continue,
    Open(Screen),
    Back,
    Save(u8),
    Load(u8),
    NewGame(u8),
    UiScale(bool),
    PixelPerfect,
    WholeZoom,
    ToTitle,
    Quit,
}

#[derive(Component, Clone, Copy)]
struct MenuButton {
    does: Do,
    enabled: bool,
}

/// A button's words, for scenarios to find it by.
#[derive(Component, Clone, Debug)]
pub struct MenuLabel(pub String);

#[derive(Component)]
struct MenuRoot;

/// A new game's welcome note is to go up once the menu's away.
#[derive(Resource, Default)]
struct Welcome(bool);

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Menu>()
            .init_resource::<Welcome>()
            .add_systems(Startup, open_title.after(crate::setup))
            .add_systems(Update, (esc, pause_time, build_menu, hover_buttons, welcome).chain())
            .add_observer(on_click);
    }
}

/// The game opens on the title screen (except for scenarios, which go
/// straight into the game).
fn open_title(mut menu: ResMut<Menu>, automation: Option<Res<AutomationActive>>) {
    menu.can_continue = crate::save::latest_slot().is_some();
    if automation.is_none() {
        menu.open(Screen::Title);
    }
}

/// Esc: in the game, puts down what's in hand, or with the hand already in
/// hand, pauses; in the menus, goes back.
fn esc(key: Res<ButtonInput<KeyCode>>, mut menu: ResMut<Menu>, mut inv: ResMut<Inventory>) {
    if !key.just_pressed(KeyCode::Escape) {
        return;
    }
    if menu.screen.is_some() {
        menu.back();
        return;
    }
    if inv.held() != Item::Hand {
        let hand = inv.slots.iter().position(|s| s.is_some_and(|s| s.item == Item::Hand));
        let empty = inv.slots.iter().position(Option::is_none);
        if let Some(i) = hand.or(empty) {
            inv.selected = i;
            return;
        }
    }
    menu.open(Screen::Pause);
}

/// The game stands still while a menu's up.
fn pause_time(menu: Res<Menu>, mut time: ResMut<Time<Virtual>>) {
    let up = menu.screen.is_some();
    if up != time.is_paused() {
        if up {
            time.pause();
        } else {
            time.unpause();
        }
    }
}

fn on_click(
    click: On<PointerClick>,
    buttons: Query<&MenuButton>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut menu: ResMut<Menu>,
    mut slot: ResMut<CurrentSlot>,
    mut settings: ResMut<Settings>,
    mut welcome: ResMut<Welcome>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok(button) = buttons.get(click.entity) else {
        return;
    };
    if click.button != PointerButton::Primary || !button.enabled {
        return;
    }
    commands.spawn((AudioPlayer::new(assets.load("sfx/confirm.ogg")), PlaybackSettings::DESPAWN));
    match button.does {
        Do::Continue => {
            menu.screen = None;
            menu.note = None;
        }
        Do::Open(screen) => {
            menu.note = None;
            menu.open(screen);
        }
        Do::Back => menu.back(),
        Do::Save(n) => {
            slot.0 = n;
            commands.trigger(SaveRequest);
            menu.can_continue = true;
            menu.note = Some(format!("Saved to slot {n}"));
            menu.open(Screen::Pause);
        }
        Do::Load(n) => {
            slot.0 = n;
            commands.trigger(LoadRequest);
            menu.can_continue = true;
            menu.note = None;
            menu.screen = None;
        }
        Do::NewGame(n) => {
            slot.0 = n;
            commands.trigger(NewGameRequest);
            menu.can_continue = true;
            menu.note = None;
            menu.screen = None;
            welcome.0 = true;
        }
        Do::UiScale(up) => {
            settings.step_ui_scale(up);
            settings.write();
        }
        Do::PixelPerfect => {
            settings.pixel_perfect = !settings.pixel_perfect;
            settings.write();
        }
        Do::WholeZoom => {
            settings.whole_zoom = !settings.whole_zoom;
            settings.write();
        }
        Do::ToTitle => {
            menu.note = None;
            menu.open(Screen::Title);
        }
        Do::Quit => {
            exit.write(AppExit::Success);
        }
    }
}

/// A new game's welcome note.
fn welcome(mut commands: Commands, mut welcome: ResMut<Welcome>, menu: Res<Menu>, assets: Res<AssetServer>) {
    if welcome.0 && menu.screen.is_none() {
        welcome.0 = false;
        commands.spawn(crate::textbox(&assets));
    }
}

/// Puts up the screen that's open, afresh whenever it (or what it shows)
/// changes.
#[allow(clippy::too_many_arguments)]
fn build_menu(
    mut commands: Commands,
    menu: Res<Menu>,
    settings: Res<Settings>,
    slot: Res<CurrentSlot>,
    assets: Res<AssetServer>,
    roots: Query<Entity, With<MenuRoot>>,
) {
    if !menu.is_changed() && !settings.is_changed() && !slot.is_changed() {
        return;
    }
    for e in &roots {
        commands.entity(e).despawn();
    }
    let Some(screen) = menu.screen else {
        return;
    };
    let font = assets.load("fonts/unifont-16.0.03.otf");
    let text = |s: &str, size: f32, color: Color| {
        (
            Text::new(s),
            TextFont { font: font.clone().into(), font_size: FontSize::Px(size), ..default() },
            TextColor(color),
            Pickable::IGNORE,
        )
    };
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                position_type: PositionType::Absolute,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            // Over the world: it can't be clicked through.
            BackgroundColor(if screen == Screen::Title { DIM.with_alpha(0.35) } else { DIM }),
            GlobalZIndex(MENU_Z),
            MenuRoot,
        ))
        .id();
    let panel = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(22.0), Val::Px(16.0)),
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(PANEL_BG),
            BorderColor::all(PANEL_BORDER),
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .id();
    let heading = match screen {
        Screen::Title => "Virtual Pet",
        Screen::Pause => "Paused",
        Screen::Save => "Save game",
        Screen::Load => "Load game",
        Screen::NewGame => "New game",
        Screen::Settings => "Settings",
    };
    let big = if screen == Screen::Title { 32.0 } else { 16.0 };
    commands.spawn((text(heading, big, TITLE), Node { margin: UiRect::bottom(Val::Px(6.0)), ..default() }, ChildOf(panel)));
    if let Some(note) = &menu.note {
        commands.spawn((text(note, 16.0, NOTE), ChildOf(panel)));
    }
    let mut button = |label: &str, does: Do, enabled: bool| {
        spawn_button(&mut commands, panel, text(label, 16.0, if enabled { TEXT } else { FAINT }), label, does, enabled, BUTTON_WIDTH);
    };
    match screen {
        Screen::Title => {
            if menu.can_continue {
                button("Continue", Do::Continue, true);
            }
            button("New game", Do::Open(Screen::NewGame), true);
            button("Load game", Do::Open(Screen::Load), any_saved());
            button("Settings", Do::Open(Screen::Settings), true);
            button("Quit", Do::Quit, true);
        }
        Screen::Pause => {
            button("Resume", Do::Continue, true);
            button("Save game", Do::Open(Screen::Save), true);
            button("Load game", Do::Open(Screen::Load), any_saved());
            button("Settings", Do::Open(Screen::Settings), true);
            button("Main menu", Do::ToTitle, true);
            button("Quit", Do::Quit, true);
        }
        Screen::Save | Screen::Load | Screen::NewGame => {
            let now = SystemTime::now();
            let hint = match screen {
                Screen::Save => "Pick a slot to save to",
                Screen::Load => "Pick a slot to load",
                _ => "Pick a slot for the new game",
            };
            commands.spawn((text(hint, 16.0, FAINT), ChildOf(panel)));
            for n in 1..=SLOTS {
                let info = slot_info(n);
                let (does, enabled) = match screen {
                    Screen::Save => (Do::Save(n), true),
                    Screen::Load => (Do::Load(n), info.is_some()),
                    _ => (Do::NewGame(n), true),
                };
                let current = slot.0 == n && menu.can_continue;
                spawn_slot(&mut commands, panel, &font, n, info.as_ref(), current, now, does, enabled);
            }
            if screen == Screen::NewGame {
                commands.spawn((text("A game in the slot is replaced\nwhen the new one's saved", 16.0, FAINT), ChildOf(panel)));
            }
            spawn_button(&mut commands, panel, text("Back", 16.0, TEXT), "Back", Do::Back, true, BUTTON_WIDTH);
        }
        Screen::Settings => {
            let row = commands
                .spawn((
                    Node { column_gap: Val::Px(6.0), align_items: AlignItems::Center, ..default() },
                    Pickable::IGNORE,
                    ChildOf(panel),
                ))
                .id();
            let first = settings.ui_scale <= crate::settings::UI_SCALES[0] + 1e-3;
            let last = settings.ui_scale >= crate::settings::UI_SCALES[crate::settings::UI_SCALES.len() - 1] - 1e-3;
            spawn_button(&mut commands, row, text("<", 16.0, if first { FAINT } else { TEXT }), "UI smaller", Do::UiScale(false), !first, 28.0);
            commands.spawn((
                text(&format!("UI scale {}x", settings.ui_scale), 16.0, TEXT),
                Node { width: Val::Px(150.0), justify_content: JustifyContent::Center, ..default() },
                TextLayout::justify(Justify::Center),
                ChildOf(row),
            ));
            spawn_button(&mut commands, row, text(">", 16.0, if last { FAINT } else { TEXT }), "UI bigger", Do::UiScale(true), !last, 28.0);
            let pixel = format!("Pixel-perfect: {}", if settings.pixel_perfect { "on" } else { "off" });
            spawn_button(&mut commands, panel, text(&pixel, 16.0, TEXT), "Pixel-perfect", Do::PixelPerfect, true, BUTTON_WIDTH);
            commands.spawn((
                text("Draws the world at its own pixels,\nthen blows them up to fit", 16.0, FAINT),
                ChildOf(panel),
            ));
            // Only means anything with the pixels on.
            let pixels = settings.pixel_perfect;
            let whole = format!("Whole-step zoom: {}", if settings.whole_zoom { "on" } else { "off" });
            spawn_button(&mut commands, panel, text(&whole, 16.0, if pixels { TEXT } else { FAINT }), "Whole-step zoom", Do::WholeZoom, pixels, BUTTON_WIDTH);
            commands.spawn((
                text("Zooms in whole steps, so every\npixel comes out the same size", 16.0, FAINT),
                ChildOf(panel),
            ));
            spawn_button(&mut commands, panel, text("Back", 16.0, TEXT), "Back", Do::Back, true, BUTTON_WIDTH);
        }
    }
}

fn any_saved() -> bool {
    (1..=SLOTS).any(crate::save::save_exists)
}

fn spawn_button(commands: &mut Commands, parent: Entity, label: impl Bundle, name: &str, does: Do, enabled: bool, width: f32) {
    commands.spawn((
        Node {
            width: Val::Px(width),
            justify_content: JustifyContent::Center,
            padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
            border: UiRect::all(Val::Px(2.0)),
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(if enabled { BUTTON } else { BUTTON_OFF }),
        BorderColor::all(BUTTON_BORDER),
        Hovered::default(),
        MenuButton { does, enabled },
        MenuLabel(name.to_string()),
        ChildOf(parent),
        children![label],
    ));
}

/// A save slot's button: its number, and what's in it.
#[allow(clippy::too_many_arguments)]
fn spawn_slot(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    n: u8,
    info: Option<&SlotInfo>,
    current: bool,
    now: SystemTime,
    does: Do,
    enabled: bool,
) {
    let line = |s: String, color: Color| {
        (
            Text::new(s),
            TextFont { font: font.clone().into(), font_size: FontSize::Px(16.0), ..default() },
            TextColor(if enabled { color } else { FAINT }),
            Pickable::IGNORE,
        )
    };
    let title = format!("Slot {n}{}", if current { " (this game)" } else { "" });
    let (when, about) = match info {
        Some(info) => (
            info.saved.map_or(String::new(), |t| format!("saved {}", ago(t, now))),
            format!("{} · {} gold", describe_pets(info), info.gold.floor() as i64),
        ),
        None => (String::new(), "Empty".to_string()),
    };
    let button = commands
        .spawn((
            Node {
                width: Val::Px(SLOT_WIDTH),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(if enabled { BUTTON } else { BUTTON_OFF }),
            BorderColor::all(BUTTON_BORDER),
            Hovered::default(),
            MenuButton { does, enabled },
            MenuLabel(format!("Slot {n}")),
            ChildOf(parent),
        ))
        .id();
    // Its number (and when it was saved) over who's in it.
    let top = commands
        .spawn((Node { justify_content: JustifyContent::SpaceBetween, ..default() }, Pickable::IGNORE, ChildOf(button)))
        .id();
    commands.spawn((line(title, TITLE), ChildOf(top)));
    commands.spawn((line(when, FAINT), ChildOf(top)));
    commands.spawn((line(about, TEXT), ChildOf(button)));
}

/// "Pochi 3, Tama 1, Mochi 2, Biscuit 5": who's in a save, and their levels.
fn describe_pets(info: &SlotInfo) -> String {
    if info.pets.is_empty() {
        return "No pets".to_string();
    }
    info.pets.iter().map(|(name, level)| format!("{name} {level}")).collect::<Vec<_>>().join(", ")
}

/// Buttons light up under the cursor.
fn hover_buttons(mut buttons: Query<(&MenuButton, &Hovered, &mut BackgroundColor, &mut BorderColor)>) {
    for (button, hovered, mut bg, mut border) in &mut buttons {
        let hot = hovered.get() && button.enabled;
        let want = if !button.enabled {
            BUTTON_OFF
        } else if hot {
            BUTTON_HOT
        } else {
            BUTTON
        };
        bg.set_if_neq(BackgroundColor(want));
        let edge = BorderColor::all(if hot { BUTTON_BORDER_HOT } else { BUTTON_BORDER });
        border.set_if_neq(edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_goes_where_the_menu_came_from() {
        let mut menu = Menu::default();
        menu.open(Screen::Title);
        menu.open(Screen::Settings);
        menu.back();
        assert_eq!(menu.screen, Some(Screen::Title));
        menu.back();
        assert_eq!(menu.screen, Some(Screen::Title), "the title stays up");

        menu.open(Screen::Pause);
        menu.open(Screen::Save);
        menu.back();
        assert_eq!(menu.screen, Some(Screen::Pause));
        menu.back();
        assert_eq!(menu.screen, None, "out of the pause menu, into the game");
    }

    #[test]
    fn a_slot_names_its_pets() {
        let info = SlotInfo { pets: vec![("Pochi".into(), 3), ("Tama".into(), 1)], gold: 12.0, saved: None };
        assert_eq!(describe_pets(&info), "Pochi 3, Tama 1");
        assert_eq!(describe_pets(&SlotInfo { pets: vec![], gold: 0.0, saved: None }), "No pets");
    }
}
