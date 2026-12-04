use animation::{AnimationIndex, SpriteAnimation, SpriteAnimator, tick_animations};
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::WindowResolution;
use serde::{Deserialize, Serialize};

use crate::room::{
    CameraController, DoorLink, RoomArt, RoomDef, RoomId, RoomPlugin, Rooms, Wall, WorldDefs,
    spawn_rooms,
};
use crate::roomgen::{RoomShape, RoomStyle, WallPattern};
use crate::rts::{NavigationDestination, RtsController, RtsPlugin, Selectable};
use crate::automation::{Action, AutomationActive, ScenarioPlugin, ScreenshotPlugin};
use crate::behavior::{
    BeltFrames, EconomyPlugin, FoodPellets, PLATE_FOOD, PetActivity, Plate, Treadmill, pet_behavior,
    seek_food, seek_treadmill,
};
use crate::fish::{FRONT_Z, FishPlugin, fish_bundle};
use crate::gold::{GoldPlugin, READOUT_SIZE, gold_readout};
use crate::outline::OutlinePlugin;
use crate::save::SavePlugin;
use crate::unlock::{UnlockPlugin, UnlockedRooms};
use crate::inventory::{HOTBAR, InventoryPlugin, Item, Tool};
use crate::tools::ToolPlugin;
use crate::virtualpet::{PetLook, VirtualPet};

mod animation;
mod automation;
mod behavior;
mod equip;
mod fish;
mod gear;
mod gold;
mod layout;
mod outline;
mod room;
mod roomgen;
mod rts;
mod save;
mod stage;
mod inventory;
mod petcard;
mod shop;
mod talksim;
mod tools;
mod tower;
mod unlock;
mod virtualpet;

/// Stable room ids. Authored as constants so the numbers never shift — adding a
/// room here can't change an existing one, which keeps saved worlds valid.
const ROOM_HOME: RoomId = RoomId(0);
const ROOM_OUTSIDE: RoomId = RoomId(1);
pub(crate) const ROOM_GYM: RoomId = RoomId(2);
pub(crate) const ROOM_HALL: RoomId = RoomId(3);
const ROOM_NOOK: RoomId = RoomId(4);
const ROOM_DEN: RoomId = RoomId(5);
const ROOM_PARLOUR: RoomId = RoomId(6);
/// Where everything the player throws away ends up.
pub(crate) const ROOM_TRASH: RoomId = RoomId(7);
const ROOM_SHOP: RoomId = RoomId(8);

/// Where the home's fish tank stands (room-local, base of the tank). It used to
/// be painted into the background; save migration also uses this spot.
pub(crate) const FISH_TANK_POS: Vec2 = Vec2::new(-6.0, -40.5);
/// Where the gym's treadmill stands (the runner's spot). Save migration moves
/// treadmills from the home here.
pub(crate) const GYM_TREADMILL_POS: Vec2 = Vec2::new(20.0, -50.0);

fn main() {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins
            .set(ImagePlugin::default_nearest())
            .set(WindowPlugin {
                primary_window: Some(Window {
                    resolution: WindowResolution::new(640, 480).with_scale_factor_override(1.0),
                    title: String::from("Welcome to Virtual Pet!"),
                    ..default()
                }),
                ..default()
            }),
        MeshPickingPlugin,
        RtsPlugin,
        RoomPlugin,
        SavePlugin,
        ScreenshotPlugin,
        EconomyPlugin,
        GoldPlugin,
        OutlinePlugin,
        FishPlugin,
        UnlockPlugin,
        InventoryPlugin,
        ToolPlugin,
        shop::ShopPlugin,
        petcard::PetCardPlugin,
    ))
    .add_plugins((tower::TowerPlugin, equip::EquipPlugin))
    .insert_resource(ClearColor(Color::srgb(0.9, 0.9, 0.9)))
    .insert_resource(Cursor {
        carrying: None,
        max_weight: 5,
    })
    .add_systems(Startup, setup)
    .add_systems(Update, (handle_click, (carry_follow_cursor, carry_release).chain()))
    .add_systems(
        FixedUpdate,
        // seek_food sets destinations; movement consumes them; pet_behavior then
        // acts on where pets ended up (eating/running) and animate_walk reflects it.
        (seek_food, seek_treadmill, sprite_movement, pet_behavior, animate_walk, tick_animations)
            .chain()
            .after(tower::TowerSet),
    )
    .add_observer(testevent)
    .add_observer(carry_on_press);

    // `VP_SCENARIO=<name>` runs a scripted scenario (screenshots to /tmp/vp) then exits.
    if let Ok(name) = std::env::var("VP_SCENARIO") {
        app.add_plugins(ScenarioPlugin {
            actions: scenario(&name),
        });
    }

    app.run();
}

