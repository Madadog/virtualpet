//! The shop, through the start room's right-hand door: a shelf of eight spots
//! along its back wall, some stocked, each with a price tag. Clicking a
//! stocked spot buys one for [`Gold`] and puts it in the [`Inventory`]; stock
//! never runs out. Hovering a spot says what it is, what it costs and how
//! many you have.

use bevy::asset::RenderAssetUsages;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::gold::{COIN_GLYPH, CoinArt, DIGITS, Gold, burst};
use crate::gear::{Gear, GearKind, GearSlot};
use crate::inventory::{Inventory, Item};
use crate::room::{RoomId, Rooms};
use crate::roomgen::{RoomShape, RoomStyle, WallPattern};

/// What the eight spots hold, left to right along the top row then the
/// bottom; `None` is an empty spot.
pub const STOCK: [Option<Item>; SPOTS] = [
    Some(Item::Food),
    Some(Item::Treadmill),
    Some(Item::Feeder),
    Some(Item::Wall),
    Some(Item::Gear(Gear { kind: GearKind::Cap, tier: 1 })),
    Some(Item::Gear(Gear { kind: GearKind::Dagger, tier: 1 })),
    Some(Item::Gear(Gear { kind: GearKind::Sling, tier: 1 })),
    Some(Item::Gear(Gear { kind: GearKind::Mail, tier: 1 })),
];
pub const SPOTS: usize = SHELF_COLS * SHELF_ROWS;

/// The shelf art (`obj/shop_shelf.png`): cubbies `CUBBY` px inside, with
/// boards `BOARD` px thick between and around them.
const SHELF_COLS: usize = 4;
const SHELF_ROWS: usize = 2;
const CUBBY: UVec2 = UVec2::new(30, 26);
const BOARD: u32 = 3;
const SHELF_SIZE: UVec2 = UVec2::new(
    SHELF_COLS as u32 * CUBBY.x + (SHELF_COLS as u32 + 1) * BOARD,
    SHELF_ROWS as u32 * CUBBY.y + (SHELF_ROWS as u32 + 1) * BOARD,
);
/// Draw order in the room: the shelf just in front of the back wall, then
/// what's on it, then the tags hanging off its boards.
const SHELF_Z: f32 = 0.2;
const ITEM_Z: f32 = 0.3;
const TAG_Z: f32 = 0.35;
/// A hovered cubby's glow.
const SPOT_GLOW: Color = Color::srgba(1.0, 0.95, 0.8, 0.18);

const TIP_BG: Color = Color::srgba(0.16, 0.12, 0.08, 0.92);
const TIP_BORDER: Color = Color::srgb(0.55, 0.42, 0.2);
const TIP_NAME: Color = Color::srgb(1.0, 0.86, 0.3);
const TIP_TEXT: Color = Color::srgb(0.93, 0.9, 0.85);
const TIP_OK: Color = Color::srgb(0.55, 0.95, 0.5);
const TIP_NO: Color = Color::srgb(1.0, 0.45, 0.4);

/// The price of one, in gold.
pub fn price(item: Item) -> u32 {
    match item {
        Item::Food => 5,
        Item::Treadmill => 100,
        Item::Feeder => 500,
        Item::Wall => 500,
        Item::Plate => 2,
        Item::FishTank => 150,
        Item::Gear(g) => match g.kind.slot() {
            GearSlot::Hat => 30,
            GearSlot::Melee => 40,
            GearSlot::Ranged => 60,
            GearSlot::Armour => 80,
        },
        Item::Hand | Item::Trash | Item::Shard | Item::Remains(..) => 0,
    }
}

/// The shop's room: warm wallpaper and a wooden floor, tall enough for the
/// shelf.
pub fn shop_shape() -> RoomShape {
    RoomShape::new(
        180,
        96,
        40,
        RoomStyle {
            wall: [246, 232, 212],
            floor: [196, 168, 136],
            line: [170, 142, 112],
            pattern: WallPattern::Stripes(8),
            wainscot: true,
        },
    )
}

pub struct ShopPlugin;

impl Plugin for ShopPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_tooltip)
            .add_systems(Update, (draw_price_tags, glow_hovered_spots, update_tooltip))
            .add_observer(buy_on_press);
    }
}

