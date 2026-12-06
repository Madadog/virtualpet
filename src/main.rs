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
use crate::rts::{NavigationDestination, RtsPlugin, Selectable, SelectionIndicator};
use crate::automation::{Action, AutomationActive, ScenarioPlugin, ScreenshotPlugin};
use crate::behavior::{
    BeltFrames, EconomyPlugin, FoodPellets, PLATE_FOOD, PetActivity, Plate, Treadmill, pet_behavior,
    seek_food, seek_treadmill,
};
use crate::depth::{DepthPlugin, OVER, ShadowCaster, YSort};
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
mod barrier;
mod behavior;
mod depth;
mod equip;
mod fish;
mod fx;
mod gear;
mod gold;
mod canvas;
mod habits;
mod menu;
mod haul;
mod feeder;
mod layout;
mod moods;
mod outline;
mod preview;
mod room;
mod roomgen;
mod rts;
mod save;
mod settings;
mod stage;
mod inventory;
mod petcard;
mod shop;
mod talksim;
mod tools;
mod travel;
mod tooltip;
mod tower;
mod unlock;
mod virtualpet;

/// Stable room ids. Authored as constants so the numbers never shift — adding a
/// room here can't change an existing one, which keeps saved worlds valid.
const ROOM_HOME: RoomId = RoomId(0);
pub(crate) const ROOM_OUTSIDE: RoomId = RoomId(1);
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
    .add_plugins((tower::TowerPlugin, equip::EquipPlugin, travel::TravelPlugin, habits::HabitsPlugin, DepthPlugin, fx::FxPlugin, moods::MoodsPlugin, feeder::FeederPlugin, preview::PreviewPlugin, haul::HaulPlugin))
    .add_plugins((settings::SettingsPlugin, canvas::CanvasPlugin, menu::MenuPlugin))
    .insert_resource(ClearColor(Color::srgb(0.9, 0.9, 0.9)))
    .insert_resource(Cursor {
        carrying: None,
        max_weight: 5,
    })
    .add_systems(Startup, setup)
    .add_systems(Update, (dismiss_welcome, (carry_follow_cursor, carry_release).chain()))
    .add_systems(
        FixedUpdate,
        // seek_food sets destinations (which a sulking pet ignores); movement
        // consumes them; pet_behavior then acts on where pets ended up
        // (eating/running) and animate_walk reflects it.
        (seek_food, seek_treadmill, moods::stay_put, sprite_movement, pet_behavior, animate_walk, tick_animations)
            .chain()
            .after(tower::TowerSet),
    )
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
                Action::CursorToShopSpot(5),
                Action::Wait(4),
                Action::Shot("01_shop_dagger"),
                Action::Click,
                Action::CursorToShopSpot(4),
                Action::Wait(2),
                Action::Click,
                Action::CursorToShopSpot(6),
                Action::Wait(2),
                Action::Click,
                Action::CursorToShopSpot(7),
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
                Action::WaitInTower,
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
                Action::WaitInTower,
                Action::Wait(20),
            ];
            for name in ["gear2_a", "gear2_b", "gear2_c", "gear2_d", "gear2_e", "gear2_f", "gear2_g", "gear2_h"] {
                steps.extend([Action::Wait(23), Action::Shot(name)]);
            }
            steps.push(Action::Exit);
            steps
        }
        // A wall panel: bought, put down across the floor, and Pochi sent
        // straight at it (she stops) and then past its end (she slides along
        // it and round).
        "wall" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::UnlockAll,
            Action::GiveGold(600.0),
            Action::Focus(ROOM_SHOP),
            Action::Wait(40),
            Action::CursorToShopSpot(3),
            Action::Wait(4),
            Action::Shot("w1_shop_wall"),
            Action::Click,
            Action::Wait(20),
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            Action::SelectSlot(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(30.0, -60.0)),
            Action::Wait(3),
            Action::Shot("w2_preview"),
            Action::Click,
            Action::SelectSlot(0),
            Action::PutPet("Pochi", ROOM_HOME, Vec2::new(30.0, -85.0)),
            Action::Wait(2),
            Action::CursorToPet("Pochi", Vec2::new(0.0, 20.0)),
            Action::Wait(2),
            Action::Click,
            Action::Wait(2),
            Action::CursorTo(ROOM_HOME, Vec2::new(30.0, -30.0)),
            Action::Wait(2),
            Action::RightClick,
            Action::Wait(90),
            Action::Shot("w3_stopped"),
            Action::CursorTo(ROOM_HOME, Vec2::new(75.0, -35.0)),
            Action::Wait(2),
            Action::RightClick,
            Action::Wait(20),
            Action::Shot("w4_sliding"),
            Action::Wait(70),
            Action::Shot("w5_round"),
            Action::Exit,
        ],
        "feeder" => vec![
            Action::WaitReady,
            Action::Wait(40),
            Action::UnlockAll,
            Action::GiveGold(600.0),
            // Buy one off the new top shelf.
            Action::Focus(ROOM_SHOP),
            Action::Wait(40),
            Action::CursorToShopSpot(2),
            Action::Wait(4),
            Action::Shot("f1_shop_feeder"),
            Action::Click,
            Action::Wait(20),
            // Put it down at home.
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            Action::SelectSlot(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(-45.0, -62.0)),
            Action::Wait(2),
            Action::Click,
            Action::SelectSlot(0),
            Action::CursorToScreen(Vec2::new(620.0, 60.0)),
            Action::Wait(10),
            Action::Shot("f2_placed"),
            // Everyone's hungry, and there's no food out: the 100 gold left
            // pays for two meals and a bit.
            Action::EmptyPlates,
            Action::PetEnergy("Pochi", 10.0),
            Action::PetEnergy("Biscuit", 10.0),
            Action::PetEnergy("Tama", 10.0),
            Action::Wait(150),
            Action::Shot("f3_served"),
            Action::Wait(900),
            Action::Shot("f4_tama_came_over"),
            Action::Overview(true),
            Action::Wait(60),
            Action::Shot("f5_overview"),
            Action::Exit,
        ],
        "moods" => {
            use gear::{Gear, GearKind as K, GearSlot};
            vec![
                Action::WaitReady,
                Action::Wait(40),
                Action::UnlockAll,
                // Tama's first hat: the best day of her life.
                Action::Focus(ROOM_GYM),
                Action::Wait(30),
                Action::Wear("Tama", Gear::new(K::Cap, 2)),
                Action::Wait(10),
                Action::Shot("m1_tama_hat"),
                // Off it comes, and down she sits.
                Action::TakeOff("Tama", GearSlot::Hat),
                Action::Wait(40),
                Action::Shot("m2_tama_sulks"),
                // She won't go anywhere she's sent...
                Action::CursorToPet("Tama", Vec2::new(0.0, 12.0)),
                Action::Wait(2),
                Action::Click,
                Action::CursorTo(ROOM_GYM, Vec2::new(60.0, -70.0)),
                Action::Wait(2),
                Action::RightClick,
                Action::Wait(60),
                // ...and having it back doesn't put things right.
                Action::Wear("Tama", Gear::new(K::Cap, 2)),
                Action::Wait(30),
                Action::Shot("m3_hat_back"),
                // Biscuit dies at home: Pochi's upset, he isn't.
                Action::Focus(ROOM_HOME),
                Action::Wait(30),
                Action::PetHealth("Biscuit", 0.0),
                Action::Wait(20),
                Action::Shot("m4_remains_seen"),
                Action::Wait(300),
                Action::Shot("m5_biscuit_back"),
                // Pochi outside with Mochi: fine for a moment, then not.
                Action::PutPet("Pochi", ROOM_OUTSIDE, Vec2::new(-30.0, -60.0)),
                Action::Focus(ROOM_OUTSIDE),
                Action::Wait(60),
                Action::CursorToPet("Pochi", Vec2::new(0.0, 12.0)),
                Action::Wait(3),
                Action::Shot("m6_pochi_outside"),
                Action::Wait(300),
                Action::CursorToPet("Pochi", Vec2::new(0.0, 12.0)),
                Action::Wait(3),
                Action::Shot("m7_pochi_gloom"),
                // Left alone a while, they get about.
                Action::Overview(true),
                Action::Wait(1500),
                Action::Shot("m8_wandering"),
                Action::Exit,
            ]
        }
        "fx" => {
            // Fight effects: a dagger's jabs, caught close together.
            use gear::{Gear, GearKind as K};
            let mut steps = vec![
                Action::WaitReady,
                Action::Wait(40),
                Action::UnlockAll,
                Action::Wear("Pochi", Gear::new(K::Dagger, 3)),
                Action::Wear("Tama", Gear::new(K::Dagger, 3)),
                Action::PetLevel("Pochi", 6),
                Action::PetLevel("Tama", 6),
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
                Action::WaitInTower,
                Action::Wait(60),
            ];
            for name in ["fx_a", "fx_b", "fx_c", "fx_d", "fx_e", "fx_f", "fx_g", "fx_h", "fx_i", "fx_j", "fx_k", "fx_l"] {
                steps.extend([Action::Wait(4), Action::Shot(name)]);
            }
            steps.push(Action::Exit);
            steps
        }
        "shatter" => {
            // Enemies break apart as they die: a shadow floor, caught close
            // together.
            use gear::{Gear, GearKind as K};
            let mut steps = vec![
                Action::WaitReady,
                Action::Wait(40),
                Action::UnlockAll,
                Action::OpenFloors(6),
                Action::Wear("Pochi", Gear::new(K::Sword, 3)),
                Action::PetLevel("Pochi", 12),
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
                Action::WaitInTower,
                Action::Wait(40),
            ];
            for i in 0..16 {
                steps.extend([Action::Wait(5), Action::Shot(["sh_a", "sh_b", "sh_c", "sh_d", "sh_e", "sh_f", "sh_g", "sh_h", "sh_i", "sh_j", "sh_k", "sh_l", "sh_m", "sh_n", "sh_o", "sh_p"][i])]);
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
                Action::WaitInTower,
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
            Action::WaitInTower,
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
            Action::WaitInTower,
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
            Action::CursorToItemIn(ROOM_TRASH, CarriableKind::Plate, Vec2::new(0.0, 5.0)),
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
            Action::CursorToItem(CarriableKind::Plate, Vec2::new(-6.0, 5.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(-70.0, -60.0)),
            Action::Wait(4),
            Action::Shot("52_holding_plate"),
            Action::MouseUp,
            Action::Wait(5),
            // Gear on the floor comes from a sheet of gear: only its own
            // piece gets outlined.
            Action::GiveItem(Item::Gear(gear::Gear::new(gear::GearKind::Sword, 5))),
            Action::SelectSlot(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(40.0, -65.0)),
            Action::Wait(2),
            Action::Click,
            Action::SelectSlot(0),
            Action::Wait(10),
            Action::CursorToItem(CarriableKind::Gear, Vec2::new(0.0, 3.0)),
            Action::Wait(4),
            Action::Shot("53_hover_gear"),
            Action::Exit,
        ],
        // Right-click travel: Pochi walks from home through the hall to the
        // garden, door by door.
        "travel" => vec![
            Action::WaitReady,
            Action::UnlockAll,
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            Action::CursorToPet("Pochi", Vec2::new(0.0, 20.0)),
            Action::Wait(2),
            Action::Click,
            Action::Wait(4),
            Action::Overview(true),
            Action::Wait(60),
            Action::CursorTo(ROOM_OUTSIDE, Vec2::new(40.0, -70.0)),
            Action::Wait(2),
            Action::RightClick,
            Action::Wait(90),
            Action::Shot("01_to_back_door"),
            Action::Wait(150),
            Action::Shot("02_crossing_hall"),
            Action::Wait(300),
            Action::Shot("03_in_garden"),
            Action::Exit,
        ],
        // Habits: Pochi piles empty plates; Mochi throws hers (one shard is
        // swept up), pockets coins while the camera's away, and drops them
        // when she dies, leaving her remains.
        // The menus: the title, a new game in slot 2, the pause menu, saving,
        // the settings (a bigger UI, pixel-perfect drawing), and loading.
        "menus" => vec![
            Action::WaitReady,
            Action::Wait(30),
            Action::ShowTitle,
            Action::Wait(5),
            Action::Shot("m01_title"),
            Action::CursorToButton("New game"),
            Action::Wait(3),
            Action::Shot("m02_title_hover"),
            Action::Click,
            Action::Wait(5),
            Action::Shot("m03_new_game"),
            Action::CursorToButton("Slot 2"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(30),
            Action::Shot("m04_welcome"),
            Action::Click,
            Action::Wait(10),
            Action::GiveGold(123.0),
            Action::Key(KeyCode::Escape),
            Action::Wait(5),
            Action::Shot("m05_pause"),
            Action::CursorToButton("Save game"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(5),
            Action::Shot("m06_save_slots"),
            Action::CursorToButton("Slot 2"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(5),
            Action::Shot("m07_saved"),
            Action::CursorToButton("Settings"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(5),
            Action::Shot("m08_settings"),
            Action::CursorToButton("UI bigger"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(3),
            Action::CursorToButton("UI bigger"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(3),
            Action::CursorToButton("Pixel-perfect"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(5),
            Action::Shot("m09_settings_changed"),
            Action::Key(KeyCode::Escape),
            Action::Wait(3),
            Action::Key(KeyCode::Escape),
            Action::Wait(20),
            Action::CursorToScreen(Vec2::new(600.0, 60.0)),
            Action::Wait(10),
            Action::Shot("m10_pixel_big_ui"),
            Action::Scroll(1.0),
            Action::Wait(60),
            Action::Shot("m11_pixel_zoomed"),
            Action::PetHealth("Pochi", 50.0),
            Action::CursorToPet("Pochi", Vec2::new(0.0, 12.0)),
            Action::Wait(4),
            Action::Shot("m12_pixel_hover_card"),
            Action::Overview(true),
            Action::Wait(60),
            Action::Shot("m13_pixel_overview"),
            Action::Overview(false),
            Action::Key(KeyCode::Escape),
            Action::Wait(3),
            Action::CursorToButton("Main menu"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(3),
            Action::CursorToButton("Load game"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(5),
            Action::Shot("m14_load"),
            Action::CursorToButton("Slot 2"),
            Action::Wait(2),
            Action::Click,
            Action::Wait(30),
            Action::Shot("m15_loaded"),
            Action::Exit,
        ],
        // Pixel-perfect drawing against the usual: at 2x, at a zoom between
        // whole steps (which it should keep, framed the same), with whole-step
        // zoom holding that to 3x, and with the room glimpsed mid-glide.
        "pixel" => {
            let mut steps = vec![
                Action::WaitReady,
                Action::UnlockAll,
                Action::Focus(ROOM_HOME),
                Action::Wait(60),
                Action::Shot("p01_off"),
                Action::PixelPerfect(true),
                Action::Wait(5),
                Action::Shot("p02_on"),
            ];
            // A few frames' worth of zooming in by key, to land between steps.
            for _ in 0..12 {
                steps.extend([Action::Key(KeyCode::Equal), Action::Wait(1)]);
            }
            steps.extend([
                Action::Wait(60),
                Action::Shot("p04_on_between"),
                Action::PixelPerfect(false),
                Action::Wait(5),
                Action::Shot("p03_off_between"),
                Action::PixelPerfect(true),
                Action::WholeZoom(true),
                Action::Wait(5),
                Action::Shot("p05_whole"),
                Action::WholeZoom(false),
                Action::Focus(ROOM_GYM),
                Action::Wait(4),
                Action::Shot("p06_gliding"),
                Action::Exit,
            ]);
            steps
        }
        // A bigger UI: tooltips, the pet card, flying items and the bag all
        // still line up with the cursor.
        "uiscale" => vec![
            Action::WaitReady,
            Action::UnlockAll,
            Action::GiveGold(600.0),
            Action::UiScale(1.5),
            Action::Focus(ROOM_SHOP),
            Action::Wait(40),
            Action::CursorToShopSpot(1),
            Action::Wait(4),
            Action::Shot("u01_shop_tip"),
            Action::Click,
            Action::Wait(6),
            Action::Shot("u02_flying"),
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            Action::CursorToPet("Pochi", Vec2::new(0.0, 12.0)),
            Action::Wait(4),
            Action::Shot("u03_pet_card"),
            Action::CursorToGrip,
            Action::Wait(30),
            Action::CursorToSlot(10),
            Action::Wait(4),
            Action::Shot("u04_bag"),
            Action::CursorToSlot(1),
            Action::Wait(2),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorToSlot(12),
            Action::Wait(3),
            Action::Shot("u05_slot_drag"),
            Action::MouseUp,
            Action::Wait(3),
            Action::Exit,
        ],
        // Mochi and remains: coming into a room with some in it (again and
        // again, as it's one time in five), she takes hold of them and drags
        // them about, through doors too; take them off her and she's put out.
        "haul" => vec![
            Action::WaitReady,
            Action::UnlockAll,
            Action::GiveItem(Item::Remains(PetLook::Girl, 3)),
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            Action::SelectSlot(3),
            Action::CursorTo(ROOM_HOME, Vec2::new(-40.0, -60.0)),
            Action::Wait(2),
            Action::Click,
            Action::SelectSlot(0),
            Action::CursorToScreen(Vec2::new(620.0, 60.0)),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Wait(2),
            Action::PutPet("Mochi", ROOM_HOME, Vec2::new(30.0, -70.0)),
            Action::Wait(25),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Wait(2),
            Action::PutPet("Mochi", ROOM_HOME, Vec2::new(30.0, -70.0)),
            Action::Wait(25),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Wait(2),
            Action::PutPet("Mochi", ROOM_HOME, Vec2::new(30.0, -70.0)),
            Action::Wait(25),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Wait(2),
            Action::PutPet("Mochi", ROOM_HOME, Vec2::new(30.0, -70.0)),
            Action::Wait(25),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Wait(2),
            Action::PutPet("Mochi", ROOM_HOME, Vec2::new(30.0, -70.0)),
            Action::Wait(25),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Wait(2),
            Action::PutPet("Mochi", ROOM_HOME, Vec2::new(30.0, -70.0)),
            Action::Wait(25),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Wait(2),
            Action::PutPet("Mochi", ROOM_HOME, Vec2::new(30.0, -70.0)),
            Action::Wait(25),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Wait(2),
            Action::PutPet("Mochi", ROOM_HOME, Vec2::new(30.0, -70.0)),
            Action::Wait(25),
            Action::Shot("01_dragging"),
            Action::Wait(100),
            Action::Shot("02_trailing"),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Focus(ROOM_OUTSIDE),
            Action::Wait(30),
            Action::Shot("03_brought_along"),
            Action::CursorToItemIn(ROOM_OUTSIDE, CarriableKind::Remains, Vec2::new(0.0, 4.0)),
            Action::Wait(1),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_OUTSIDE, Vec2::new(-80.0, -70.0)),
            Action::Wait(4),
            Action::MouseUp,
            Action::CursorToScreen(Vec2::new(620.0, 60.0)),
            Action::Wait(20),
            Action::Shot("04_taken_away"),
            Action::Exit,
        ],
        // Mochi holds a plate up before she throws it: grab it off her
        // meanwhile and she gives up on it.
        "snatch" => vec![
            Action::WaitReady,
            Action::UnlockAll,
            Action::GiveItem(Item::Plate),
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Focus(ROOM_OUTSIDE),
            Action::Wait(40),
            Action::SelectSlot(3),
            Action::CursorTo(ROOM_OUTSIDE, Vec2::new(-70.0, -75.0)),
            Action::Wait(2),
            Action::Click,
            Action::SelectSlot(0),
            Action::CursorToScreen(Vec2::new(620.0, 60.0)),
            Action::Wait(34),
            // Snatched while it's still in her hands.
            Action::CursorToItemIn(ROOM_OUTSIDE, CarriableKind::Plate, Vec2::new(0.0, 4.0)),
            Action::Wait(1),
            Action::MouseDown,
            Action::Wait(1),
            Action::Shot("02_grabbed"),
            Action::Wait(3),
            Action::CursorTo(ROOM_OUTSIDE, Vec2::new(60.0, -50.0)),
            Action::Wait(6),
            Action::Shot("03_snatched"),
            Action::MouseUp,
            Action::CursorToScreen(Vec2::new(620.0, 60.0)),
            Action::Wait(80),
            Action::Shot("04_left_alone"),
            Action::Exit,
        ],
        "habits" => vec![
            Action::WaitReady,
            Action::UnlockAll,
            Action::GiveItem(Item::Plate),
            Action::GiveItem(Item::Plate),
            Action::GiveItem(Item::Plate),
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            Action::SelectSlot(3),
            // Where it'd go shows before the click, and in red off the floor.
            Action::CursorTo(ROOM_HOME, Vec2::new(30.0, 40.0)),
            Action::Wait(3),
            Action::Shot("00_preview_blocked"),
            Action::CursorTo(ROOM_HOME, Vec2::new(-60.0, -60.0)),
            Action::Wait(3),
            Action::Shot("00_preview"),
            Action::Click,
            Action::CursorTo(ROOM_HOME, Vec2::new(80.0, -40.0)),
            Action::Wait(2),
            Action::Click,
            Action::SelectSlot(0),
            Action::Wait(20),
            Action::Shot("01_plates_down"),
            Action::Wait(120),
            Action::Shot("02_pochi_tidying"),
            Action::Wait(240),
            Action::Shot("03_piled"),
            // The whole pile lights up under the cursor.
            Action::CursorToItem(CarriableKind::PlatePile, Vec2::new(0.0, 3.0)),
            Action::Wait(4),
            Action::Shot("03_pile_hover"),
            Action::CursorToScreen(Vec2::new(620.0, 60.0)),
            // Mochi may have wandered off meanwhile.
            Action::PutPet("Mochi", ROOM_OUTSIDE, Vec2::new(30.0, -60.0)),
            Action::Focus(ROOM_OUTSIDE),
            Action::Wait(40),
            Action::SelectSlot(3),
            Action::CursorTo(ROOM_OUTSIDE, Vec2::new(-70.0, -75.0)),
            Action::Wait(2),
            Action::Click,
            Action::SelectSlot(0),
            Action::Wait(40),
            Action::Shot("04_mochi_fetching"),
            Action::Wait(26),
            // She shows it off a while before she throws it.
            Action::Shot("05_throw"),
            Action::Wait(160),
            Action::Shot("05_thrown"),
            Action::Wait(60),
            Action::Shot("06_shards"),
            // A shard's an item like any other: drag one into the bag.
            Action::CursorToItemIn(ROOM_OUTSIDE, CarriableKind::Shard, Vec2::new(0.0, 2.0)),
            Action::Wait(2),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorToSlot(4),
            Action::Wait(3),
            Action::MouseUp,
            Action::Wait(20),
            Action::Shot("07_shard_bagged"),
            // Out of the way of the cursor's magnet.
            Action::CursorToScreen(Vec2::new(620.0, 60.0)),
            Action::Wait(2),
            Action::SpillCoins(ROOM_OUTSIDE, Vec2::new(-50.0, -70.0), 20.0),
            Action::Wait(90),
            Action::Shot("08_coins"),
            Action::Focus(ROOM_HOME),
            Action::Wait(400),
            Action::Focus(ROOM_OUTSIDE),
            Action::Wait(40),
            Action::Shot("09_coins_pocketed"),
            Action::PetHealth("Mochi", 0.0),
            Action::Wait(30),
            Action::Shot("10_mochi_died"),
            Action::Focus(ROOM_HOME),
            Action::Wait(300),
            Action::Shot("11_mochi_back"),
            Action::Save,
            Action::Wait(5),
            Action::Load,
            Action::Wait(30),
            Action::Focus(ROOM_OUTSIDE),
            Action::Wait(40),
            Action::Shot("12_reloaded"),
            Action::Exit,
        ],
        // Scroll zoom about the cursor, and dragging empty floor to pan.
        "camera" => vec![
            Action::WaitReady,
            Action::Focus(ROOM_HOME),
            Action::Wait(40),
            Action::Shot("01_home"),
            Action::CursorToScreen(Vec2::new(500.0, 150.0)),
            Action::Wait(2),
            Action::Scroll(1.0),
            Action::Wait(40),
            Action::Shot("02_zoomed_in_top_right"),
            Action::Scroll(-1.0),
            Action::Wait(2),
            Action::Scroll(-1.0),
            Action::Wait(2),
            Action::Scroll(-1.0),
            Action::Wait(40),
            Action::Shot("03_zoomed_out"),
            Action::CursorToScreen(Vec2::new(320.0, 300.0)),
            Action::Wait(2),
            Action::MouseDown,
            Action::Wait(2),
            Action::CursorToScreen(Vec2::new(200.0, 250.0)),
            Action::Wait(2),
            Action::CursorToScreen(Vec2::new(60.0, 200.0)),
            Action::Wait(2),
            Action::MouseUp,
            Action::Wait(30),
            Action::Shot("04_panned"),
            Action::Exit,
        ],
        // Drag-and-drop: pull the treadmill out from under Tama (she stops
        // running); drag the fish tank at a wall (it slides along it, its
        // ghost at the cursor), into the bag and back out onto the floor; the
        // empty plate into the gym; the gym's food onto the hotbar, where it
        // flies to the food already there.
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
            Action::Shot("22_tank_at_wall"),
            Action::CursorTo(ROOM_HOME, Vec2::new(140.0, 0.0)),
            Action::Wait(3),
            Action::Shot("23_tank_slid_along"),
            Action::CursorToGrip,
            Action::Wait(20),
            Action::CursorToSlot(12),
            Action::Wait(10),
            Action::Shot("24_tank_over_bag"),
            Action::MouseUp,
            Action::Wait(10),
            Action::Shot("25_tank_stored"),
            Action::MouseDown,
            Action::Wait(3),
            // Up off the panel, which drops, then down to the floor.
            Action::CursorToScreen(Vec2::new(320.0, 120.0)),
            Action::Wait(20),
            Action::CursorTo(ROOM_HOME, Vec2::new(60.0, -50.0)),
            Action::Wait(20),
            Action::MouseUp,
            Action::Wait(10),
            Action::Shot("26_tank_back_out"),
            Action::Overview(true),
            Action::Wait(60),
            Action::CursorToItemIn(ROOM_HOME, CarriableKind::Plate, Vec2::new(0.0, 5.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorTo(ROOM_GYM, Vec2::new(30.0, -40.0)),
            Action::Wait(3),
            Action::Shot("27_plate_over_gym"),
            Action::MouseUp,
            Action::Wait(10),
            Action::Shot("28_plate_in_gym"),
            Action::Overview(false),
            Action::Focus(ROOM_GYM),
            Action::Wait(40),
            Action::CursorTo(ROOM_GYM, GYM_PLATE_POS + Vec2::new(0.0, 5.0)),
            Action::Wait(3),
            Action::MouseDown,
            Action::Wait(3),
            Action::CursorToSlot(5),
            Action::Wait(3),
            Action::MouseUp,
            Action::Wait(8),
            Action::Shot("29_food_flying"),
            Action::Wait(30),
            Action::Shot("30_food_stacked"),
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
    /// How fast the cursor is moving it (px/s), and where the cursor was last
    /// frame: let go at speed, remains fly on (see [`habits::Flung`]).
    pub vel: Vec2,
    pub last: Option<Vec2>,
}

impl CarriedByCursor {
    pub fn new(ground_z: f32, origin: Vec2, grab_offset: Vec2) -> Self {
        Self { ground_z, origin, grab_offset, vel: Vec2::ZERO, last: None }
    }
}

/// A see-through copy of a dragged item, drawn at the cursor while the item
/// itself is held back by a wall (or over another room).
#[derive(Component)]
struct DragGhost;

/// Ghosts are drawn over everything in the world, dimmed rooms included.
const GHOST_Z: f32 = room::DIM_Z + 5.0;
const GHOST_ALPHA: f32 = 0.5;
/// A ghost over somewhere its item can't go.
const GHOST_NO: Color = Color::srgba(1.0, 0.25, 0.2, 0.6);

#[derive(Clone, Debug, Component)]
pub struct Carriable {
    pub weight: usize,
}

/// Identifies a saved object so it can be respawned from a save (see
/// [`spawn_item`]). Most kinds can be dragged around by the player.
#[derive(Clone, Copy, Debug, PartialEq, Component, Serialize, Deserialize)]
pub enum CarriableKind {
    Plate,
    Treadmill,
    FishTank,
    /// Serves pets food on demand (see [`feeder`]).
    Feeder,
    /// Stops pets walking through (see [`barrier`]).
    Wall,
    /// A stack of empty plates (see [`habits`]).
    PlatePile,
    /// A piece of a smashed plate.
    Shard,
    /// What's left of a pet that died.
    Remains,
    /// A piece of gear lying about (see [`tools::GearItem`]).
    Gear,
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
        // It turns up the first time something's thrown away.
        RoomDef {
            earned: true,
            ..generated(ROOM_TRASH, "Trash", "Everything you throw away ends up here.", 0, trash_shape())
        },
        RoomDef {
            decorate: Some(shop::decorate_shop),
            ..generated(ROOM_SHOP, "Shop", "Food and treadmills, for gold.", 1, shop::shop_shape())
        },
        RoomDef {
            id: ROOM_OUTSIDE,
            name: "Outside",
            description: "Fresh air and sunshine. Pets cheer up out here.",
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
    spawn_character(commands, room, asset_server, id, starting_pet(2), Vec2::new(0.0, -62.0), Color::WHITE);
}

pub(crate) fn setup(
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

    // The last game saved takes over the world (behind the main menu, see
    // `menu`); otherwise start a fresh game by populating each room with its
    // authored entities. Scenario runs always start fresh (ignoring any save
    // on disk) so they are deterministic.
    let slot = if auto { None } else { save::latest_slot() };
    commands.insert_resource(save::CurrentSlot(slot.unwrap_or(1)));
    let loaded = slot.and_then(save::read_save);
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
    // Only Tama ever sits down (see `moods`); anyone else just stands.
    let sit = vec![if pet.look == PetLook::Bob { frame("sit") } else { frame("idle1") }];
    commands.spawn((
        Sprite {
            color: tint,
            ..default()
        },
        BaseTint(tint),
        PetActivity::default(),
        Anchor(Vec2::new(0.0, -0.5)),
        Transform::from_xyz(local_pos.x, local_pos.y, 1.0),
        // Over a treadmill it stands on, under its near rail.
        YSort { bias: OVER },
        ShadowCaster { width: pet.look.shadow_width() },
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
            SpriteAnimation::new(1.0, sit),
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
pub(crate) const TREADMILL_ANCHOR: Vec2 = Vec2::new(31.5 / 64.0 - 0.5, 12.0 / 52.0 - 0.5);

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
                Anchor::BOTTOM_CENTER,
                Transform::from_xyz(local_pos.x, local_pos.y, 0.5),
                YSort::default(),
                ShadowCaster { width: 18 },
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
                    Anchor::BOTTOM_CENTER,
                    Transform::from_xyz(0.0, 0.0, OVER),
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
                YSort::default(),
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
                    // Over a pet standing on the belt (see `spawn_character`).
                    Transform::from_xyz(0.0, 0.0, OVER * 3.0),
                )],
            ));
        }
        CarriableKind::PlatePile => habits::spawn_pile(commands, room, asset_server, room_id, local_pos, 1),
        CarriableKind::Shard => habits::spawn_shard(commands, room, asset_server, room_id, local_pos, 0),
        CarriableKind::Remains => habits::spawn_remains(
            commands,
            room,
            asset_server,
            room_id,
            local_pos,
            PetLook::default(),
            habits::new_remains_id(),
        ),
        CarriableKind::Gear => {
            let gear = gear::Gear::new(gear::GearKind::Cap, 1);
            tools::spawn_gear(commands, room, asset_server, room_id, local_pos, gear)
        }
        CarriableKind::Feeder => feeder::spawn_feeder(commands, room, asset_server, room_id, local_pos),
        CarriableKind::Wall => barrier::spawn_wall(commands, room, asset_server, room_id, local_pos),
        CarriableKind::FishTank => {
            // Anchored at its base, so its position is where it stands on the
            // floor — that's the point checked when it is set down. A fish
            // swims inside, behind the plants and rock of the front layer.
            commands.spawn((
                Sprite::from_image(asset_server.load("obj/fish_tank.png")),
                Anchor::BOTTOM_CENTER,
                Transform::from_xyz(local_pos.x, local_pos.y, 0.45),
                YSort::default(),
                ShadowCaster { width: 34 },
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

/// The walkable point closest to `pos` (room-local), searching outward ring by
/// ring; `None` if the map has no floor at all.
pub(crate) fn nearest_walkable(pos: Vec2, collision: &Image) -> Option<Vec2> {
    if is_walkable(pos, collision) {
        return Some(pos);
    }
    let reach = collision.width().max(collision.height()) as i32;
    for r in 1..reach {
        let mut best: Option<Vec2> = None;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let p = pos + Vec2::new(dx as f32, dy as f32);
                if is_walkable(p, collision) && best.is_none_or(|b| p.distance_squared(pos) < b.distance_squared(pos)) {
                    best = Some(p);
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

pub(crate) fn sprite_movement(
    time: Res<Time>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    mut movers: Query<(&mut Transform, &mut NavigationDestination, &RoomId), (Without<CarriedByCursor>, Without<barrier::Barrier>)>,
    walls: barrier::Walls,
) {
    for (mut transform, mut target, room_id) in &mut movers {
        let map = rooms
            .by_id
            .get(room_id)
            .and_then(|e| room_q.get(*e).ok())
            .and_then(|r| images.get(&r.collision));
        // Anything standing inside a wall (an old save, a bad spawn) steps out
        // to the nearest floor; anything a wall panel was put down on steps
        // off it.
        if let Some(map) = map {
            let here = transform.translation.truncate();
            if !is_walkable(here, map) {
                if let Some(free) = nearest_walkable(here, map) {
                    transform.translation.x = free.x;
                    transform.translation.y = free.y;
                }
            }
        }
        let here = transform.translation.truncate();
        if barrier::blocked(&walls, *room_id, here) {
            let off = barrier::step_off(&walls, *room_id, here);
            let off = match map {
                Some(map) if !is_walkable(off, map) => nearest_walkable(off, map).unwrap_or(off),
                _ => off,
            };
            transform.translation.x = off.x;
            transform.translation.y = off.y;
        }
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
        // centered on that origin too. Stay on walkable pixels, off wall
        // panels: try the full step, then slide along a single axis, and stop
        // only if both are blocked. While the map is still loading, movement
        // is free (but for the panels).
        let free = |p: Vec2| map.is_none_or(|m| is_walkable(p, m)) && !barrier::blocked(&walls, *room_id, p);
        let resolved = [next, Vec2::new(next.x, current.y), Vec2::new(current.x, next.y)]
            .into_iter()
            .find(|p| free(*p));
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
        Has<moods::Sulking>,
    )>,
) {
    for (transform, target, activity, mut animator, sulking) in &mut sprite_position {
        if sulking {
            animator.animation_index = AnimationIndex::Sitting;
            continue;
        }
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

/// The welcome note shown at start-up; any click puts it away.
#[derive(Component)]
struct Welcome;

fn dismiss_welcome(mut commands: Commands, mouse: Res<ButtonInput<MouseButton>>, notes: Query<Entity, With<Welcome>>) {
    if mouse.get_just_pressed().next().is_some() {
        for e in &notes {
            commands.entity(e).despawn();
        }
    }
}

pub(crate) fn textbox(asset_server: &AssetServer) -> impl Bundle + use<> {
    (
        Welcome,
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
        // Over the pets' cards.
        GlobalZIndex(50),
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
pub(crate) const CARRIED_Z: f32 = 40.0;

/// Converts the current cursor position into a world-space point via the camera.
pub(crate) fn cursor_world_position(
    window: &Window,
    camera: &Camera,
    camera_transform: &GlobalTransform,
) -> Option<Vec2> {
    window
        .cursor_position()
        .and_then(|cursor| camera.viewport_to_world(camera_transform, cursor).ok())
        .map(|ray| ray.origin.truncate())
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

/// Where an item dragged from `from` toward `to` (room-local) ends up: as
/// far along as the floor lets it go, sliding along any wall in the way
/// rather than stopping at it. With no map yet it goes straight there.
pub(crate) fn slide(from: Vec2, to: Vec2, map: Option<&Image>) -> Vec2 {
    let Some(map) = map else {
        return to;
    };
    // An item somehow off the floor first steps onto it.
    let mut at = if is_walkable(from, map) { from } else { nearest_walkable(from, map).unwrap_or(from) };
    for _ in 0..512 {
        let left = to - at;
        if left.length() < 0.5 {
            return if is_walkable(to, map) { to } else { at };
        }
        let step = left.clamp_length_max(1.0);
        // The straight step, or else one along either axis alone.
        let along_x = Vec2::new(left.x.clamp(-1.0, 1.0), 0.0);
        let along_y = Vec2::new(0.0, left.y.clamp(-1.0, 1.0));
        let moved = [step, along_x, along_y]
            .into_iter()
            .filter(|d| *d != Vec2::ZERO)
            .map(|d| at + d)
            // Only moves that bring it closer, so it can't jitter back and forth.
            .find(|p| p.distance_squared(to) < at.distance_squared(to) && is_walkable(*p, map));
        match moved {
            Some(p) => at = p,
            None => break,
        }
    }
    at
}

/// Press the left button on a [`Carriable`] to pick it up; it is dragged while
/// the button is held ([`carry_follow_cursor`]) and set down on release
/// ([`carry_release`]).
fn carry_on_press(
    press: On<PointerPress>,
    mut commands: Commands,
    mut cursor: ResMut<Cursor>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    items: Query<(&Carriable, &RoomId, &Transform, &Sprite, Option<&Anchor>, Option<&Children>), Without<CarriedByCursor>>,
    parts: Query<
        (&Sprite, &Transform, Option<&Anchor>),
        (Without<outline::OutlineSprite>, Without<SelectionIndicator>, Without<depth::Shadow>),
    >,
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
    let Ok((carriable, room_id, transform, sprite, anchor, children)) = items.get(target) else {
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
    commands.entity(target).insert(CarriedByCursor::new(transform.translation.z, local, grab_offset));
    // Its ghost: the same sprites (the plate's food, the tank's fish...), faded.
    let faded = |s: &Sprite| Sprite { color: s.color.with_alpha(s.color.alpha() * GHOST_ALPHA), ..s.clone() };
    let ghost = commands
        .spawn((
            faded(sprite),
            anchor.copied().unwrap_or_default(),
            Transform::from_xyz(0.0, 0.0, GHOST_Z),
            Visibility::Hidden,
            Pickable::IGNORE,
            DragGhost,
        ))
        .id();
    for child in children.into_iter().flatten() {
        if let Ok((s, tf, a)) = parts.get(*child) {
            commands.spawn((faded(s), a.copied().unwrap_or_default(), *tf, Pickable::IGNORE, GhostPart, ChildOf(ghost)));
        }
    }
}

/// Keeps the dragged item on its room's floor as close under the cursor as it
/// can get, drawn over the room's contents. Where the cursor is beyond a wall
/// (or over another room), the item slides along the wall and a faded copy
/// follows the cursor; over the inventory, the item's icon does.
fn carry_follow_cursor(
    cursor: Res<Cursor>,
    windows: Query<&Window>,
    camera: Single<(&Camera, &GlobalTransform), With<CameraController>>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    lift: Res<inventory::Lift>,
    inv: Res<inventory::Inventory>,
    unlocked: Res<UnlockedRooms>,
    time: Res<Time>,
    mut icon: ResMut<inventory::CarriedIcon>,
    mut carried: Query<(&mut CarriedByCursor, &RoomId, &mut Transform, tools::Parts), Without<DragGhost>>,
    mut ghosts: Query<(&mut Transform, &mut Visibility), With<DragGhost>>,
    mut ghost_sprites: Query<&mut Sprite, Or<(With<DragGhost>, With<GhostPart>)>>,
) {
    let Some((mut carry, room_id, mut transform, parts)) = cursor.carrying.and_then(|e| carried.get_mut(e).ok())
    else {
        if icon.item.is_some() {
            *icon = default();
        }
        return;
    };
    let stored = tools::stored(parts);
    icon.item = stored.map(|(item, _)| item);
    let Ok(window) = windows.single() else {
        return;
    };
    let (camera, camera_transform) = *camera;
    let Some(world) = cursor_world_position(window, camera, camera_transform) else {
        return;
    };
    // How fast it's being moved, smoothed over a few frames.
    let dt = time.delta_secs();
    if let (Some(last), true) = (carry.last, dt > 0.0) {
        carry.vel = carry.vel.lerp((world - last) / dt, 0.5);
    }
    carry.last = Some(world);
    let room = rooms.by_id.get(room_id).and_then(|e| room_q.get(*e).ok());
    let center = room.map_or(Vec2::ZERO, |r| r.center);
    let map = room.and_then(|r| images.get(&r.collision));
    let want = world - center + carry.grab_offset;
    let at = slide(transform.translation.truncate(), want, map);
    transform.translation = at.extend(CARRIED_Z);
    let apart = at.distance(want) > 1.5;
    // Can it go where the cursor is? Into the bag if there's room, or onto
    // the floor of an open room (its own included).
    let ok = if lift.hovered {
        icon.item.is_some_and(|item| inv.has_room(item))
    } else {
        let footprint = icon.item.and_then(tools::footprint).unwrap_or(&[Vec2::ZERO]);
        tools::floor_at(world + carry.grab_offset, footprint, &rooms, &room_q, &images, &unlocked).is_some()
    };
    icon.blocked = !ok;
    for (mut tf, mut vis) in &mut ghosts {
        tf.translation = (world + carry.grab_offset).extend(GHOST_Z);
        vis.set_if_neq(if apart && !lift.hovered { Visibility::Visible } else { Visibility::Hidden });
    }
    let tint = if ok { Color::WHITE.with_alpha(GHOST_ALPHA) } else { GHOST_NO };
    for mut sprite in &mut ghost_sprites {
        if sprite.color != tint {
            sprite.color = tint;
        }
    }
}

/// A part of a [`DragGhost`] (the food on a plate, the fish in a tank).
#[derive(Component)]
struct GhostPart;

/// Sets the dragged item down once the left button is up. Over the inventory
/// it goes in (onto its stack); over the floor of another open room it moves
/// there; otherwise it stays where it was dragged to. Checks "not pressed"
/// rather than "just released" so a release the window never saw (e.g. let go
/// outside it) still ends the drag.
fn carry_release(
    mouse: Res<ButtonInput<MouseButton>>,
    mut commands: Commands,
    mut cursor: ResMut<Cursor>,
    windows: Query<&Window>,
    camera: Single<(&Camera, &GlobalTransform), With<CameraController>>,
    rooms: Res<Rooms>,
    room_q: Query<&room::Room>,
    images: Res<Assets<Image>>,
    unlocked: Res<UnlockedRooms>,
    mut store: StoreParams,
    mut carried: Query<(&CarriedByCursor, &RoomId, &mut Transform, tools::Parts)>,
    ghosts: Query<Entity, With<DragGhost>>,
) {
    let Some(entity) = cursor.carrying else {
        return;
    };
    if mouse.pressed(MouseButton::Left) {
        return;
    }
    cursor.carrying = None;
    for ghost in &ghosts {
        commands.entity(ghost).despawn();
    }
    let Ok((carry, room_id, mut transform, parts)) = carried.get_mut(entity) else {
        return;
    };
    commands.entity(entity).remove::<(CarriedByCursor, habits::Flung)>();
    let screen = windows.single().ok().and_then(|w| w.cursor_position());
    let (camera, camera_transform) = *camera;
    let world = windows.single().ok().and_then(|w| cursor_world_position(w, camera, camera_transform));
    // A pile goes in as all its plates.
    let (item, count) = tools::stored(parts).unzip();
    let count = count.unwrap_or(1);

    // Into the inventory, onto its stack.
    if let (true, Some(item)) = (store.lift.hovered, item) {
        let on = store.slots.iter().find(|(_, h)| h.0).map(|(s, _)| s.0);
        if let Some(went) = store.inv.put(item, count, on) {
            if let (Some(from), true) = (screen, on != Some(went)) {
                store.flights.write(inventory::ItemFlight { item, from, slot: went });
            }
            commands.entity(entity).despawn();
            commands.spawn((AudioPlayer::new(store.assets.load("sfx/take.ogg")), PlaybackSettings::DESPAWN));
            return;
        }
        commands.spawn((AudioPlayer::new(store.assets.load("sfx/blocked.ogg")), PlaybackSettings::DESPAWN));
    }
    // Into another room, if it was let go over its floor.
    let footprint = item.and_then(tools::footprint).unwrap_or(&[Vec2::ZERO]);
    if let Some((room_e, room, local)) = world
        .map(|w| w + carry.grab_offset)
        .and_then(|w| tools::floor_at(w, footprint, &rooms, &room_q, &images, &unlocked))
        .filter(|(_, r, _)| r.id != *room_id)
    {
        commands.entity(entity).insert((ChildOf(room_e), room.id, Transform { translation: local.extend(carry.ground_z), ..*transform }));
        return;
    }
    transform.translation.z = carry.ground_z;
    // Remains let go at speed fly on, bouncing off the floor and walls.
    if let (Some(inventory::Item::Remains(..)), true) = (item, carry.vel.length() > habits::FLING_SPEED) {
        commands.entity(entity).insert(habits::Flung::new(transform.translation.truncate(), carry.vel));
    }
}

/// What putting a dragged item into the inventory needs.
#[derive(bevy::ecs::system::SystemParam)]
struct StoreParams<'w, 's> {
    lift: Res<'w, inventory::Lift>,
    inv: ResMut<'w, inventory::Inventory>,
    slots: Query<'w, 's, (&'static inventory::Slot, &'static bevy::picking::hover::Hovered)>,
    flights: MessageWriter<'w, inventory::ItemFlight>,
    assets: Res<'w, AssetServer>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

    /// A 40x40 collision map whose floor is the square |x|, |y| <= 10
    /// (room-local).
    fn square_floor() -> Image {
        let mut map = Image::new_fill(
            Extent3d { width: 40, height: 40, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[255, 0, 0, 0],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::all(),
        );
        for y in 10..31 {
            for x in 10..31 {
                map.set_color_at(x, y, Color::WHITE).unwrap();
            }
        }
        map
    }

    #[test]
    fn dragged_items_go_where_the_floor_lets_them() {
        let map = square_floor();
        // Straight there across open floor.
        assert_eq!(slide(Vec2::ZERO, Vec2::new(5.0, -3.0), Some(&map)), Vec2::new(5.0, -3.0));
        // Out past the right wall: held at the wall, level with the cursor.
        let at = slide(Vec2::ZERO, Vec2::new(40.0, 4.0), Some(&map));
        assert!((at.x - 10.0).abs() <= 1.0 && (at.y - 4.0).abs() <= 1.0, "{at}");
        // Then dragged up beyond the corner: slides along the wall into it.
        let at = slide(at, Vec2::new(40.0, 40.0), Some(&map));
        assert!((at.x - 10.0).abs() <= 1.0 && (at.y - 10.0).abs() <= 1.0, "{at}");
        // No map yet: anywhere.
        assert_eq!(slide(Vec2::ZERO, Vec2::new(99.0, 0.0), None), Vec2::new(99.0, 0.0));
    }

    #[test]
    fn things_in_walls_step_onto_the_nearest_floor() {
        let map = square_floor();
        assert_eq!(nearest_walkable(Vec2::new(3.0, 3.0), &map), Some(Vec2::new(3.0, 3.0)));
        let out = nearest_walkable(Vec2::new(0.0, 15.0), &map).unwrap();
        assert!(is_walkable(out, &map) && (out.y - 10.0).abs() <= 1.0 && out.x == 0.0, "{out}");
    }
}