/// Scripted scenarios for visual verification, e.g. `VP_SCENARIO=rooms`.
fn scenario(name: &str) -> Vec<Action> {
    let floor = tower::floor_room;
    match name {
        // The West Hall and its tower; Pochi goes in, fights her way up a
        // floor, falls and wakes up at home. Then a look at a higher floor.
        // Every kind of enemy, on floor 22.
        "gear" => {
            use gear::{Gear, GearKind as K, GearSlot};
            let g = |kind, tier| Gear::new(kind, tier);
            vec![
                Action::WaitReady,
                Action::Wait(40),
                Action::UnlockAll,
                Action::GiveGold(500.0),
                // Buy the four rusty pieces: cap, dagger, slingshot, mail.
                Action::Focus(ROOM_SHOP),
                Action::Wait(40),
                Action::CursorToShopSpot(3),
                Action::Wait(4),
                Action::Shot("01_shop_dagger"),
                Action::Click,
                Action::CursorToShopSpot(2),
                Action::Wait(2),
                Action::Click,
                Action::CursorToShopSpot(4),
                Action::Wait(2),
                Action::Click,
                Action::CursorToShopSpot(5),
                Action::Wait(2),
                Action::Click,
                // Some finds from higher up the tower.
                Action::GiveItem(Item::Gear(g(K::Sword, 5))),
                Action::GiveItem(Item::Gear(g(K::Crown, 8))),
                Action::GiveItem(Item::Gear(g(K::Spear, 3))),
                Action::GiveItem(Item::Gear(g(K::Minigun, 7))),
                Action::GiveItem(Item::Gear(g(K::Chestplate, 9))),
                Action::GiveItem(Item::Gear(g(K::BrimHat, 4))),
                Action::GiveItem(Item::Gear(g(K::Rocket, 10))),
                Action::GiveItem(Item::Gear(g(K::Ribbon, 6))),
                Action::Focus(ROOM_HOME),
                Action::Wait(30),
                Action::CursorToGrip,
                Action::Wait(30),
                Action::CursorToSlot(10),
                Action::Wait(4),
                Action::Shot("02_bag_tooltip"),
                // Cap in hand, click Pochi: on it goes, and she's selected.
                Action::CursorToScreen(Vec2::new(320.0, 200.0)),
                Action::Wait(20),
                Action::SelectSlot(4),
                Action::CursorToPet("Pochi", Vec2::new(0.0, 20.0)),
                Action::Wait(2),
                Action::Click,
                Action::Wait(4),
                // Dagger dragged onto her.
                Action::CursorToSlot(3),
                Action::Wait(2),
                Action::MouseDown,
                Action::Wait(2),
                Action::CursorToScreen(Vec2::new(300.0, 300.0)),
                Action::Wait(2),
                Action::CursorToPet("Pochi", Vec2::new(0.0, 20.0)),
                Action::Wait(2),
                Action::MouseUp,
                Action::Wait(2),
                // Slingshot dragged onto her ranged slot in the panel.
                Action::CursorToSlot(5),
                Action::Wait(2),
                Action::MouseDown,
                Action::Wait(2),
                Action::CursorToScreen(Vec2::new(200.0, 300.0)),
                Action::Wait(2),
                Action::CursorToEquipSlot(GearSlot::Ranged),
                Action::Wait(2),
                Action::Shot("03_dragging_to_panel"),
                Action::MouseUp,
                Action::Wait(2),
                // Mail in hand, click her.
                Action::SelectSlot(6),
                Action::CursorToPet("Pochi", Vec2::new(0.0, 20.0)),
                Action::Wait(2),
                Action::Click,
                Action::Wait(4),
                Action::SelectSlot(0),
                Action::CursorToEquipSlot(GearSlot::Melee),
                Action::Wait(4),
                Action::Shot("04_panel"),
                // Hats on everyone.
                Action::Wear("Biscuit", g(K::Crown, 8)),
                Action::Wear("Tama", g(K::Sunglasses, 2)),
                Action::Wear("Mochi", g(K::Beanie, 5)),
                Action::CursorToScreen(Vec2::new(320.0, 120.0)),
                Action::Wait(10),
                Action::Shot("05_home_hats"),
                Action::Focus(ROOM_GYM),
                Action::Wait(30),
                Action::Shot("06_gym_sunglasses"),
                Action::Focus(ROOM_OUTSIDE),
                Action::Wait(30),
                Action::Shot("07_outside_beanie"),
                // Into the tower: weapons and armour come out.
                Action::PetLevel("Pochi", 4),
                Action::Focus(tower::ROOM_HALL2),
                Action::Wait(30),
                Action::CursorToDoor(tower::ROOM_HALL2, floor(1)),
                Action::Wait(2),
                Action::Click,
                Action::Wait(30),
                Action::Shot("08_tower_in"),
                Action::Wait(20),
                Action::Shot("09_tower_a"),
                Action::Wait(13),
                Action::Shot("10_tower_b"),
                Action::Wait(17),
                Action::Shot("11_tower_c"),
                Action::Wait(60),
                Action::Shot("12_tower_d"),
                Action::Save,
                Action::Wait(10),
                Action::Load,
                Action::Wait(60),
                Action::Shot("13_reloaded"),
                Action::Exit,
            ]
        }
        "gear2" => {
            use gear::{Gear, GearKind as K};
            let g = |kind, tier| Gear::new(kind, tier);
            let mut steps = vec![
                Action::WaitReady,
                Action::Wait(40),
                Action::UnlockAll,
                Action::Wear("Pochi", g(K::Hammer, 4)),
                Action::Wear("Pochi", g(K::Rocket, 6)),
                Action::Wear("Pochi", g(K::Chestplate, 7)),
                Action::Wear("Pochi", g(K::Baubles, 3)),
                Action::PetLevel("Pochi", 8),
                Action::Focus(ROOM_HOME),
                Action::Wait(30),
                Action::CursorToPet("Pochi", Vec2::new(0.0, 12.0)),
                Action::Wait(2),
                Action::Click,
                Action::Wait(4),
                Action::Focus(tower::ROOM_HALL2),
                Action::Wait(30),
                Action::CursorToDoor(tower::ROOM_HALL2, floor(1)),
                Action::Wait(2),
                Action::Click,
                Action::Wait(20),
            ];
            for name in ["gear2_a", "gear2_b", "gear2_c", "gear2_d", "gear2_e", "gear2_f", "gear2_g", "gear2_h"] {
                steps.extend([Action::Wait(23), Action::Shot(name)]);
            }
            steps.push(Action::Exit);
            steps
        }
        "gear3" => {
            use gear::{Gear, GearKind as K};
            let g = |kind, tier| Gear::new(kind, tier);
            let mut steps = vec![
                Action::WaitReady,
                Action::Wait(40),
                Action::UnlockAll,
                Action::Wear("Biscuit", g(K::Spear, 2)),
                Action::Wear("Biscuit", g(K::Bow, 5)),
                Action::Wear("Biscuit", g(K::Mail, 8)),
                Action::Wear("Biscuit", g(K::Glasses, 1)),
                Action::PetLevel("Biscuit", 8),
                Action::Focus(ROOM_HOME),
                Action::Wait(30),
                Action::CursorToPet("Biscuit", Vec2::new(0.0, 12.0)),
                Action::Wait(2),
                Action::Click,
                Action::Wait(4),
                Action::Focus(tower::ROOM_HALL2),
                Action::Wait(30),
                Action::CursorToDoor(tower::ROOM_HALL2, floor(1)),
                Action::Wait(2),
                Action::Click,
                Action::Wait(20),
            ];
            for name in ["gear3_a", "gear3_b", "gear3_c", "gear3_d", "gear3_e", "gear3_f"] {
                steps.extend([Action::Wait(23), Action::Shot(name)]);
            }
            steps.push(Action::Exit);
            steps
        }
        "tower22" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::UnlockAll,
            Action::OpenFloors(22),
            Action::Focus(floor(22)),
            Action::Wait(60),
            Action::Shot("12_floor22"),
            Action::Exit,
        ],
        "tower" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::UnlockAll,
            Action::Focus(tower::ROOM_HALL2),
            Action::Wait(60),
            Action::Shot("01_west_hall"),
            Action::Overview(true),
            Action::Wait(60),
            Action::Shot("02_overview"),
            Action::Overview(false),
            Action::Focus(floor(1)),
            Action::Wait(40),
            Action::Shot("03_floor1_waiting"),
            Action::Focus(ROOM_HOME),
            Action::Wait(30),
            Action::CursorToPet("Pochi", Vec2::new(0.0, 20.0)),
            Action::Wait(2),
            Action::Click,
            Action::Wait(4),
            Action::PetLevel("Pochi", 2),
            Action::Focus(tower::ROOM_HALL2),
            Action::Wait(40),
            Action::CursorToDoor(tower::ROOM_HALL2, floor(1)),
            Action::Wait(4),
            Action::Shot("04_send_in_tooltip"),
            Action::Click,
            Action::Wait(40),
            Action::Shot("05_floor1_entered"),
            Action::Wait(150),
            Action::Shot("06_fighting"),
            Action::Wait(500),
            Action::Shot("07_later"),
            Action::Focus(tower::ROOM_HALL2),
            Action::Wait(40),
            Action::CursorToDoor(tower::ROOM_HALL2, floor(1)),
            Action::Wait(4),
            Action::Shot("08_entrance_locked"),
            Action::Click,
            Action::Wait(40),
            Action::Shot("09_watching"),
            Action::PetHealth("Pochi", 0.0),
            Action::Wait(12),
            Action::Shot("10_fell"),
            Action::Wait(200),
            Action::Focus(ROOM_HOME),
            Action::Wait(10),
            Action::Shot("11_home_again"),
            // Higher up: the floors open to 14 and Pochi goes in again,
            // levelled, to climb there.
            Action::OpenFloors(14),
            Action::Focus(ROOM_HOME),
            Action::Wait(20),
            Action::CursorToPet("Pochi", Vec2::new(0.0, 20.0)),
            Action::Wait(2),
            Action::Click,
            Action::Wait(4),
            Action::PetLevel("Pochi", 30),
            Action::Focus(tower::ROOM_HALL2),
            Action::Wait(30),
            Action::CursorToDoor(tower::ROOM_HALL2, floor(1)),
            Action::Wait(2),
            Action::Click,
            Action::Wait(60),
            Action::Shot("13_climbing"),
            Action::Wait(300),
            Action::Shot("14_floor14_fight"),
            Action::Save,
            Action::Wait(4),
            Action::Load,
            Action::Wait(60),
            Action::Shot("15_reloaded"),
            Action::Exit,
        ],
        // The house: start room, the overview, then up into the hallway
        // (unlocked with gifted gold), saved and reloaded.
        "rooms" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::Shot("01_home"),
            Action::Overview(true),
            Action::Wait(60),
            Action::Shot("02_overview"),
            Action::Overview(false),
            Action::Wait(40),
            Action::GiveGold(1000.0),
            Action::CursorToDoor(ROOM_HOME, ROOM_HALL),
            Action::Click,
            Action::Wait(50),
            Action::Shot("03_hall"),
            Action::CursorToDoor(ROOM_HALL, ROOM_DEN),
            Action::Click,
            Action::Wait(50),
            Action::Shot("04_den"),
            Action::Focus(ROOM_GYM),
            Action::Wait(40),
            Action::Shot("05_gym"),
            Action::Save,
            Action::Wait(10),
            Action::Load,
            Action::Wait(60),
            Action::Shot("06_loaded"),
            Action::Overview(true),
            Action::Wait(60),
            Action::Shot("07_loaded_overview"),
            Action::Wait(5),
            Action::Exit,
        ],
        // Locked doors: the tooltip over the hallway door, a refused click,
        // then buying it.
        "unlock" => vec![
            Action::WaitReady,
            Action::Wait(30),
            Action::CursorToDoor(ROOM_HOME, ROOM_HALL),
            Action::Wait(4),
            Action::Shot("70_locked_tooltip"),
            Action::Click,
            Action::Wait(3),
            Action::Shot("71_denied"),
            Action::Wait(30),
            Action::GiveGold(64.0),
            Action::Wait(3),
            Action::Shot("72_affordable"),
            Action::Click,
            Action::Wait(4),
            Action::Shot("73_unlocking"),
            Action::Wait(50),
            Action::Shot("74_in_hall"),
            Action::CursorToDoor(ROOM_HALL, ROOM_DEN),
            Action::Wait(4),
            Action::Shot("75_den_tooltip"),
            Action::CursorTo(ROOM_HOME, Vec2::new(60.0, 70.0)),
            Action::Wait(4),
            Action::Shot("76_dimmed_home_hover"),
            Action::Wait(5),
            Action::Exit,
        ],
        // The tool menu: put down a plate with the food tool, throw it and
        // Biscuit away with the trash tool, then throw the plate away again
        // from the Trash room, for good.
        "tools" => vec![
            Action::WaitReady,
            // Long enough for the inventory to be laid out.
            Action::Wait(60),
            Action::CursorToSlot(1),
            Action::Wait(2),
            Action::Click,
            Action::CursorTo(ROOM_HOME, Vec2::new(-10.0, -80.0)),
            Action::Wait(4),
            Action::Shot("80_food_tool"),
            Action::Click,
            Action::Wait(10),
            Action::Shot("81_plate_placed"),
            Action::CursorToSlot(2),
            Action::Wait(2),
            Action::Click,
            Action::CursorTo(ROOM_HOME, Vec2::new(-10.0, -78.0)),
            Action::Wait(2),
            Action::Click,
            Action::Wait(2),
            Action::CursorToPet("Biscuit", Vec2::new(0.0, 12.0)),
            Action::Wait(2),
            Action::Click,
            Action::Wait(8),
            Action::Shot("82_trashed"),
            Action::Focus(ROOM_TRASH),
            Action::Wait(40),
            Action::Shot("83_trash_room"),
            Action::CursorToItemIn(ROOM_TRASH, CarriableKind::Plate, Vec2::new(0.0, 2.0)),
            Action::Wait(2),
            Action::Click,
            Action::Wait(8),
            Action::Shot("84_gone_for_good"),
            Action::SelectSlot(0),
            Action::Save,
            Action::Wait(10),
            Action::Load,
            Action::Wait(60),
            Action::Shot("85_trash_loaded"),
            Action::Wait(5),
            Action::Exit,
        ],
        // The inventory: the grip under the hotbar lifts it to show the bag;
        // food is dragged into the bag, the trash swapped with the hand, a
        // click takes a bag slot in hand, and the panel drops again once the
        // cursor leaves it.
        "inventory" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::CursorToSlot(1),
            Action::Wait(10),
            Action::Shot("a0_hotbar"),
            Action::CursorToGrip,
            Action::Wait(40),
            Action::Shot("a1_lifted"),
            Action::CursorToSlot(1),
            Action::Wait(2),
            Action::MouseDown,
            Action::Wait(2),
            Action::CursorToSlot(HOTBAR + 4),
            Action::Wait(3),
            Action::Shot("a2_dragging"),
            Action::MouseUp,
            Action::Wait(3),
            Action::CursorToSlot(2),
            Action::Wait(2),
            Action::MouseDown,
            Action::Wait(2),
            Action::CursorToSlot(0),
            Action::Wait(3),
            Action::MouseUp,
            Action::Wait(3),
            Action::Shot("a3_rearranged"),
            Action::CursorToSlot(HOTBAR + 4),
            Action::Wait(2),
            Action::Click,
            Action::Wait(2),
            Action::CursorTo(ROOM_HOME, Vec2::new(40.0, 40.0)),
            Action::Wait(40),
            Action::Shot("a4_closed_food_in_hand"),
            Action::Wait(5),
            Action::Exit,
        ],
        // The shop: open its door for 1 gold, buy food and a treadmill, get
        // refused another treadmill, put the bought one down; the inventory
        // survives a save and load.
        "shop" => vec![
            Action::WaitReady,
            Action::Wait(20),
            Action::GiveGold(120.0),
            Action::CursorToDoor(ROOM_HOME, ROOM_SHOP),
            Action::Wait(3),
            Action::Shot("b0_shop_door"),
            Action::Click,
            Action::Wait(50),
            Action::CursorToShopSpot(0),
            Action::Wait(4),
            Action::Shot("b1_shop_food_tip"),
            Action::Click,
            Action::Wait(4),
            Action::CursorToShopSpot(1),
            Action::Wait(2),
            Action::Click,
            Action::Wait(4),
            Action::Shot("b2_bought"),
            Action::Click,
            Action::Wait(3),
            Action::Shot("b3_refused"),
            Action::SelectSlot(3),
            Action::CursorTo(ROOM_SHOP, Vec2::new(30.0, -50.0)),
            Action::Wait(4),
            Action::Shot("b4_treadmill_in_hand"),
            Action::Click,
            Action::Wait(10),
            Action::Shot("b5_treadmill_placed"),
            Action::Save,
            Action::Wait(10),
            Action::Load,
            Action::Wait(60),
            Action::CursorToSlot(0),
            Action::Wait(40),
            Action::Shot("b6_loaded"),
            Action::CursorToScreen(Vec2::new(320.0, 200.0)),
            Action::Overview(true),
            Action::Wait(60),
            Action::Shot("b7_overview"),
            Action::Wait(5),
            Action::Exit,
        ],
        // Stat cards on a hovered and a selected pet, every pet's look, and
        // the camera stopping at the edge of the open rooms.
        "pets" => vec![
            Action::WaitReady,
            Action::Wait(30),
            Action::CursorToPet("Biscuit", Vec2::new(0.0, 10.0)),
            Action::Wait(4),
            Action::Shot("90_hover_card"),
            Action::Click,
            Action::CursorToPet("Pochi", Vec2::new(0.0, 12.0)),
            Action::Wait(4),
            Action::Shot("91_selected_and_hovered"),
            // Edge-pan right for a while: the view stops past the start room.
            Action::CursorToScreen(Vec2::new(1022.0, 384.0)),
            Action::Wait(150),
            Action::Shot("92_pan_limit"),
            Action::CursorToScreen(Vec2::new(500.0, 384.0)),
            Action::Overview(true),
            Action::Wait(60),
            Action::Shot("93_overview_unlocked"),
            Action::UnlockAll,
            Action::Wait(60),
            Action::Shot("94_overview_all"),
            Action::Overview(false),
            Action::Focus(ROOM_OUTSIDE),
            Action::Wait(40),
            Action::CursorToPet("Mochi", Vec2::new(0.0, 12.0)),
            Action::Wait(4),
            Action::Shot("95_mochi"),
            Action::Focus(ROOM_GYM),
            Action::Wait(40),
            Action::CursorToPet("Tama", Vec2::new(0.0, 12.0)),
            Action::Wait(4),
            Action::Shot("96_tama"),
            Action::Wait(5),
            Action::Exit,
        ],
        // Start scene: a hungry pet walks to the plate and eats.
        "economy" => vec![
            Action::WaitReady,
            Action::Wait(90),
            Action::Shot("10_economy"),
            Action::Wait(15),
            Action::Exit,
        ],
        // Go through the door to the gym, then click the dimmed start room to
        // go back.
        "focus" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::CursorToDoor(ROOM_HOME, ROOM_GYM),
            Action::Click,
            Action::Wait(40),
            Action::Shot("30_gym_focused"),
            // The start room's left edge, showing at the right of the screen.
            Action::CursorTo(ROOM_HOME, Vec2::new(-120.0, 0.0)),
            Action::Click,
            Action::Wait(40),
            Action::Shot("31_home_refocused"),
            Action::Wait(5),
            Action::Exit,
        ],
        // Tama runs in the gym and the treadmill flings coins off the back of
        // the belt; the cursor then sweeps over them and they fly into the HUD,
        // and the wall readout counts them.
        "gold" => vec![
            Action::WaitReady,
            Action::Focus(ROOM_GYM),
            // Park the cursor on the wall, out of magnet range of the coins.
            Action::CursorTo(ROOM_GYM, Vec2::new(-90.0, 60.0)),
            Action::Wait(300),
            Action::Shot("40_coins"),
            Action::CursorTo(ROOM_GYM, Vec2::new(-20.0, -52.0)),
            Action::Wait(4),
            Action::Shot("41_collecting"),
            Action::Wait(6),
            Action::Shot("42_flying"),
            Action::CursorTo(ROOM_GYM, Vec2::new(-45.0, -60.0)),
            Action::Wait(4),
            Action::Shot("43_more"),
            Action::CursorTo(ROOM_GYM, Vec2::new(-80.0, -65.0)),
            Action::Wait(60),
            Action::Shot("44_banked"),
            Action::Wait(5),
            Action::Exit,
        ],
        // The fish swimming around its tank, a few seconds apart.
        "fish" => vec![
            Action::WaitReady,
            Action::Wait(30),
            Action::Shot("60_fish"),
            Action::Wait(45),
            Action::Shot("61_fish"),
            Action::Wait(45),
            Action::Shot("62_fish"),
            Action::Wait(45),
            Action::Shot("63_fish"),
            Action::Wait(5),
            Action::Exit,
        ],
        // Outlines: select Tama in the gym, then in the start room hover the
        // fish tank and hold the plate.
        "outline" => vec![
            Action::WaitReady,
            Action::Focus(ROOM_GYM),
            Action::Wait(40),
            Action::CursorTo(ROOM_GYM, GYM_TREADMILL_POS + Vec2::new(0.0, 25.0)),
            Action::Click,
            Action::Wait(4),
            Action::Shot("50_selected"),
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            Action::CursorToItem(CarriableKind::FishTank, Vec2::new(10.0, 32.0)),
            Action::Wait(4),
            Action::Shot("51_hover"),
            Action::CursorToItem(CarriableKind::Plate, Vec2::new(-6.0, 0.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(-70.0, -60.0)),
            Action::Wait(4),
            Action::Shot("52_holding_plate"),
            Action::MouseUp,
            Action::Wait(5),
            Action::Exit,
        ],
        // Drag-and-drop: pull the treadmill out from under Tama (she stops
        // running), hold the fish tank over the wall (tinted; released there it
        // snaps back), then set the tank down on the floor.
        "drag" => vec![
            Action::WaitReady,
            Action::Focus(ROOM_GYM),
            Action::Wait(40),
            Action::Shot("20_before_drag"),
            Action::CursorToItem(CarriableKind::Treadmill, Vec2::new(-10.0, -5.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_GYM, Vec2::new(-60.0, -55.0)),
            Action::Wait(3),
            Action::Shot("21_dragging_treadmill"),
            Action::MouseUp,
            Action::Wait(10),
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            // Grab the tank by its glass, above Pochi's head.
            Action::CursorToItem(CarriableKind::FishTank, Vec2::new(10.0, 32.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(60.0, 40.0)),
            Action::Wait(3),
            Action::Shot("22_tank_over_wall"),
            Action::MouseUp,
            Action::Wait(10),
            Action::Shot("23_tank_snapped_back"),
            Action::CursorToItem(CarriableKind::FishTank, Vec2::new(10.0, 32.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(75.0, -45.0)),
            Action::Wait(3),
            Action::MouseUp,
            Action::Wait(10),
            Action::Shot("24_tank_moved"),
            Action::Wait(5),
            Action::Exit,
        ],
        _ => vec![
            Action::WaitReady,
            Action::Wait(20),
            Action::Shot("scene"),
            Action::Wait(10),
            Action::Exit,
        ],
    }
}

#[derive(Clone, Debug, Resource)]
pub struct Cursor {
    pub carrying: Option<Entity>,
    pub max_weight: usize,
}

/// On the item currently being dragged by the cursor (see [`carry_on_press`]).
#[derive(Clone, Debug, Component)]
pub struct CarriedByCursor {
    /// The item's resting `z`, restored when it is set down.
    pub ground_z: f32,
    /// Room-local spot it was lifted from. Releasing it somewhere it can't stand
    /// (a wall, outside the room) puts it back here.
    pub origin: Vec2,
    /// Item position minus cursor position at pickup (room-local), so the item
    /// keeps its grip point instead of jumping its anchor onto the cursor.
    pub grab_offset: Vec2,
    /// Sprite colour before pickup. The item is tinted while hovering over a spot
    /// it can't be dropped on; this restores it.
    pub color: Color,
}

#[derive(Clone, Debug, Component)]
pub struct Carriable {
    pub weight: usize,
}

/// Identifies a saved object so it can be respawned from a save (see
/// [`spawn_item`]). Every kind can be dragged around by the player.
#[derive(Clone, Copy, Debug, PartialEq, Component, Serialize, Deserialize)]
pub enum CarriableKind {
    Plate,
    Treadmill,
    FishTank,
}

/// A pet's sprite colour (white for the plain art). Saves store it, so a pet
/// can be given a tint that sticks.
#[derive(Clone, Copy, Debug, Component)]
pub struct BaseTint(pub Color);

#[derive(Clone, Debug, Component)]
struct Hitbox {
    pub size: Vec2,
}
impl Hitbox {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            size: Vec2::new(x, y),
        }
    }
}

