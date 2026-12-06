//! Test automation: in-engine screenshots and scripted scenarios.
//!
//! Screenshots are taken with Bevy's own [`Screenshot`] API, which writes the
//! exact framebuffer to `/tmp/vp/*.png` — no compositor, no window hunting.
//! [`ScreenshotPlugin`] adds an always-on F12 manual capture. [`ScenarioPlugin`]
//! runs a scripted [`Action`] list (wait / screenshot / click a door / mouse
//! moves and presses / save / load / exit) so interactions can be exercised and
//! captured headlessly via `VP_SCENARIO=<name>`. Input is injected
//! synthetically — mouse actions write the same window cursor position and
//! messages a real mouse produces
//! (both the typed `CursorMoved` / `MouseButtonInput` that `ButtonInput` reads
//! and the `WindowEvent` copies that picking reads), so they behave like the
//! real thing. No OS-level input tools are needed.

use std::fs;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::prelude::*;
use bevy::render::view::window::screenshot::{Screenshot, save_to_disk};
use bevy::window::{CursorMoved, WindowEvent};

use crate::CarriableKind;
use crate::gold::Gold;
use crate::room::{CameraController, Door, Room, RoomId, Rooms, WorldDefs, focus_room};
use crate::save::{LoadRequest, SaveRequest};
use crate::equip::EquipSlot;
use crate::gear::{Gear, GearSlot};
use crate::inventory::{Grip, Inventory, Item, Slot};
use crate::shop::ShopSpot;
use crate::unlock::UnlockedRooms;
use crate::virtualpet::VirtualPet;

const SHOT_DIR: &str = "/tmp/vp";

/// Always-on convenience: press F12 to dump the current frame to `/tmp/vp/`.
pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShotCount>()
            .add_systems(Update, screenshot_on_key);
    }
}

#[derive(Resource, Default)]
struct ShotCount(u32);

fn screenshot_on_key(
    key: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut count: ResMut<ShotCount>,
) {
    if !key.just_pressed(KeyCode::F12) {
        return;
    }
    let n = count.0;
    count.0 += 1;
    capture(&mut commands, format!("manual_{n}"));
}

/// Present (via [`ScenarioPlugin`]) when the app is running a scenario, so
/// `setup` can skip the welcome textbox and start a fresh deterministic world.
#[derive(Resource)]
pub struct AutomationActive;