/// One of the shelf's spots, filling its cubby. A stocked one shows its item
/// (a child sprite) and can be clicked to buy it.
#[derive(Component)]
pub struct ShopSpot {
    pub index: usize,
    pub item: Option<Item>,
}

/// A price tag hanging off the shelf; its image is drawn once by
/// [`draw_price_tags`].
#[derive(Component)]
struct PriceTag(u32);

/// A purchase refused just now (seconds left of the tooltip's red flash).
#[derive(Resource, Default)]
struct Refused(f32);

/// Puts up the shelf, its stock and their price tags (a [`crate::room::RoomDef`]
/// `decorate` hook).
pub fn decorate_shop(commands: &mut Commands, assets: &AssetServer, room: Entity, id: RoomId) {
    let shape = shop_shape();
    let size = shape.size();
    // Centred on the back wall, standing on the floor.
    let left = (size.x - SHELF_SIZE.x) as i32 / 2;
    let top = shape.wall_height as i32 - SHELF_SIZE.y as i32;
    commands.spawn((
        Sprite::from_image(assets.load("obj/shop_shelf.png")),
        Transform::from_translation(shape.sprite_center(left, top, SHELF_SIZE).extend(SHELF_Z)),
        Pickable::IGNORE,
        ChildOf(room),
    ));
    for (index, item) in STOCK.into_iter().enumerate() {
        let (row, col) = ((index / SHELF_COLS) as i32, (index % SHELF_COLS) as i32);
        // The cubby's inside, in room image pixels.
        let cx = left + BOARD as i32 + col * (CUBBY.x + BOARD) as i32;
        let cy = top + BOARD as i32 + row * (CUBBY.y + BOARD) as i32;
        let floor = cy + CUBBY.y as i32; // the board the item stands on
        let cubby = shape.sprite_center(cx, cy, CUBBY);
        // The spot covers its whole cubby, so a click anywhere in it counts
        // (a colour-only sprite is picked across its whole area); it's clear
        // until hovered.
        let mut spot = commands.spawn((
            Sprite { color: Color::NONE, custom_size: Some(CUBBY.as_vec2()), ..default() },
            Transform::from_translation(cubby.extend(ITEM_Z)),
            ShopSpot { index, item },
            id,
            ChildOf(room),
        ));
        let Some(item) = item else {
            spot.insert(Pickable::IGNORE);
            continue;
        };
        let art = item.icon();
        let icon = art.size.as_uvec2();
        let at = shape.sprite_center(cx + (CUBBY.x - icon.x) as i32 / 2, floor - icon.y as i32, icon);
        spot.insert((Pickable::default(), Hovered::default())).with_child((
            Sprite { image: assets.load(art.path), rect: art.rect, ..default() },
            Transform::from_translation((at - cubby).extend(0.01)),
            Pickable::IGNORE,
        ));
        let cost = price(item);
        let tag = tag_size(cost);
        let at = shape.sprite_center(cx + (CUBBY.x - tag.x) as i32 / 2, floor - 1, tag);
        commands.spawn((
            Sprite::default(),
            Transform::from_translation(at.extend(TAG_Z)),
            Pickable::IGNORE,
            PriceTag(cost),
            ChildOf(room),
        ));
    }
}

/// Lights up the cubby under the cursor.
fn glow_hovered_spots(mut spots: Query<(&Hovered, &mut Sprite), With<ShopSpot>>) {
    for (hovered, mut sprite) in &mut spots {
        let want = if hovered.0 { SPOT_GLOW } else { Color::NONE };
        if sprite.color != want {
            sprite.color = want;
        }
    }
}

fn draw_price_tags(mut images: ResMut<Assets<Image>>, mut tags: Query<(&PriceTag, &mut Sprite), Added<PriceTag>>) {
    for (tag, mut sprite) in &mut tags {
        sprite.image = images.add(price_tag_image(tag.0));
    }
}

/// Size of a price tag: a coin, a gap and the digits (3px wide, 1px apart),
/// in a 1px border with 1px of paper around them.
fn tag_size(price: u32) -> UVec2 {
    let digits = price.to_string().len() as u32;
    let content = UVec2::new(5 + 1 + digits * 4 - 1, 5);
    content + UVec2::splat(4)
}