/// The painted home's doors (room-local centres of the door sprites, in
/// `room1.png`): the slanted one in its left wall, and one in its back wall
/// whose foot is on the line where the back wall meets the floor. Half-pixel
/// centres keep the art on the room's pixel grid (odd-sized sprites in
/// even-sized rooms and vice versa).
const HOME_LEFT_DOOR: Vec2 = Vec2::new(-102.5, -29.0);
const HOME_BACK_DOOR: Vec2 = Vec2::new(-53.5, -8.0);
/// The mirror image of the left door, in the right wall.
const HOME_RIGHT_DOOR: Vec2 = Vec2::new(-HOME_LEFT_DOOR.x, HOME_LEFT_DOOR.y);
/// The outside's door, in its left wall.
const OUTSIDE_LEFT_DOOR: Vec2 = Vec2::new(-91.0, -33.5);

/// The generated rooms' shapes.
fn gym_shape() -> RoomShape {
    let wall = [228, 236, 240];
    RoomShape::new(
        140,
        100,
        44,
        RoomStyle {
            wall,
            floor: [190, 204, 198],
            line: [160, 170, 176],
            pattern: WallPattern::Stripes(6),
            wainscot: true,
        },
    )
}
fn hall_shape() -> RoomShape {
    RoomShape::new(480, 90, 30, RoomStyle::from_seed(3))
}
fn nook_shape() -> RoomShape {
    RoomShape::new(70, 80, 28, RoomStyle::from_seed(4))
}
fn den_shape() -> RoomShape {
    RoomShape::new(100, 92, 34, RoomStyle::from_seed(5))
}
fn parlour_shape() -> RoomShape {
    RoomShape::new(150, 104, 40, RoomStyle::from_seed(6))
}
pub(crate) fn trash_shape() -> RoomShape {
    RoomShape::new(
        130,
        84,
        36,
        RoomStyle {
            wall: [208, 206, 198],
            floor: [164, 160, 150],
            line: [140, 138, 130],
            pattern: WallPattern::Dots(6),
            wainscot: true,
        },
    )
}