/// One scripted step. Most complete in a single frame; `WaitReady`, `Wait` and
/// `Shot` span several so assets settle and captures flush before the next step.
#[derive(Clone, Copy)]
pub enum Action {
    /// Block until the solver has placed the rooms.
    WaitReady,
    /// Block for N frames.
    Wait(u32),
    /// Block until a pet's in the tower (at most 30 s).
    WaitInTower,
    /// Capture a screenshot to `/tmp/vp/<name>.png`.
    Shot(&'static str),
    /// Focus a room directly, centred.
    Focus(RoomId),
    /// Show or leave the overview of the whole house.
    Overview(bool),
    /// Set the player's gold.
    GiveGold(f32),
    /// Put the mouse cursor on the door in room `.0` that leads to room `.1`.
    CursorToDoor(RoomId, RoomId),
    /// Press and release the left mouse button where the cursor is.
    Click,
    /// Coins worth this much spilling onto the floor of a room (room-local).
    SpillCoins(RoomId, Vec2, f32),
    /// Right-click: the selected pet goes there.
    RightClick,
    /// One notch of the scroll wheel: up (positive) zooms in.
    Scroll(f32),
    /// Put the mouse cursor over the first item of this kind, offset (world
    /// units) from the item's position.
    CursorToItem(CarriableKind, Vec2),
    /// Put the mouse cursor over the first item of this kind in a room,
    /// offset (world units) from the item's position.
    CursorToItemIn(RoomId, CarriableKind, Vec2),
    /// Put the mouse cursor at a room-local point.
    CursorTo(RoomId, Vec2),
    /// Put the mouse cursor at a window position (logical px from top-left).
    CursorToScreen(Vec2),
    /// Put the mouse cursor over the named pet, offset (world units) from its
    /// feet.
    CursorToPet(&'static str, Vec2),
    /// Put the mouse cursor on an inventory slot (0-7 the hotbar, then the
    /// bag row by row).
    CursorToSlot(usize),
    /// Put the mouse cursor on the inventory's grip bar.
    CursorToGrip,
    /// Take an inventory slot in hand without the mouse.
    SelectSlot(usize),
    /// Put the mouse cursor on one of the shop's spots.
    CursorToShopSpot(usize),
    /// Open every room (but the tower's floors, which are won).
    UnlockAll,
    /// Open the tower's floors up to this one.
    OpenFloors(u32),
    /// Set the named pet's level.
    PetLevel(&'static str, u32),
    /// Set the named pet's health.
    PetHealth(&'static str, f32),
    /// Set the named pet's energy.
    PetEnergy(&'static str, f32),
    /// Eat every plate in the world clean.
    EmptyPlates,
    /// Put an item in the inventory.
    GiveItem(Item),
    /// Put gear straight on the named pet.
    Wear(&'static str, Gear),
    /// Take the named pet's gear off a slot (into thin air).
    TakeOff(&'static str, GearSlot),
    /// Put the named pet straight into a room, at a room-local spot.
    PutPet(&'static str, RoomId, Vec2),
    /// Put the mouse cursor on a slot of the gear panel.
    CursorToEquipSlot(GearSlot),
    /// Press the left mouse button.
    MouseDown,
    /// Release the left mouse button.
    MouseUp,
    /// Save the world.
    Save,
    /// Reload the world from disk.
    Load,
    /// Press and let go of a key.
    Key(KeyCode),
    /// Put up the title screen (scenarios start without it).
    ShowTitle,
    /// Move the cursor onto the menu button with these words.
    CursorToButton(&'static str),
    /// Turn pixel-perfect drawing on or off.
    PixelPerfect(bool),
    /// Turn whole-step zoom on or off.
    WholeZoom(bool),
    /// Draw the UI at this scale.
    UiScale(f32),
    /// Quit the app (ends the scenario run).
    Exit,
}

/// Runs a fixed [`Action`] list, then exits. Added only when `VP_SCENARIO` is set.
pub struct ScenarioPlugin {
    pub actions: Vec<Action>,
}

impl Plugin for ScenarioPlugin {
    fn build(&self, app: &mut App) {
        fs::create_dir_all(SHOT_DIR).ok();
        // Saves and settings go somewhere of their own (and start afresh).
        crate::save::keep_apart();
        fs::remove_dir_all(crate::save::save_dir()).ok();
        // A command that fails (say, on an entity that's gone) panics in a
        // release build; make it fail the run here too, not just warn.
        app.insert_resource(bevy::ecs::error::FallbackErrorHandler(bevy::ecs::error::panic))
            .insert_resource(AutomationActive)
            .insert_resource(ScenarioRunner {
                actions: self.actions.clone(),
                index: 0,
                wait: 0,
            })
            .add_systems(Update, run_scenario);
    }
}

#[derive(Resource)]
struct ScenarioRunner {
    actions: Vec<Action>,
    index: usize,
    /// Frames spent on the current action.
    wait: u32,
}

fn run_scenario(
    mut commands: Commands,
    mut runner: ResMut<ScenarioRunner>,
    mut rooms: ResMut<Rooms>,
    room_q: Query<&Room>,
    doors: Query<(&Door, &RoomId, &GlobalTransform)>,
    mut cam: Query<&mut CameraController>,
    mut exit: MessageWriter<AppExit>,
    mut windows: Query<(Entity, &mut Window)>,
    camera: Query<(&Camera, &GlobalTransform), With<crate::room::CameraController>>,
    items: Query<(&CarriableKind, &RoomId, &GlobalTransform)>,
    mut pets: Query<(Entity, &mut VirtualPet, &GlobalTransform)>,
    slots: Query<(&Slot, &UiGlobalTransform, &ComputedNode)>,
    grip: Query<(&UiGlobalTransform, &ComputedNode), With<Grip>>,
    spots: Query<(&ShopSpot, &GlobalTransform)>,
    mut world: ScenarioWorld,
    mut input: MouseWriters,
) {
    let Some(&action) = runner.actions.get(runner.index) else {
        return;
    };
    let done = match action {
        Action::WaitReady => rooms.laid_out,
        Action::Wait(frames) => {
            runner.wait += 1;
            runner.wait >= frames
        }
        Action::WaitInTower => {
            runner.wait += 1;
            world.tower.as_ref().is_some_and(|t| t.occupant.is_some()) || runner.wait > 1800
        }
        Action::Shot(name) => {
            if runner.wait == 0 {
                capture(&mut commands, name.to_string());
            }
            runner.wait += 1;
            runner.wait > 4 // give the capture a few frames to flush to disk
        }
        Action::Focus(room) => {
            match rooms.by_id.get(&room).and_then(|e| room_q.get(*e).ok()).map(|r| r.center) {
                Some(center) => focus_room(&mut rooms, &mut cam, room, center),
                None => warn!("scenario: no room {room:?}"),
            }
            true
        }
        Action::Overview(on) => {
            // Leaving it goes back to the current room, as Tab does.
            let center = rooms.by_id.get(&rooms.current).and_then(|e| room_q.get(*e).ok()).map(|r| r.center);
            for mut controller in &mut cam {
                controller.overview = on;
                if let (false, Some(center)) = (on, center) {
                    controller.offset = center;
                    controller.settle = true;
                }
            }
            true
        }
        Action::OpenFloors(n) => {
            world.unlocked.0.extend((1..=n).map(crate::tower::floor_room));
            true
        }
        Action::PetLevel(name, level) => {
            match pets.iter_mut().find(|(_, p, _)| p.name == name) {
                Some((_, mut p, _)) => {
                    p.level = level;
                    p.health = p.max_health();
                    p.energy = p.max_energy();
                }
                None => warn!("scenario: no pet {name}"),
            }
            true
        }
        Action::PetHealth(name, health) => {
            match pets.iter_mut().find(|(_, p, _)| p.name == name) {
                Some((_, mut p, _)) => {
                    p.health = health;
                    // Dead means dead: no healing it back up on a full stomach.
                    if health <= 0.0 {
                        p.energy = 0.0;
                    }
                }
                None => warn!("scenario: no pet {name}"),
            }
            true
        }
        Action::GiveGold(amount) => {
            world.gold.0 = amount;
            true
        }
        Action::CursorToDoor(room, to) => {
            match doors.iter().find(|(door, id, _)| **id == room && door.target == to) {
                Some((_, _, tf)) => move_cursor(tf.translation().truncate(), &mut windows, &camera, &mut input),
                None => warn!("scenario: no door from {room:?} to {to:?}"),
            }
            true
        }
        Action::Click | Action::RightClick => {
            let button = if matches!(action, Action::Click) { MouseButton::Left } else { MouseButton::Right };
            // Press on the first frame, release on the third.
            let state = match runner.wait {
                0 => Some(ButtonState::Pressed),
                2 => Some(ButtonState::Released),
                _ => None,
            };
            if let (Some(state), Ok((window, _))) = (state, windows.single()) {
                let event = MouseButtonInput { button, state, window };
                input.buttons.write(event);
                input.window.write(WindowEvent::MouseButtonInput(event));
            }
            runner.wait += 1;
            runner.wait > 2
        }
        Action::Scroll(y) => {
            if let Ok((window, _)) = windows.single() {
                let event = MouseWheel { unit: MouseScrollUnit::Line, x: 0.0, y, window, phase: TouchPhase::Moved };
                input.wheel.write(event);
                input.window.write(WindowEvent::MouseWheel(event));
            }
            true
        }
        Action::CursorToItem(kind, offset) => {
            match items.iter().find(|(k, ..)| **k == kind) {
                Some((.., tf)) => {
                    let world = tf.translation().truncate() + offset;
                    move_cursor(world, &mut windows, &camera, &mut input);
                }
                None => warn!("scenario: no {kind:?} found"),
            }
            true
        }
        Action::CursorToItemIn(room, kind, offset) => {
            match items.iter().find(|(k, id, _)| **k == kind && **id == room) {
                Some((.., tf)) => {
                    let world = tf.translation().truncate() + offset;
                    move_cursor(world, &mut windows, &camera, &mut input);
                }
                None => warn!("scenario: no {kind:?} in {room:?}"),
            }
            true
        }
        Action::CursorToScreen(position) => {
            set_cursor(position, &mut windows, &mut input);
            true
        }
        Action::CursorToPet(name, offset) => {
            match pets.iter().find(|(_, p, _)| p.name == name) {
                Some((_, _, tf)) => move_cursor(tf.translation().truncate() + offset, &mut windows, &camera, &mut input),
                None => warn!("scenario: no pet {name}"),
            }
            true
        }
        Action::CursorToSlot(i) => {
            match slots.iter().find(|(s, ..)| s.0 == i) {
                Some((_, tf, _)) => set_cursor(tf.translation / windows.single().map_or(1.0, |w| w.1.scale_factor()), &mut windows, &mut input),
                None => warn!("scenario: no slot {i}"),
            }
            true
        }
        Action::CursorToGrip => {
            if let Ok((tf, _)) = grip.single() {
                set_cursor(tf.translation / windows.single().map_or(1.0, |w| w.1.scale_factor()), &mut windows, &mut input);
            }
            true
        }
        Action::SpillCoins(room, at, value) => {
            match rooms.by_id.get(&room) {
                Some(&e) => crate::habits::spill_hoard(
                    &mut commands,
                    &world.coin_art,
                    &mut world.coin_rng,
                    e,
                    room,
                    at,
                    value,
                ),
                None => warn!("scenario: no room {room:?}"),
            }
            true
        }
        Action::GiveItem(item) => {
            if !world.inventory.add(item, 1) {
                warn!("scenario: no room for {item:?}");
            }
            true
        }
        Action::Wear(name, gear) => {
            match pets.iter_mut().find(|(_, p, _)| p.name == name) {
                Some((_, mut p, _)) => {
                    p.gear.equip(gear);
                }
                None => warn!("scenario: no pet {name}"),
            }
            true
        }
        Action::PetEnergy(name, energy) => {
            match pets.iter_mut().find(|(_, p, _)| p.name == name) {
                Some((_, mut p, _)) => p.energy = energy,
                None => warn!("scenario: no pet {name}"),
            }
            true
        }
        Action::EmptyPlates => {
            for mut plate in &mut world.plates {
                plate.food = 0.0;
            }
            true
        }
        Action::TakeOff(name, slot) => {
            match pets.iter_mut().find(|(_, p, _)| p.name == name) {
                Some((_, mut p, _)) => {
                    p.gear.set(slot, None);
                }
                None => warn!("scenario: no pet {name}"),
            }
            true
        }
        Action::PutPet(name, room, at) => {
            match (pets.iter().find(|(_, p, _)| p.name == name), rooms.by_id.get(&room)) {
                (Some((pet, ..)), Some(&room_entity)) => {
                    commands.entity(pet).insert((
                        ChildOf(room_entity),
                        room,
                        Transform::from_translation(at.extend(1.0)),
                        crate::rts::NavigationDestination(None),
                    ));
                    commands.entity(pet).remove::<crate::travel::Travel>();
                }
                _ => warn!("scenario: can't put {name} in {room:?}"),
            }
            true
        }
        Action::CursorToEquipSlot(slot) => {
            match world.equip_slots.iter().find(|(s, ..)| s.0 == slot) {
                Some((_, tf, _)) => set_cursor(tf.translation / windows.single().map_or(1.0, |w| w.1.scale_factor()), &mut windows, &mut input),
                None => warn!("scenario: no gear slot {slot:?}"),
            }
            true
        }
        Action::SelectSlot(i) => {
            world.inventory.selected = i;
            true
        }
        Action::CursorToShopSpot(i) => {
            match spots.iter().find(|(s, _)| s.index == i) {
                Some((_, tf)) => move_cursor(tf.translation().truncate(), &mut windows, &camera, &mut input),
                None => warn!("scenario: no shop spot {i}"),
            }
            true
        }
        Action::UnlockAll => {
            // Tower floors above the first are won, not bought.
            world.unlocked.0.extend(world.defs.defs.iter().filter(|d| !d.earned).map(|d| d.id));
            true
        }
        Action::CursorTo(room, local) => {
            match rooms.by_id.get(&room).and_then(|e| room_q.get(*e).ok()) {
                Some(r) => move_cursor(r.center + local, &mut windows, &camera, &mut input),
                None => warn!("scenario: no room {room:?}"),
            }
            true
        }
        Action::MouseDown | Action::MouseUp => {
            let state = if matches!(action, Action::MouseDown) {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            };
            if let Ok((window, _)) = windows.single() {
                let event = MouseButtonInput { button: MouseButton::Left, state, window };
                input.buttons.write(event);
                input.window.write(WindowEvent::MouseButtonInput(event));
            }
            true
        }
        Action::Save => {
            commands.trigger(SaveRequest);
            true
        }
        Action::Key(code) => {
            let window = windows.single().map(|(e, _)| e).unwrap_or(Entity::PLACEHOLDER);
            let state = if runner.wait == 0 { ButtonState::Pressed } else { ButtonState::Released };
            world.keys.write(KeyboardInput {
                key_code: code,
                logical_key: Key::Unidentified(bevy::input::keyboard::NativeKey::Unidentified),
                state,
                text: None,
                repeat: false,
                window,
            });
            runner.wait += 1;
            runner.wait > 1
        }
        Action::ShowTitle => {
            world.menu.show_title();
            true
        }
        Action::CursorToButton(label) => {
            match world.buttons.iter().find(|(l, ..)| l.0 == label) {
                Some((_, tf, _)) => set_cursor(tf.translation / windows.single().map_or(1.0, |w| w.1.scale_factor()), &mut windows, &mut input),
                None => warn!("scenario: no button {label}"),
            }
            true
        }
        Action::PixelPerfect(on) => {
            world.settings.pixel_perfect = on;
            true
        }
        Action::WholeZoom(on) => {
            world.settings.whole_zoom = on;
            true
        }
        Action::UiScale(scale) => {
            world.settings.ui_scale = scale;
            true
        }
        Action::Load => {
            commands.trigger(LoadRequest);
            true
        }
        Action::Exit => {
            exit.write(AppExit::Success);
            true
        }
    };
    if done {
        runner.index += 1;
        runner.wait = 0;
    }
}

/// Game state the scenario steps can change directly.
#[derive(bevy::ecs::system::SystemParam)]
struct ScenarioWorld<'w, 's> {
    equip_slots: Query<'w, 's, (&'static EquipSlot, &'static UiGlobalTransform, &'static ComputedNode)>,
    inventory: ResMut<'w, Inventory>,
    gold: ResMut<'w, Gold>,
    unlocked: ResMut<'w, UnlockedRooms>,
    defs: Res<'w, WorldDefs>,
    coin_art: Res<'w, crate::gold::CoinArt>,
    coin_rng: ResMut<'w, crate::gold::CoinRng>,
    tower: Option<Res<'w, crate::tower::Tower>>,
    plates: Query<'w, 's, &'static mut crate::behavior::Plate>,
    keys: MessageWriter<'w, KeyboardInput>,
    menu: ResMut<'w, crate::menu::Menu>,
    settings: ResMut<'w, crate::settings::Settings>,
    buttons: Query<'w, 's, (&'static crate::menu::MenuLabel, &'static UiGlobalTransform, &'static ComputedNode)>,
}

/// Where synthetic mouse input is written: the typed messages and the
/// `WindowEvent` stream, mirroring what bevy_winit sends for a real mouse.
#[derive(bevy::ecs::system::SystemParam)]
struct MouseWriters<'w> {
    moved: MessageWriter<'w, CursorMoved>,
    buttons: MessageWriter<'w, MouseButtonInput>,
    wheel: MessageWriter<'w, MouseWheel>,
    window: MessageWriter<'w, WindowEvent>,
}

/// Moves the mouse cursor to a world-space point, as a real mouse would: sets
/// the window's cursor position (read by gameplay, e.g. dragging) and sends the
/// cursor-moved messages (read by picking).
fn move_cursor(
    world: Vec2,
    windows: &mut Query<(Entity, &mut Window)>,
    camera: &Query<(&Camera, &GlobalTransform), With<crate::room::CameraController>>,
    input: &mut MouseWriters,
) {
    let Ok((camera, camera_tf)) = camera.single() else {
        return;
    };
    let Ok(position) = camera.world_to_viewport(camera_tf, world.extend(0.0)) else {
        warn!("scenario: {world} is off screen");
        return;
    };
    set_cursor(position, windows, input);
}

/// Moves the mouse cursor to a window position (logical px).
fn set_cursor(position: Vec2, windows: &mut Query<(Entity, &mut Window)>, input: &mut MouseWriters) {
    let Ok((window_entity, mut window)) = windows.single_mut() else {
        return;
    };
    window.set_cursor_position(Some(position));
    let event = CursorMoved { window: window_entity, position, delta: None };
    input.moved.write(event.clone());
    input.window.write(WindowEvent::CursorMoved(event));
}

fn capture(commands: &mut Commands, name: String) {
    fs::create_dir_all(SHOT_DIR).ok();
    let path = format!("{SHOT_DIR}/{name}.png");
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path.clone()));
    info!("screenshot {path}");
}