/// A paper tag with a coin and the price in dark digits.
fn price_tag_image(price: u32) -> Image {
    let size = tag_size(price);
    let (w, h) = (size.x as usize, size.y as usize);
    let mut px = vec![[0u8; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
            px[y * w + x] = if edge { [120, 96, 64, 255] } else { [252, 244, 222, 255] };
        }
    }
    let (ox, oy) = (2, (h - 5) / 2);
    for (y, row) in COIN_GLYPH.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            let color = match c {
                'o' => [196, 128, 24, 255],
                '#' => [250, 196, 52, 255],
                '*' => [255, 246, 196, 255],
                _ => continue,
            };
            px[(oy + y) * w + ox + x] = color;
        }
    }
    for (i, d) in price.to_string().bytes().enumerate() {
        let glyph = DIGITS[(d - b'0') as usize];
        for (y, row) in glyph.iter().enumerate() {
            for (x, c) in row.bytes().enumerate() {
                if c == b'#' {
                    px[(oy + y) * w + ox + 6 + i * 4 + x] = [70, 46, 30, 255];
                }
            }
        }
    }
    Image::new(
        Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        px.concat(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::all(),
    )
}

/// Why a purchase can't be made, if it can't.
fn blocker(item: Item, gold: f32, inv: &Inventory) -> Option<String> {
    let cost = price(item);
    if gold < cost as f32 {
        let short = cost - gold.max(0.0).floor() as u32;
        return Some(format!("Need {short} more gold"));
    }
    let fits = inv.slots.iter().any(|s| s.is_none() || s.is_some_and(|s| s.item == item && item.counted()));
    if !fits {
        return Some("No room in your inventory".into());
    }
    None
}

/// Buys one of a stocked spot's item, in the focused room.
fn buy_on_press(
    press: On<PointerPress>,
    mut commands: Commands,
    spots: Query<(&ShopSpot, &RoomId, &GlobalTransform)>,
    rooms: Res<Rooms>,
    mut gold: ResMut<Gold>,
    mut inv: ResMut<Inventory>,
    mut refused: ResMut<Refused>,
    assets: Res<AssetServer>,
    art: Res<CoinArt>,
    mut flights: MessageWriter<crate::inventory::ItemFlight>,
    windows: Query<&Window>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let Ok((spot, room, tf)) = spots.get(press.entity) else {
        return;
    };
    let Some(item) = spot.item else {
        return;
    };
    if *room != rooms.current {
        return;
    }
    if blocker(item, gold.0, &inv).is_some() {
        refused.0 = 0.5;
        play(&mut commands, &assets, "sfx/denied.ogg");
        return;
    }
    gold.0 -= price(item) as f32;
    // It flies off the shelf into its slot.
    if let (Some(slot), Some(from)) = (inv.put(item, 1, None), windows.single().ok().and_then(|w| w.cursor_position())) {
        flights.write(crate::inventory::ItemFlight { item, from, slot });
    }
    burst(&mut commands, &art, tf.translation().truncate(), 0.5);
    play(&mut commands, &assets, "sfx/confirm.ogg");
    info!("bought a {}", item.name());
}

fn play(commands: &mut Commands, assets: &AssetServer, sound: &'static str) {
    commands.spawn((AudioPlayer::new(assets.load(sound)), PlaybackSettings::DESPAWN));
}

#[derive(Component)]
struct ShopTip;
#[derive(Component)]
struct ShopTipName;
#[derive(Component)]
struct ShopTipLine;
#[derive(Component)]
struct ShopTipStatus;

fn setup_tooltip(mut commands: Commands, assets: Res<AssetServer>) {
    commands.init_resource::<Refused>();
    let font = TextFont {
        font: assets.load("fonts/unifont-16.0.03.otf").into(),
        font_size: FontSize::Px(16.0),
        ..default()
    };
    commands.spawn((
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Column,
            padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
            border: UiRect::all(Val::Px(2.0)),
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(TIP_BG),
        BorderColor::all(TIP_BORDER),
        GlobalZIndex(12),
        Pickable::IGNORE,
        ShopTip,
        children![
            (Text::default(), font.clone(), TextColor(TIP_NAME), Pickable::IGNORE, ShopTipName),
            (Text::default(), font.clone(), TextColor(TIP_TEXT), Pickable::IGNORE, ShopTipLine),
            (Text::default(), font, TextColor(TIP_OK), Pickable::IGNORE, ShopTipStatus),
        ],
    ));
}