/// Authored rooms: what the player is told about them, their art, and the
/// entities each contains. The first is where a new game starts and anchors the
/// layout.
fn world_rooms() -> Vec<RoomDef> {
    let generated = |id, name, description, price, shape| RoomDef {
        id,
        name,
        description,
        price,
        starts_unlocked: false,
        unlocked_with: None,
        earned: false,
        art: RoomArt::Generated(shape),
        populate: None,
        decorate: None,
    };
    vec![
        RoomDef {
            id: ROOM_HOME,
            name: "Start",
            description: "Home sweet home, with the fish tank.",
            price: 0,
            starts_unlocked: true,
            unlocked_with: None,
            earned: false,
            art: RoomArt::Painted { background: "bg/room1.png", collision: "bg/room1_collision.png" },
            populate: Some(populate_home),
            decorate: None,
        },
        RoomDef {
            starts_unlocked: true,
            populate: Some(populate_gym),
            decorate: Some(decorate_gym),
            ..generated(ROOM_GYM, "Gym", "Pets run on the treadmill here and earn gold.", 0, gym_shape())
        },
        generated(ROOM_HALL, "Hallway", "A long hall with doors to three more rooms.", 50, hall_shape()),
        generated(ROOM_NOOK, "Nook", "A snug little room. Empty for now.", 100, nook_shape()),
        generated(ROOM_DEN, "Den", "A comfy, middling room. Empty for now.", 200, den_shape()),
        generated(ROOM_PARLOUR, "Parlour", "A big, airy room. Empty for now.", 350, parlour_shape()),
        RoomDef {
            starts_unlocked: true,
            ..generated(ROOM_TRASH, "Trash", "Everything you throw away ends up here.", 0, trash_shape())
        },
        RoomDef {
            decorate: Some(shop::decorate_shop),
            ..generated(ROOM_SHOP, "Shop", "Food and treadmills, for gold.", 1, shop::shop_shape())
        },
        RoomDef {
            id: ROOM_OUTSIDE,
            name: "Outside",
            description: "Fresh air, sunshine and Mochi.",
            price: 500,
            starts_unlocked: false,
            unlocked_with: None,
            earned: false,
            art: RoomArt::Painted { background: "bg/outside.png", collision: "bg/outside_collision.png" },
            populate: Some(populate_outside),
            decorate: None,
        },
    ]
    .into_iter()
    .chain(tower::tower_rooms())
    .collect()
}

/// Authored door links. The layout puts each pair of linked rooms side by
/// side the way their doors face: the gym to the left of the start room, the
/// shop to its right, the hallway above it with three rooms along its top,
/// the outside past the hallway's right end, and the West Hall past its left
/// end, with the tower's floors stacked over it and the trash beyond.
fn world_links() -> Vec<DoorLink> {
    let (gym, hall, hall2) = (gym_shape(), hall_shape(), tower::hall2_shape());
    let link = |a, a_anchor, a_wall, b, b_anchor, b_wall| DoorLink { a, a_anchor, a_wall, b, b_anchor, b_wall };
    let mut links = vec![
        link(ROOM_HOME, HOME_LEFT_DOOR, Wall::Left, ROOM_GYM, gym.right_door(), Wall::Right),
        link(ROOM_HOME, HOME_RIGHT_DOOR, Wall::Right, ROOM_SHOP, shop::shop_shape().left_door(), Wall::Left),
        // The start room sits under the hallway's right half, beside the gym.
        link(ROOM_HOME, HOME_BACK_DOOR, Wall::Back, ROOM_HALL, hall.front_door(60.0), Wall::Front),
        link(ROOM_HALL, hall.right_door(), Wall::Right, ROOM_OUTSIDE, OUTSIDE_LEFT_DOOR, Wall::Left),
        // The West Hall, with the tower, between the hallway and the trash.
        link(ROOM_HALL, hall.left_door(), Wall::Left, tower::ROOM_HALL2, hall2.right_door(), Wall::Right),
        link(tower::ROOM_HALL2, hall2.left_door(), Wall::Left, ROOM_TRASH, trash_shape().right_door(), Wall::Right),
    ];
    links.extend(tower::tower_links());
    // The three rooms upstairs stand side by side along the hallway, each
    // over its door.
    let upstairs = [(ROOM_NOOK, nook_shape()), (ROOM_DEN, den_shape()), (ROOM_PARLOUR, parlour_shape())];
    let gap = 24.0;
    let total: f32 = upstairs.iter().map(|(_, s)| s.size().x as f32).sum::<f32>() + gap * 2.0;
    let mut x = -total / 2.0;
    for (id, shape) in upstairs {
        let w = shape.size().x as f32;
        links.push(link(ROOM_HALL, hall.back_door(x + w / 2.0), Wall::Back, id, shape.front_door(0.0), Wall::Front));
        x += w + gap;
    }
    links
}

/// The starting pets, in the order they take their looks ([`PetLook::nth`]).
pub(crate) const PET_NAMES: [&str; 4] = ["Pochi", "Tama", "Mochi", "Biscuit"];

pub(crate) fn starting_pet(n: usize) -> VirtualPet {
    VirtualPet::new(PET_NAMES[n], PetLook::nth(n))
}

/// Where Biscuit the dog starts, in the start room.
pub(crate) const DOG_POS: Vec2 = Vec2::new(-75.0, -62.0);