#[allow(clippy::type_complexity)]
fn update_tooltip(
    ui: Res<UiScale>,
    time: Res<Time>,
    mut refused: ResMut<Refused>,
    rooms: Res<Rooms>,
    gold: Res<Gold>,
    inv: Res<Inventory>,
    windows: Query<&Window>,
    spots: Query<(&ShopSpot, &RoomId, &Hovered)>,
    mut tip: Query<(&mut Node, &ComputedNode), With<ShopTip>>,
    mut name: Query<&mut Text, (With<ShopTipName>, Without<ShopTipLine>, Without<ShopTipStatus>)>,
    mut line: Query<&mut Text, (With<ShopTipLine>, Without<ShopTipName>, Without<ShopTipStatus>)>,
    mut status: Query<(&mut Text, &mut TextColor), (With<ShopTipStatus>, Without<ShopTipName>, Without<ShopTipLine>)>,
) {
    refused.0 = (refused.0 - time.delta_secs()).max(0.0);
    let Ok((mut node, computed)) = tip.single_mut() else {
        return;
    };
    let hovered = spots.iter().find(|(s, room, h)| h.0 && s.item.is_some() && **room == rooms.current);
    // In the UI's units (see `UiScale`), as the tooltip's placed in them.
    let cursor = windows.single().ok().and_then(|w| w.cursor_position().map(|c| (c / ui.0, w.size() / ui.0)));
    let (Some((spot, ..)), Some((cursor, window))) = (hovered, cursor) else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let item = spot.item.unwrap();
    for mut t in &mut name {
        t.set_if_neq(Text::new(item.name()));
    }
    for mut t in &mut line {
        let about = match item.gear() {
            Some(g) => format!("{} gold · {}", price(item), g.describe()),
            None => format!("{} gold each · you have {}", price(item), inv.count(item)),
        };
        t.set_if_neq(Text::new(about));
    }
    let (text, color) = match blocker(item, gold.0, &inv) {
        Some(why) => (why, TIP_NO),
        None if refused.0 > 0.0 => ("Click to buy".into(), TIP_NO),
        None => ("Click to buy".into(), TIP_OK),
    };
    for (mut t, mut c) in &mut status {
        t.set_if_neq(Text::new(text.clone()));
        c.set_if_neq(TextColor(color));
    }
    let size = computed.size() * computed.inverse_scale_factor();
    let pos = crate::tooltip::place(cursor, size, window);
    let shake = if refused.0 > 0.0 { (refused.0 * 60.0).sin() * 3.0 } else { 0.0 };
    node.display = Display::Flex;
    node.left = Val::Px((pos.x + shake).round());
    node.top = Val::Px(pos.y.round());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shop_has_eight_spots_and_sells_food_treadmills_and_feeders() {
        assert_eq!(STOCK.len(), 8);
        assert_eq!(price(Item::Food), 5);
        assert_eq!(price(Item::Treadmill), 100);
        assert_eq!(price(Item::Feeder), 500);
        assert_eq!(price(Item::Wall), 500);
        for item in [Item::Food, Item::Treadmill, Item::Feeder] {
            assert!(STOCK.contains(&Some(item)), "{item:?} isn't for sale");
        }
        assert_eq!(SHELF_SIZE, UVec2::new(135, 61), "shelf constants don't match the art");
    }

    #[test]
    fn purchases_need_gold_and_room() {
        let inv = Inventory::default();
        assert_eq!(blocker(Item::Food, 4.0, &inv).as_deref(), Some("Need 1 more gold"));
        assert_eq!(blocker(Item::Food, 5.0, &inv), None);
        let mut full = Inventory::default();
        for slot in &mut full.slots {
            slot.get_or_insert(crate::inventory::Stack { item: Item::Hand, count: 1 });
        }
        assert!(blocker(Item::Treadmill, 500.0, &full).is_some());
    }

    #[test]
    fn price_tags_fit_their_digits() {
        for p in [5, 100, 500] {
            let img = price_tag_image(p);
            assert_eq!(img.size(), tag_size(p));
        }
    }
}