fn populate_home(commands: &mut Commands, asset_server: &AssetServer, room: Entity, id: RoomId) {
    // Pochi starts hungry, so she heads straight for the plate and eats.
    let mut pochi = starting_pet(0);
    pochi.energy = 20.0;
    spawn_character(commands, room, asset_server, id, pochi, Vec2::new(-30.0, -55.0), Color::WHITE);
    spawn_character(commands, room, asset_server, id, starting_pet(3), DOG_POS, Color::WHITE);
    spawn_item(commands, room, asset_server, id, CarriableKind::Plate, Vec2::new(30.0, -65.0), PLATE_FOOD);
    spawn_item(commands, room, asset_server, id, CarriableKind::FishTank, FISH_TANK_POS, 0.0);
}

/// Where the gym's plate stands, for runners to refuel.
const GYM_PLATE_POS: Vec2 = Vec2::new(-55.0, -62.0);

fn populate_gym(commands: &mut Commands, asset_server: &AssetServer, room: Entity, id: RoomId) {
    // Tama stands on the treadmill, running for gold.
    spawn_item(commands, room, asset_server, id, CarriableKind::Treadmill, GYM_TREADMILL_POS, 0.0);
    spawn_item(commands, room, asset_server, id, CarriableKind::Plate, GYM_PLATE_POS, PLATE_FOOD);
    spawn_character(commands, room, asset_server, id, starting_pet(1), GYM_TREADMILL_POS, Color::WHITE);
}

/// The gym's gold readout, high on the middle of its back wall.
fn decorate_gym(commands: &mut Commands, _: &AssetServer, room: Entity, _: RoomId) {
    let shape = gym_shape();
    let left = (shape.size().x - READOUT_SIZE.x) as i32 / 2;
    let pos = shape.sprite_center(left, 22, READOUT_SIZE);
    commands.spawn((gold_readout(pos), ChildOf(room)));
}

fn populate_outside(commands: &mut Commands, asset_server: &AssetServer, room: Entity, id: RoomId) {
    spawn_character(commands, room, asset_server, id, starting_pet(2), Vec2::new(0.0, -40.0), Color::WHITE);
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    automation: Option<Res<AutomationActive>>,
) {
    let auto = automation.is_some();

    commands.spawn((
        Camera2d,
        CameraController::new(0.5),
        Transform::from_scale(Vec3::new(0.5, 0.5, 1.0)),
    ));

    let defs = world_rooms();
    let links = world_links();
    let mut rooms = spawn_rooms(&mut commands, &asset_server, &mut images, &defs, &links);
    commands.insert_resource(UnlockedRooms::starting(&defs));

    // A readable save takes over the world; otherwise start a fresh game by
    // populating each room with its authored entities. Scenario runs always
    // start fresh (ignoring any save on disk) so they are deterministic.
    let loaded = if auto {
        None
    } else if save::save_exists() {
        save::read_save()
    } else {
        None
    };
    if let Some(data) = loaded {
        rooms.current = RoomId(data.current);
        commands.insert_resource(save::PendingLoad(data));
    } else {
        for def in &defs {
            if let (Some(populate), Some(&room)) = (def.populate, rooms.by_id.get(&def.id)) {
                populate(&mut commands, &asset_server, room, def.id);
            }
        }
    }

    commands.insert_resource(rooms);
    commands.insert_resource(WorldDefs { defs, links });

    // The welcome textbox covers the play area; hide it during scenario captures.
    if !auto {
        commands.spawn(textbox(&asset_server));
    }
}

/// Spawns a selectable character as a child of `room`, positioned in room-local
/// space, with idle/walking animations. Used both for a new game and to restore
/// a saved pet (hence the [`VirtualPet`] and `tint` are passed in).
pub(crate) fn spawn_character(
    commands: &mut Commands,
    room: Entity,
    asset_server: &AssetServer,
    room_id: RoomId,
    pet: VirtualPet,
    local_pos: Vec2,
    tint: Color,
) {
    let frame = |name: &str| asset_server.load(format!("obj/{}_{name}.png", pet.look.sprite_prefix()));
    let (idle, walk) = (vec![frame("idle1"), frame("idle2")], vec![frame("walk1"), frame("walk2")]);
    commands.spawn((
        Sprite {
            color: tint,
            ..default()
        },
        BaseTint(tint),
        PetActivity::default(),
        Anchor(Vec2::new(0.0, -0.5)),
        Transform::from_xyz(local_pos.x, local_pos.y, 1.0),
        NavigationDestination(None),
        Selectable,
        // Sprites are not pickable unless they carry `Pickable`; without this the
        // click/hover observers never fire.
        Pickable::default(),
        // Hover shows the pet's stat card.
        bevy::picking::hover::Hovered::default(),
        SpriteAnimator::new(vec![
            SpriteAnimation::new(0.5, idle),
            SpriteAnimation::new(0.3, walk),
        ]),
        pet,
        room_id,
        ChildOf(room),
    ));
}

/// Belt animation frames in `obj/treadmill_<n>.png`.
const TREADMILL_FRAMES: usize = 3;
/// Where the runner stands in the 64x52 treadmill art: the centre of pixel
/// column 31, on the bottom edge of belt row 39 (12px up from the bottom).
const TREADMILL_ANCHOR: Vec2 = Vec2::new(31.5 / 64.0 - 0.5, 12.0 / 52.0 - 0.5);

/// Spawns a carriable item as a child of `room` at a room-local position.
/// `food` only matters for a plate.
pub(crate) fn spawn_item(
    commands: &mut Commands,
    room: Entity,
    asset_server: &AssetServer,
    room_id: RoomId,
    kind: CarriableKind,
    local_pos: Vec2,
    food: f32,
) {
    match kind {
        CarriableKind::Plate => {
            commands.spawn((
                Sprite {
                    image: asset_server.load("obj/plate.png"),
                    ..default()
                },
                Transform::from_xyz(local_pos.x, local_pos.y, 0.5),
                Carriable { weight: 1 },
                // Carriables must be `Pickable` to receive the click that lifts them.
                Pickable::default(),
                Hitbox::new(10.0, 10.0),
                CarriableKind::Plate,
                Plate { food },
                room_id,
                ChildOf(room),
                children![(
                    Sprite {
                        image: asset_server.load("obj/food_pellets.png"),
                        ..default()
                    },
                    Transform::from_xyz(0.0, 0.0, 0.5),
                    // Marked so it can be hidden once the plate is eaten empty.
                    FoodPellets,
                )],
            ));
        }
        CarriableKind::Treadmill => {
            // Pets standing on it run for gold (see `behavior::pet_behavior`).
            // Its position is the runner's spot on the belt. The near handrail
            // is repeated on a child layer above the pets, so a runner is drawn
            // between the two rails.
            let frames: Vec<Handle<Image>> = (0..TREADMILL_FRAMES)
                .map(|i| asset_server.load(format!("obj/treadmill_{i}.png")))
                .collect();
            commands.spawn((
                Sprite::from_image(frames[0].clone()),
                Anchor(TREADMILL_ANCHOR),
                Transform::from_xyz(local_pos.x, local_pos.y, 0.4),
                Carriable { weight: 3 },
                Pickable::default(),
                Treadmill::default(),
                BeltFrames::new(frames),
                CarriableKind::Treadmill,
                room_id,
                ChildOf(room),
                children![(
                    Sprite::from_image(asset_server.load("obj/treadmill_front.png")),
                    Anchor(TREADMILL_ANCHOR),
                    // 0.4 + 0.7 puts the rail just above pets (z 1.0).
                    Transform::from_xyz(0.0, 0.0, 0.7),
                )],
            ));
        }
        CarriableKind::FishTank => {
            // Anchored at its base, so its position is where it stands on the
            // floor — that's the point checked when it is set down. A fish
            // swims inside, behind the plants and rock of the front layer.
            commands.spawn((
                Sprite::from_image(asset_server.load("obj/fish_tank.png")),
                Anchor::BOTTOM_CENTER,
                Transform::from_xyz(local_pos.x, local_pos.y, 0.45),
                Carriable { weight: 4 },
                Pickable::default(),
                CarriableKind::FishTank,
                room_id,
                ChildOf(room),
                children![
                    fish_bundle(asset_server, local_pos),
                    (
                        Sprite::from_image(asset_server.load("obj/fish_tank_front.png")),
                        Anchor::BOTTOM_CENTER,
                        Transform::from_xyz(0.0, 0.0, FRONT_Z),
                    ),
                ],
            ));
        }
    }
}

/// Returns whether `pos` (room-local) lies on a walkable (opaque) pixel of the
/// collision map. The map is centered on the room origin like the background;
/// local `+y` is up while image `+y` is down. Points outside the map are not
/// walkable.
pub(crate) fn is_walkable(pos: Vec2, collision: &Image) -> bool {
    let w = collision.width() as f32;
    let h = collision.height() as f32;
    let px = pos.x + w / 2.0;
    let py = h / 2.0 - pos.y;
    if px < 0.0 || py < 0.0 || px >= w || py >= h {
        return false;
    }
    match collision.get_color_at(px as u32, py as u32) {
        Ok(color) => color.alpha() > 0.1,
        Err(_) => false,
    }
}

fn sprite_movement(
    time: Res<Time>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    mut movers: Query<(&mut Transform, &mut NavigationDestination, &RoomId)>,
) {
    for (mut transform, mut target, room_id) in &mut movers {
        let Some(dest) = target.0 else {
            continue;
        };
        let current = transform.translation.truncate();
        if current.distance_squared(dest) < 1.0 {
            target.0 = None;
            continue;
        }
        let next = current.move_towards(dest, 75. * time.delta_secs());
        // Movement happens in the room's local space; the room's collision map is
        // centered on that origin too. Stay on walkable pixels: try the full
        // step, then slide along a single axis, and stop only if both are
        // blocked. While the map is still loading, movement is free.
        let map = rooms
            .by_id
            .get(room_id)
            .and_then(|e| room_q.get(*e).ok())
            .and_then(|r| images.get(&r.collision));
        let resolved = match map {
            None => Some(next),
            Some(map) if is_walkable(next, map) => Some(next),
            Some(map) if is_walkable(Vec2::new(next.x, current.y), map) => {
                Some(Vec2::new(next.x, current.y))
            }
            Some(map) if is_walkable(Vec2::new(current.x, next.y), map) => {
                Some(Vec2::new(current.x, next.y))
            }
            Some(_) => None,
        };
        match resolved {
            Some(pos) => {
                transform.translation.x = pos.x;
                transform.translation.y = pos.y;
            }
            None => target.0 = None,
        }
    }
}

fn animate_walk(
    mut sprite_position: Query<(
        &Transform,
        &NavigationDestination,
        &PetActivity,
        &mut SpriteAnimator,
    )>,
) {
    for (transform, target, activity, mut animator) in &mut sprite_position {
        // Travelling plays the walk cycle toward the destination; running on a
        // treadmill plays it in place, facing the console.
        if let Some(dest) = target.0 {
            let dir = (dest - transform.translation.truncate()).normalize_or_zero();
            animator.direction = Dir2::from_xy(dir.x, dir.y).unwrap_or(animator.direction);
            animator.animation_index = AnimationIndex::Walking;
        } else if *activity == PetActivity::Running {
            // Face the console, which is on the right of the treadmill art.
            animator.direction = Dir2::X;
            animator.animation_index = AnimationIndex::Walking;
        } else {
            animator.set_animation_index(AnimationIndex::Idle);
        }
    }
}

fn textbox(asset_server: &AssetServer) -> impl Bundle + use<> {
    (
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            align_items: AlignItems::FlexStart,
            justify_content: JustifyContent::Center,
            ..default()
        },
        // This container fills the whole screen; without IGNORE it would block
        // picking for every sprite behind it.
        Pickable::IGNORE,
        children![(
            Node {
                width: Val::Percent(80.0),
                min_width: Val::Px(480.0),
                height: Val::Percent(20.0),
                max_height: Val::Px(480.0),
                min_height: Val::Px(240.0),
                border: UiRect::all(Val::Px(4.0)),
                margin: UiRect::all(Val::Px(50.0)),
                padding: UiRect::all(Val::Px(50.0)),
                justify_content: JustifyContent::Start,
                align_items: AlignItems::Start,
                ..default()
            },
            BorderColor::all(Color::srgb(0.6, 0.7, 0.8)),
            BackgroundColor(Color::WHITE.darker(0.1)),
            children![(
                Text::new("Welcome to VirtualPet!\nゲームが下手ですね。\nありがとうございました"),
                TextFont {
                    font: asset_server.load("fonts/unifont-16.0.03.otf").into(),
                    font_size: FontSize::Px(32.0),
                    ..default()
                },
                TextColor(Color::srgb(0.1, 0.05, 0.02)),
            )]
        )],
    )
}

/// Height at which a dragged item is rendered so it stays above the room's
/// contents (but below the dim overlay of other rooms).
const CARRIED_Z: f32 = 10.0;

/// Converts the current cursor position into a world-space point via the camera.
fn cursor_world_position(
    window: &Window,
    camera: &Camera,
    camera_transform: &GlobalTransform,
) -> Option<Vec2> {
    window
        .cursor_position()
        .and_then(|cursor| camera.viewport_to_world(camera_transform, cursor).ok())
        .map(|ray| ray.origin.truncate())
}

fn handle_click(
    mouse_button_input: Res<ButtonInput<MouseButton>>,
    camera: Single<(&Camera, &GlobalTransform)>,
    windows: Query<&Window>,
    mut commands: Commands,
) {
    if !mouse_button_input.just_pressed(MouseButton::Right) {
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let (camera, camera_transform) = *camera;
    if let Some(pos) = cursor_world_position(window, camera, camera_transform) {
        commands.trigger(MoveClick { pos });
    }
}

/// Centre (world space) of the room `id`, or the origin if it isn't loaded.
fn room_center(rooms: &Rooms, room_q: &Query<&room::Room>, id: &RoomId) -> Vec2 {
    rooms
        .by_id
        .get(id)
        .and_then(|e| room_q.get(*e).ok())
        .map_or(Vec2::ZERO, |r| r.center)
}

/// Whether an item at room-local `pos` in room `id` may be set down there: only
/// on walkable floor. While the collision map is still loading, anywhere goes.
fn can_drop(
    pos: Vec2,
    id: &RoomId,
    rooms: &Rooms,
    room_q: &Query<&room::Room>,
    images: &Assets<Image>,
) -> bool {
    rooms
        .by_id
        .get(id)
        .and_then(|e| room_q.get(*e).ok())
        .and_then(|r| images.get(&r.collision))
        .is_none_or(|map| is_walkable(pos, map))
}

/// Tint mixed into a dragged item while it is over a spot it can't be dropped.
const BLOCKED_TINT: Color = Color::srgb(1.0, 0.3, 0.3);

/// Press the left button on a [`Carriable`] to pick it up; it is dragged while
/// the button is held ([`carry_follow_cursor`]) and set down on release
/// ([`carry_release`]).
fn carry_on_press(
    press: On<PointerPress>,
    mut commands: Commands,
    mut cursor: ResMut<Cursor>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    items: Query<(&Carriable, &RoomId, &Transform, &Sprite), Without<CarriedByCursor>>,
    tool: Option<Res<Tool>>,
) {
    // A single click fires a press for every entity under the pointer (and
    // their ancestors), so only act when it targets something liftable. Only
    // the hand picks things up.
    if press.button != PointerButton::Primary
        || cursor.carrying.is_some()
        || tool.is_some_and(|t| !t.is_hand())
    {
        return;
    }
    let target = press.entity;
    let Ok((carriable, room_id, transform, sprite)) = items.get(target) else {
        return;
    };
    if carriable.weight > cursor.max_weight {
        return;
    }
    let local = transform.translation.truncate();
    // Hold the item by the point that was clicked.
    let grab_offset = press.hit.position.map_or(Vec2::ZERO, |hit| {
        local - (hit.truncate() - room_center(&rooms, &room_q, room_id))
    });
    cursor.carrying = Some(target);
    commands.entity(target).insert(CarriedByCursor {
        ground_z: transform.translation.z,
        origin: local,
        grab_offset,
        color: sprite.color,
    });
}

/// Keeps the dragged item under the cursor, in its room's local space, rendered
/// on top of everything and tinted when it can't be dropped where it is.
fn carry_follow_cursor(
    cursor: Res<Cursor>,
    windows: Query<&Window>,
    camera: Single<(&Camera, &GlobalTransform)>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    mut carried: Query<(&CarriedByCursor, &RoomId, &mut Transform, &mut Sprite)>,
) {
    let Some(entity) = cursor.carrying else {
        return;
    };
    let Ok((carry, room_id, mut transform, mut sprite)) = carried.get_mut(entity) else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    let (camera, camera_transform) = *camera;
    let Some(world) = cursor_world_position(window, camera, camera_transform) else {
        return;
    };
    let local = world - room_center(&rooms, &room_q, room_id) + carry.grab_offset;
    transform.translation = local.extend(CARRIED_Z);
    sprite.color = if can_drop(local, room_id, &rooms, &room_q, &images) {
        carry.color
    } else {
        carry.color.mix(&BLOCKED_TINT, 0.6)
    };
}

/// Sets the dragged item down once the left button is up: where it is if that's
/// walkable floor, otherwise back where it was picked up. Checks "not pressed"
/// rather than "just released" so a release the window never saw (e.g. let go
/// outside it) still ends the drag.
fn carry_release(
    mouse: Res<ButtonInput<MouseButton>>,
    mut commands: Commands,
    mut cursor: ResMut<Cursor>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    mut carried: Query<(&CarriedByCursor, &RoomId, &mut Transform, &mut Sprite)>,
) {
    let Some(entity) = cursor.carrying else {
        return;
    };
    if mouse.pressed(MouseButton::Left) {
        return;
    }
    cursor.carrying = None;
    let Ok((carry, room_id, mut transform, mut sprite)) = carried.get_mut(entity) else {
        return;
    };
    let pos = transform.translation.truncate();
    let rest = if can_drop(pos, room_id, &rooms, &room_q, &images) {
        pos
    } else {
        carry.origin
    };
    transform.translation = rest.extend(carry.ground_z);
    sprite.color = carry.color;
    commands.entity(entity).remove::<CarriedByCursor>();
}

#[derive(Event)]
struct MoveClick {
    pos: Vec2,
}

fn testevent(
    trigger: On<MoveClick>,
    controller: Res<RtsController>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    mut navigators: Query<(&mut NavigationDestination, &RoomId)>,
) {
    let Some(selected) = controller.selected_entity else {
        return;
    };
    let Ok((mut nav, room_id)) = navigators.get_mut(selected) else {
        return;
    };
    // The click is in world space; the selected pet navigates in its room's
    // local space, so rebase the destination onto the room centre.
    nav.0 = Some(trigger.event().pos - room_center(&rooms, &room_q, room_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

    const GROUND_Z: f32 = 0.4;
    const ORIGIN: Vec2 = Vec2::new(-3.0, -2.0);
    const TINT: Color = Color::srgb(0.2, 0.3, 0.4);

    /// One 20x20 room whose collision map is entirely floor (`walkable`) or
    /// entirely wall, holding a single item mid-drag at `held` (room-local),
    /// picked up from [`ORIGIN`]. Returns the app and the item.
    fn drag_app(walkable: bool, held: Vec2) -> (App, Entity) {
        let mut app = App::new();
        let alpha = if walkable { 255 } else { 0 };
        let map = Image::new_fill(
            Extent3d { width: 20, height: 20, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[255, 0, 0, alpha],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::all(),
        );
        let mut images = Assets::<Image>::default();
        let collision = images.add(map);
        app.insert_resource(images);
        app.init_resource::<ButtonInput<MouseButton>>();

        let room = app
            .world_mut()
            .spawn(room::Room {
                id: RoomId(0),
                center: Vec2::new(500.0, 0.0),
                half_size: Vec2::splat(10.0),
                collision,
            })
            .id();
        let mut rooms = Rooms::default();
        rooms.by_id.insert(RoomId(0), room);
        app.insert_resource(rooms);

        let item = app
            .world_mut()
            .spawn((
                Transform::from_translation(held.extend(CARRIED_Z)),
                Sprite { color: TINT.mix(&BLOCKED_TINT, 0.6), ..default() },
                RoomId(0),
                CarriedByCursor {
                    ground_z: GROUND_Z,
                    origin: ORIGIN,
                    grab_offset: Vec2::ZERO,
                    color: TINT,
                },
            ))
            .id();
        app.insert_resource(Cursor { carrying: Some(item), max_weight: 5 });
        app.add_systems(Update, carry_release);
        (app, item)
    }

    fn assert_set_down(app: &App, item: Entity, at: Vec2) {
        let tf = app.world().get::<Transform>(item).unwrap();
        assert_eq!(tf.translation, at.extend(GROUND_Z), "item not set down at {at}");
        assert_eq!(app.world().get::<Sprite>(item).unwrap().color, TINT, "tint not restored");
        assert!(app.world().get::<CarriedByCursor>(item).is_none(), "still marked carried");
        assert_eq!(app.world().resource::<Cursor>().carrying, None);
    }

    #[test]
    fn releasing_over_floor_drops_item_there() {
        let held = Vec2::new(4.0, 5.0);
        let (mut app, item) = drag_app(true, held);
        app.update();
        assert_set_down(&app, item, held);
    }

    #[test]
    fn releasing_over_wall_returns_item_to_pickup_spot() {
        let (mut app, item) = drag_app(false, Vec2::new(4.0, 5.0));
        app.update();
        assert_set_down(&app, item, ORIGIN);
    }

    #[test]
    fn releasing_outside_the_room_returns_item() {
        // Off the edge of the collision map counts as not walkable.
        let (mut app, item) = drag_app(true, Vec2::new(40.0, 0.0));
        app.update();
        assert_set_down(&app, item, ORIGIN);
    }

    #[test]
    fn item_stays_held_while_button_is_down() {
        let held = Vec2::new(4.0, 5.0);
        let (mut app, item) = drag_app(true, held);
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Left);
        app.update();
        assert!(app.world().get::<CarriedByCursor>(item).is_some(), "dropped while held");
        assert_eq!(app.world().resource::<Cursor>().carrying, Some(item));
        let tf = app.world().get::<Transform>(item).unwrap();
        assert_eq!(tf.translation, held.extend(CARRIED_Z));
    }
}
