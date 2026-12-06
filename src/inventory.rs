//! The player's inventory: 8 hotbar slots along the bottom of the screen and
//! an 8x3 bag behind them.
//!
//! A grip bar runs along the very bottom of the screen, under the hotbar:
//! mousing over it lifts the hotbar to reveal the bag beneath, and it drops
//! back once the cursor leaves the panel. Any slot holds a tool (the hand, the trash can) or a stack of
//! counted items (food, treadmills). Click a slot, or press 1-8 for the
//! hotbar, to take what's in it in hand ([`Tool`]); an empty slot is an empty
//! hand, which works like the hand. Dragging a slot onto another swaps them,
//! or merges two stacks of the same item; dragging it anywhere else reports a
//! [`SlotDropped`] (gear dropped on a pet is put on, see [`crate::gear`]).

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::gear::Gear;
use crate::virtualpet::PetLook;

/// Slots in the hotbar, and rows of the same in the bag behind it.
pub const HOTBAR: usize = 8;
pub const BAG_ROWS: usize = 3;
pub const SLOTS: usize = HOTBAR * (1 + BAG_ROWS);

const PANEL_BG: Color = Color::srgba(0.18, 0.14, 0.08, 0.85);
const SLOT_BG: Color = Color::srgba(1.0, 1.0, 1.0, 0.08);
const SLOT_HOVER: Color = Color::srgba(1.0, 0.9, 0.6, 0.25);
const SLOT_ON: Color = Color::srgba(1.0, 0.8, 0.3, 0.55);
const BORDER_OFF: Color = Color::srgba(0.0, 0.0, 0.0, 0.0);
const BORDER_ON: Color = Color::srgb(1.0, 0.86, 0.3);
const KEY_TEXT: Color = Color::srgba(1.0, 0.92, 0.75, 0.7);
const COUNT_TEXT: Color = Color::srgb(1.0, 1.0, 1.0);
/// Side of a slot, in screen px; icons are drawn at 2x.
const SLOT: f32 = 44.0;
/// The most an icon can take up in a slot; bigger art is drawn at 1x.
const ICON_ROOM: f32 = SLOT - 4.0;
const GAP: f32 = 4.0;
const PAD: f32 = 6.0;
/// The grip bar between the hotbar and the bag.
const GRIP: f32 = 12.0;
const GRIP_BG: Color = Color::srgba(1.0, 0.9, 0.7, 0.12);
const GRIP_BG_HOT: Color = Color::srgba(1.0, 0.9, 0.7, 0.3);
const GRIP_PILL: Color = Color::srgba(1.0, 0.92, 0.75, 0.7);
/// How far the panel sinks below the screen when closed: everything under
/// the grip. The hotbar and the grip stay in view.
const BAG_HEIGHT: f32 = GAP + BAG_ROWS as f32 * SLOT + (BAG_ROWS - 1) as f32 * GAP + PAD;
/// The panel's lowest edge above the screen's bottom while it's open, and the
/// grip's while it's closed.
const OPEN_MARGIN: f32 = 6.0;
const CLOSED_MARGIN: f32 = 2.0;
/// The panel lifts and drops at this rate (fraction of the way per second).
const LIFT_SPEED: f32 = 10.0;
/// A press has to move this far (screen px) to start dragging a slot.
const DRAG_START: f32 = 5.0;
/// The held item's icon sits this far from the cursor's tip.
const CURSOR_ICON_OFFSET: Vec2 = Vec2::new(10.0, 12.0);

pub struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Inventory>()
            .init_resource::<Tool>()
            .init_resource::<SlotDrag>()
            .init_resource::<Lift>()
            .init_resource::<CarriedIcon>()
            .add_message::<SlotDropped>()
            .add_message::<ItemFlight>()
            .add_systems(Startup, setup_inventory)
            .add_systems(
                Update,
                (slot_keys.run_if(crate::menu::menu_closed), drag_slots, sync_tool, lift_panel, draw_slots, held_cursor, launch_flights, fly_items)
                    .chain()
                    .in_set(InventorySet),
            )
            .add_observer(slot_pressed);
    }
}

/// The inventory's systems, which keep [`Tool`] up to date; systems that act
/// on what's in hand run after it.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InventorySet;

/// Something just stored: its icon flies from `from` (screen px) to slot
/// `slot`, the way coins fly to the gold counter.
#[derive(Message, Clone, Copy, Debug)]
pub struct ItemFlight {
    pub item: Item,
    pub from: Vec2,
    pub slot: usize,
}

/// An icon on its way into a slot (see [`ItemFlight`]).
#[derive(Component)]
struct Flying {
    from: Vec2,
    slot: usize,
    age: f32,
}

/// How long a stored thing takes to reach its slot.
const FLIGHT_TIME: f32 = 0.45;

/// A slot dragged and let go somewhere other than another slot.
#[derive(Message, Clone, Copy, Debug)]
pub struct SlotDropped {
    pub slot: usize,
}

/// An item's picture: an image, or one cell of a sheet, and its size in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icon {
    pub path: &'static str,
    pub size: Vec2,
    pub rect: Option<Rect>,
}

impl Icon {
    pub fn new(path: &'static str, size: Vec2) -> Self {
        Self { path, size, rect: None }
    }

    /// Its size on screen: 2x, or 1x if that won't fit in a slot.
    pub fn shown(&self) -> Vec2 {
        if self.size.max_element() * 2.0 <= ICON_ROOM { self.size * 2.0 } else { self.size }
    }

    /// Points `image` at this icon, if it isn't already.
    pub fn apply(&self, image: &mut ImageNode, assets: &AssetServer) {
        let handle = assets.load(self.path);
        if image.image != handle {
            image.image = handle;
        }
        if image.rect != self.rect {
            image.rect = self.rect;
        }
    }
}

/// What a slot can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Item {
    /// Picks things up, drags them, selects pets.
    Hand,
    /// Throws pets and items away.
    Trash,
    /// A plate of food, put down on the floor.
    Food,
    /// A treadmill, put down on the floor.
    Treadmill,
    /// An empty plate.
    Plate,
    /// The fish tank, fish and all.
    FishTank,
    /// An automatic feeder (see [`crate::feeder`]).
    Feeder,
    /// A wall panel that pets can't walk through (see [`crate::barrier`]).
    Wall,
    /// A piece of a smashed plate.
    Shard,
    /// What's left of a pet: whose, and which remains they are (pets
    /// remember the remains they've seen, see [`crate::moods`]). Each takes a
    /// slot of its own.
    Remains(PetLook, u32),
    /// A weapon, armour or a hat for a pet to wear.
    Gear(Gear),
}

impl Item {
    pub fn icon(self) -> Icon {
        match self {
            Item::Hand => Icon::new("ui/tool_hand.png", Vec2::new(16.0, 16.0)),
            Item::Trash => Icon::new("ui/tool_trash.png", Vec2::new(16.0, 16.0)),
            Item::Food => Icon::new("ui/tool_food.png", Vec2::new(22.0, 14.0)),
            Item::Treadmill => Icon::new("ui/item_treadmill.png", Vec2::new(22.0, 16.0)),
            Item::Plate => Icon::new("obj/plate.png", Vec2::new(22.0, 14.0)),
            Item::FishTank => Icon::new("ui/item_fish_tank.png", Vec2::new(18.0, 20.0)),
            Item::Feeder => Icon::new("ui/item_feeder.png", Vec2::new(16.0, 22.0)),
            Item::Wall => Icon::new("ui/item_wall.png", Vec2::new(20.0, 14.0)),
            Item::Shard => Icon::new("obj/plate_shard_0.png", Vec2::new(8.0, 5.0)),
            Item::Remains(look, _) => match look {
                PetLook::Girl => Icon::new("ui/remains_girl.png", Vec2::new(27.0, 12.0)),
                PetLook::Bob => Icon::new("ui/remains_bob.png", Vec2::new(27.0, 12.0)),
                PetLook::Scruffy => Icon::new("ui/remains_scruffy.png", Vec2::new(28.0, 14.0)),
                PetLook::Retriever => Icon::new("ui/remains_retriever.png", Vec2::new(19.0, 14.0)),
            },
            Item::Gear(g) => g.icon(),
        }
    }

    pub fn name(self) -> String {
        match self {
            Item::Hand => "Hand".into(),
            Item::Trash => "Trash".into(),
            Item::Food => "Food".into(),
            Item::Treadmill => "Treadmill".into(),
            Item::Plate => "Empty plate".into(),
            Item::FishTank => "Fish tank".into(),
            Item::Feeder => "Automatic feeder".into(),
            Item::Wall => "Wall".into(),
            Item::Shard => "Broken plate".into(),
            Item::Remains(look, _) => format!("{}'s remains", crate::PET_NAMES[look.index()]),
            Item::Gear(g) => g.name(),
        }
    }

    pub fn gear(self) -> Option<Gear> {
        match self {
            Item::Gear(g) => Some(g),
            _ => None,
        }
    }

    /// Whether it's a thing (counted, and stacked with its like) rather than a
    /// tool kept for good.
    pub fn counted(self) -> bool {
        !matches!(self, Item::Hand | Item::Trash)
    }

    /// Whether more of it go on the same stack: remains don't.
    pub fn stacks(self) -> bool {
        self.counted() && !matches!(self, Item::Remains(..))
    }
}

/// A slot's contents: a tool (count 1) or a stack of a counted item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack {
    pub item: Item,
    pub count: u32,
}

/// The player's slots: `0..HOTBAR` are the hotbar, the rest the bag, row by
/// row. `selected` is the slot in hand.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inventory {
    pub slots: Vec<Option<Stack>>,
    pub selected: usize,
}

impl Default for Inventory {
    /// A new game: the hand, one plate of food and the trash can.
    fn default() -> Self {
        let mut inv = Inventory { slots: vec![None; SLOTS], selected: 0 };
        inv.slots[0] = Some(Stack { item: Item::Hand, count: 1 });
        inv.slots[1] = Some(Stack { item: Item::Food, count: 1 });
        inv.slots[2] = Some(Stack { item: Item::Trash, count: 1 });
        inv
    }
}

impl Inventory {
    /// What's in hand: the selected slot's item, or the hand when it's empty.
    pub fn held(&self) -> Item {
        self.slots.get(self.selected).copied().flatten().map_or(Item::Hand, |s| s.item)
    }

    /// How many of `item` there are, in all slots.
    pub fn count(&self, item: Item) -> u32 {
        self.slots.iter().flatten().filter(|s| s.item == item).map(|s| s.count).sum()
    }

    /// Adds `n` of a counted item: onto its stack if there is one, else into
    /// the first empty slot (hotbar first). False, and nothing added, if
    /// there's no room.
    pub fn add(&mut self, item: Item, n: u32) -> bool {
        self.put(item, n, None).is_some()
    }

    /// Adds `n` of `item` put down on slot `at`: onto its stack wherever that
    /// is (things of a kind always stack), else into `at` if that's empty,
    /// else into the first empty slot. The slot it went to, or `None` (and
    /// nothing added) if there's no room.
    pub fn put(&mut self, item: Item, n: u32, at: Option<usize>) -> Option<usize> {
        if item.stacks()
            && let Some(i) = self.slots.iter().position(|s| s.is_some_and(|s| s.item == item))
        {
            self.slots[i].as_mut().unwrap().count += n;
            return Some(i);
        }
        let i = at.filter(|&i| self.slots.get(i).is_some_and(Option::is_none)).or_else(|| self.slots.iter().position(Option::is_none))?;
        self.slots[i] = Some(Stack { item, count: n });
        Some(i)
    }

    /// Whether one more `item` would fit: onto its stack, or into a free slot.
    pub fn has_room(&self, item: Item) -> bool {
        (item.stacks() && self.count(item) > 0) || self.slots.iter().any(Option::is_none)
    }

    /// Takes one thing out of slot `i`, emptying it when it was the last.
    pub fn take_one(&mut self, i: usize) -> Option<Item> {
        let slot = self.slots.get_mut(i)?;
        let stack = slot.as_mut()?;
        let item = stack.item;
        if item.counted() {
            stack.count -= 1;
            if stack.count == 0 {
                *slot = None;
            }
        }
        Some(item)
    }

    /// Uses one of the counted item in the selected slot, emptying the slot
    /// when it was the last. False if the selected slot holds none.
    pub fn use_held(&mut self) -> bool {
        let Some(slot) = self.slots.get_mut(self.selected) else {
            return false;
        };
        match slot {
            Some(stack) if stack.item.counted() && stack.count > 0 => {
                stack.count -= 1;
                if stack.count == 0 {
                    *slot = None;
                }
                true
            }
            _ => false,
        }
    }

    /// Drops slot `from` onto slot `to`: merges two stacks of the same item,
    /// otherwise swaps them. The selection stays with what was selected.
    pub fn move_slot(&mut self, from: usize, to: usize) {
        if from == to || from >= self.slots.len() || to >= self.slots.len() {
            return;
        }
        match (self.slots[from], self.slots[to]) {
            (Some(a), Some(b)) if a.item == b.item && a.item.stacks() => {
                self.slots[to] = Some(Stack { item: a.item, count: a.count + b.count });
                self.slots[from] = None;
                if self.selected == from {
                    self.selected = to;
                }
            }
            _ => {
                self.slots.swap(from, to);
                if self.selected == from {
                    self.selected = to;
                } else if self.selected == to {
                    self.selected = from;
                }
            }
        }
    }

    /// Makes a loaded inventory sound: the right number of slots, the
    /// selection in range, no empty stacks.
    pub fn repair(&mut self) {
        self.slots.resize(SLOTS, None);
        for slot in &mut self.slots {
            if slot.is_some_and(|s| s.count == 0) {
                *slot = None;
            }
        }
        if self.selected >= SLOTS {
            self.selected = 0;
        }
    }
}

/// What the player has in hand, from the selected slot (see
/// [`Inventory::held`]).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tool(pub Item);

impl Default for Tool {
    fn default() -> Self {
        Tool(Item::Hand)
    }
}

impl Tool {
    /// Whether the plain hand is out (picking up, selecting, dragging).
    pub fn is_hand(&self) -> bool {
        self.0 == Item::Hand
    }
}

/// A slot of the inventory panel.
#[derive(Component)]
pub struct Slot(pub usize);
#[derive(Component)]
struct SlotIcon(usize);
#[derive(Component)]
struct SlotCount(usize);
/// The panel holding all the slots, which lifts to show the bag.
#[derive(Component)]
struct InventoryPanel;
/// The row the panel hangs from, moved to lift it.
#[derive(Component)]
struct PanelRow;
/// The grip bar that lifts the panel.
#[derive(Component)]
pub struct Grip;
/// The dragged slot's icon, following the cursor.
#[derive(Component)]
pub struct DragIcon;
/// The held item's icon, following the cursor.
#[derive(Component)]
struct HeldIcon;

/// A press on a slot, which becomes a drag once the cursor moves.
#[derive(Resource, Default)]
pub struct SlotDrag(Option<DragState>);

impl SlotDrag {
    /// The slot being dragged, once the press has become a drag.
    pub fn dragging(&self) -> Option<usize> {
        self.0.filter(|d| d.dragging).map(|d| d.from)
    }
}

#[derive(Clone, Copy)]
struct DragState {
    from: usize,
    start: Vec2,
    dragging: bool,
}

/// Whether the panel is open, and how far it is lifted: 0 shows just the
/// hotbar and the grip, 1 the whole bag.
#[derive(Resource, Default)]
pub struct Lift {
    pub open: bool,
    pub amount: f32,
    /// The cursor is on the panel (or its grip): something let go here goes
    /// into the inventory.
    pub hovered: bool,
}

/// Something from the world being dragged; over the inventory its icon is
/// shown at the cursor, since the panel covers the world, in red if it can't
/// go in.
#[derive(Resource, Default)]
pub struct CarriedIcon {
    pub item: Option<Item>,
    pub blocked: bool,
}

/// Red for a dragged thing over somewhere it can't go.
pub const BLOCKED_TINT: Color = Color::srgba(1.0, 0.35, 0.3, 0.8);

fn setup_inventory(mut commands: Commands, assets: Res<AssetServer>) {
    let font = TextFont {
        font: assets.load("fonts/unifont-16.0.03.otf").into(),
        font_size: FontSize::Px(16.0),
        ..default()
    };
    let row = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(CLOSED_MARGIN - BAG_HEIGHT),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            // The full-width row is just for centring; only the panel and its
            // slots take clicks.
            Pickable::IGNORE,
            PanelRow,
        ))
        .id();
    let panel = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(PAD)),
                row_gap: Val::Px(GAP),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(PANEL_BG),
            InventoryPanel,
            ChildOf(row),
        ))
        .id();
    for r in 0..=BAG_ROWS {
        if r == 1 {
            // The grip, between the hotbar and the bag.
            commands.spawn((
                Node {
                    height: Val::Px(GRIP),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..default()
                },
                BackgroundColor(GRIP_BG),
                Grip,
                ChildOf(panel),
                children![(
                    Node {
                        width: Val::Px(36.0),
                        height: Val::Px(4.0),
                        border_radius: BorderRadius::all(Val::Px(2.0)),
                        ..default()
                    },
                    BackgroundColor(GRIP_PILL),
                    Pickable::IGNORE,
                )],
            ));
        }
        let line = commands
            .spawn((
                Node { column_gap: Val::Px(GAP), ..default() },
                Pickable::IGNORE,
                ChildOf(panel),
            ))
            .id();
        for c in 0..HOTBAR {
            let i = r * HOTBAR + c;
            let slot = commands
                .spawn((
                    Node {
                        width: Val::Px(SLOT),
                        height: Val::Px(SLOT),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(2.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..default()
                    },
                    BackgroundColor(SLOT_BG),
                    BorderColor::all(BORDER_OFF),
                    Hovered::default(),
                    Slot(i),
                    ChildOf(line),
                ))
                .id();
            commands.spawn((
                ImageNode::default(),
                Node { display: Display::None, ..default() },
                Pickable::IGNORE,
                SlotIcon(i),
                ChildOf(slot),
            ));
            commands.spawn((
                Text::default(),
                font.clone(),
                TextColor(COUNT_TEXT),
                TextShadow::default(),
                Node { position_type: PositionType::Absolute, bottom: Val::Px(-2.0), right: Val::Px(2.0), ..default() },
                Pickable::IGNORE,
                SlotCount(i),
                ChildOf(slot),
            ));
            if r == 0 {
                commands.spawn((
                    Text::new(format!("{}", c + 1)),
                    font.clone(),
                    TextColor(KEY_TEXT),
                    Node { position_type: PositionType::Absolute, top: Val::Px(-2.0), left: Val::Px(2.0), ..default() },
                    Pickable::IGNORE,
                    ChildOf(slot),
                ));
            }
        }
    }
    for marker in [false, true] {
        let mut icon = commands.spawn((
            ImageNode::default(),
            Node { position_type: PositionType::Absolute, display: Display::None, ..default() },
            GlobalZIndex(30),
            Pickable::IGNORE,
        ));
        if marker {
            icon.insert(DragIcon);
        } else {
            icon.insert(HeldIcon);
        }
    }
}

const SLOT_KEYS: [KeyCode; HOTBAR] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
];

/// 1-8 take a hotbar slot in hand (Esc going back to the hand is `menu::esc`).
fn slot_keys(key: Res<ButtonInput<KeyCode>>, mut inv: ResMut<Inventory>) {
    for (i, k) in SLOT_KEYS.iter().enumerate() {
        if key.just_pressed(*k) {
            inv.selected = i;
        }
    }
}

fn slot_pressed(
    press: On<PointerPress>,
    slots: Query<&Slot>,
    windows: Query<&Window>,
    mut drag: ResMut<SlotDrag>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let (Ok(slot), Some(cursor)) = (slots.get(press.entity), windows.single().ok().and_then(|w| w.cursor_position()))
    else {
        return;
    };
    drag.0 = Some(DragState { from: slot.0, start: cursor, dragging: false });
}

/// Turns a press on a slot into a drag once the cursor moves, and drops it
/// on release: onto another slot moves it there; a press that never moved
/// takes the slot in hand.
fn drag_slots(
    ui: Res<UiScale>,
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window>,
    mut drag: ResMut<SlotDrag>,
    mut inv: ResMut<Inventory>,
    slots: Query<(&Slot, &Hovered)>,
    assets: Res<AssetServer>,
    mut icon: Query<(&mut ImageNode, &mut Node), With<DragIcon>>,
    mut dropped: MessageWriter<SlotDropped>,
) {
    let cursor = windows.single().ok().and_then(|w| w.cursor_position());
    let Ok((mut image, mut node)) = icon.single_mut() else {
        return;
    };
    let Some(state) = drag.0.as_mut() else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    // A release ends the press first, before any movement in the same frame
    // can turn a click into a drag.
    if !mouse.pressed(MouseButton::Left) {
        let state = drag.0.take().unwrap();
        node.display = Display::None;
        if state.dragging {
            if let Some((target, _)) = slots.iter().find(|(_, h)| h.0) {
                inv.move_slot(state.from, target.0);
            } else {
                dropped.write(SlotDropped { slot: state.from });
            }
        } else {
            inv.selected = state.from;
        }
        return;
    }
    if let Some(c) = cursor
        && !state.dragging
        && c.distance(state.start) >= DRAG_START
        && inv.slots[state.from].is_some()
    {
        state.dragging = true;
    }
    if let (true, Some(c), Some(stack)) = (state.dragging, cursor, inv.slots[state.from]) {
        let icon = stack.item.icon();
        icon.apply(&mut image, &assets);
        let size = icon.shown();
        node.display = Display::Flex;
        node.width = Val::Px(size.x);
        node.height = Val::Px(size.y);
        node.left = Val::Px(c.x / ui.0 - size.x / 2.0);
        node.top = Val::Px(c.y / ui.0 - size.y / 2.0);
    }
}

fn sync_tool(inv: Res<Inventory>, mut tool: ResMut<Tool>) {
    let held = Tool(inv.held());
    if *tool != held {
        *tool = held;
    }
}

/// Opens the panel when the cursor reaches the grip at the bottom of the
/// screen, keeps it open while the cursor is anywhere on it, and lifts or
/// drops it to match.
fn lift_panel(
    ui: Res<UiScale>,
    time: Res<Time>,
    windows: Query<&Window>,
    mut lift: ResMut<Lift>,
    panel: Query<(&ComputedNode, &UiGlobalTransform), With<InventoryPanel>>,
    mut grip: Query<(&ComputedNode, &UiGlobalTransform, &mut BackgroundColor), With<Grip>>,
    mut row: Query<&mut Node, With<PanelRow>>,
) {
    // In the UI's units (see `UiScale`), like the nodes it's checked against.
    let cursor = windows.single().ok().and_then(|w| w.cursor_position()).map(|c| c / ui.0);
    // Whether the cursor is within a node's width and from its top edge
    // down to the bottom of the window.
    let below_top = |node: &ComputedNode, tf: &UiGlobalTransform| {
        let scale = node.inverse_scale_factor();
        let (center, half) = (tf.translation * scale, node.size() * scale / 2.0);
        cursor.is_some_and(|c| (c.x - center.x).abs() <= half.x && c.y >= center.y - half.y)
    };
    let on_panel = panel.single().is_ok_and(|(n, tf)| below_top(n, tf));
    let Ok((grip_node, grip_tf, mut grip_bg)) = grip.single_mut() else {
        return;
    };
    let on_grip = below_top(grip_node, grip_tf);
    // A slot dragged up off the panel lets it drop, uncovering the floor to
    // put the thing down on.
    lift.open = if lift.open { on_panel } else { on_grip };
    lift.hovered = on_grip || on_panel;
    grip_bg.set_if_neq(BackgroundColor(if on_grip || lift.open { GRIP_BG_HOT } else { GRIP_BG }));

    let target = if lift.open { 1.0 } else { 0.0 };
    let t = (LIFT_SPEED * time.delta_secs()).min(1.0);
    lift.amount += (target - lift.amount) * t;
    if (lift.amount - target).abs() < 0.01 {
        lift.amount = target;
    }
    let closed = CLOSED_MARGIN - BAG_HEIGHT;
    let bottom = Val::Px((closed + (OPEN_MARGIN - closed) * lift.amount).round());
    if let Ok(mut node) = row.single_mut()
        && node.bottom != bottom
    {
        node.bottom = bottom;
    }
}

/// Keeps every slot's icon, count and highlight in step with the inventory.
fn draw_slots(
    inv: Res<Inventory>,
    drag: Res<SlotDrag>,
    assets: Res<AssetServer>,
    mut slots: Query<(&Slot, &Hovered, &mut BackgroundColor, &mut BorderColor)>,
    mut icons: Query<(&SlotIcon, &mut ImageNode, &mut Node)>,
    mut counts: Query<(&SlotCount, &mut Text)>,
) {
    let dragged = drag.0.filter(|d| d.dragging).map(|d| d.from);
    for (slot, hovered, mut bg, mut border) in &mut slots {
        let on = slot.0 == inv.selected;
        let want = if on {
            SLOT_ON
        } else if hovered.0 {
            SLOT_HOVER
        } else {
            SLOT_BG
        };
        bg.set_if_neq(BackgroundColor(want));
        border.set_if_neq(BorderColor::all(if on { BORDER_ON } else { BORDER_OFF }));
    }
    for (icon, mut image, mut node) in &mut icons {
        let stack = inv.slots.get(icon.0).copied().flatten();
        let Some(stack) = stack else {
            if node.display != Display::None {
                node.display = Display::None;
            }
            continue;
        };
        let art = stack.item.icon();
        art.apply(&mut image, &assets);
        let size = art.shown();
        // The slot being dragged shows faded where it was.
        let alpha = if dragged == Some(icon.0) { 0.35 } else { 1.0 };
        if image.color.alpha() != alpha {
            image.color = Color::WHITE.with_alpha(alpha);
        }
        let (w, h) = (Val::Px(size.x), Val::Px(size.y));
        if node.display != Display::Flex || node.width != w || node.height != h {
            node.display = Display::Flex;
            node.width = w;
            node.height = h;
        }
    }
    for (count, mut text) in &mut counts {
        let want = match inv.slots.get(count.0).copied().flatten() {
            Some(s) if s.item.stacks() => s.count.to_string(),
            _ => String::new(),
        };
        if text.0 != want {
            text.0 = want;
        }
    }
}

/// Shows the held item's icon by the cursor (none for the hand, or over the
/// inventory), or what's being dragged in from the world, over the
/// inventory.
fn held_cursor(
    ui: Res<UiScale>,
    tool: Res<Tool>,
    lift: Res<Lift>,
    drag: Res<SlotDrag>,
    carried: Res<CarriedIcon>,
    assets: Res<AssetServer>,
    windows: Query<&Window>,
    mut icon: Query<(&mut ImageNode, &mut Node), With<HeldIcon>>,
) {
    let Ok((mut image, mut node)) = icon.single_mut() else {
        return;
    };
    let cursor = windows.single().ok().and_then(|w| w.cursor_position());
    if let (Some(item), true, Some(c)) = (carried.item, lift.hovered, cursor) {
        let icon = item.icon();
        icon.apply(&mut image, &assets);
        let tint = if carried.blocked { BLOCKED_TINT } else { Color::WHITE };
        if image.color != tint {
            image.color = tint;
        }
        let size = icon.shown();
        node.width = Val::Px(size.x);
        node.height = Val::Px(size.y);
        node.display = Display::Flex;
        node.left = Val::Px(c.x / ui.0 - size.x / 2.0);
        node.top = Val::Px(c.y / ui.0 - size.y / 2.0);
        return;
    }
    let show = !tool.is_hand() && lift.amount == 0.0 && drag.0.is_none() && carried.item.is_none();
    if image.color != Color::WHITE {
        image.color = Color::WHITE;
    }
    let (Some(cursor), true) = (cursor, show) else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let icon = tool.0.icon();
    icon.apply(&mut image, &assets);
    let size = icon.shown();
    node.width = Val::Px(size.x);
    node.height = Val::Px(size.y);
    node.display = Display::Flex;
    node.left = Val::Px(cursor.x / ui.0 + CURSOR_ICON_OFFSET.x);
    node.top = Val::Px(cursor.y / ui.0 + CURSOR_ICON_OFFSET.y);
}

/// Sends off an icon for each [`ItemFlight`].
fn launch_flights(mut commands: Commands, assets: Res<AssetServer>, mut flights: MessageReader<ItemFlight>) {
    for flight in flights.read() {
        let icon = flight.item.icon();
        let size = icon.shown();
        let mut image = ImageNode::new(assets.load(icon.path));
        image.rect = icon.rect;
        commands.spawn((
            image,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Px(size.x),
                height: Val::Px(size.y),
                left: Val::Px(flight.from.x - size.x / 2.0),
                top: Val::Px(flight.from.y - size.y / 2.0),
                ..default()
            },
            GlobalZIndex(40),
            Pickable::IGNORE,
            Flying { from: flight.from, slot: flight.slot, age: 0.0 },
        ));
    }
}

/// Flies stored things into their slots along an arc, shrinking a little as
/// they land.
fn fly_items(
    ui: Res<UiScale>,
    mut commands: Commands,
    time: Res<Time>,
    slots: Query<(&Slot, &UiGlobalTransform, &ComputedNode)>,
    mut flying: Query<(Entity, &mut Flying, &mut Node, &ComputedNode)>,
) {
    for (e, mut f, mut node, computed) in &mut flying {
        f.age += time.delta_secs();
        let Some((_, tf, slot_node)) = slots.iter().find(|(s, _, _)| s.0 == f.slot) else {
            commands.entity(e).despawn();
            continue;
        };
        let to = tf.translation * slot_node.inverse_scale_factor();
        let t = (f.age / FLIGHT_TIME).min(1.0);
        let ease = t * t * (3.0 - 2.0 * t);
        let lift = (f.from.distance(to * ui.0) / ui.0 * 0.3).min(80.0) * (1.0 - (2.0 * t - 1.0).powi(2));
        // It set off from a point on the window; the slot's in the UI's units.
        let from = f.from / ui.0;
        let at = from.lerp(to, ease) - Vec2::Y * lift;
        let size = computed.size() * computed.inverse_scale_factor();
        node.left = Val::Px((at.x - size.x / 2.0).round());
        node.top = Val::Px((at.y - size.y / 2.0).round());
        if t >= 1.0 {
            commands.entity(e).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_of_a_kind_stack_wherever_they_are_put() {
        let mut inv = Inventory::default();
        // Onto the food already in slot 1, not the empty slot it was put on.
        assert_eq!(inv.put(Item::Food, 1, Some(12)), Some(1));
        assert_eq!(inv.count(Item::Food), 2);
        // Something new goes where it was put, if that's free...
        assert_eq!(inv.put(Item::FishTank, 1, Some(12)), Some(12));
        // ...or the first free slot if not.
        assert_eq!(inv.put(Item::Plate, 1, Some(0)), Some(3));
        let sword = Item::Gear(crate::gear::Gear { kind: crate::gear::GearKind::Sword, tier: 2 });
        inv.add(sword, 1);
        inv.add(sword, 1);
        assert_eq!(inv.count(sword), 2);
        assert_eq!(inv.slots.iter().flatten().filter(|s| s.item == sword).count(), 1);
        assert_eq!(inv.take_one(4), Some(sword));
        assert_eq!(inv.count(sword), 1);
        assert_eq!(inv.take_one(4), Some(sword));
        assert_eq!(inv.slots[4], None);
    }

    #[test]
    fn a_new_game_has_the_hand_one_food_and_the_trash() {
        let inv = Inventory::default();
        assert_eq!(inv.slots.len(), SLOTS);
        assert_eq!(inv.held(), Item::Hand);
        assert_eq!(inv.count(Item::Food), 1);
        assert_eq!(inv.count(Item::Trash), 1);
    }

    #[test]
    fn using_the_last_one_empties_the_slot() {
        let mut inv = Inventory::default();
        inv.selected = 1;
        assert_eq!(inv.held(), Item::Food);
        assert!(inv.use_held());
        assert_eq!(inv.slots[1], None);
        // An empty slot is an empty hand.
        assert_eq!(inv.held(), Item::Hand);
        assert!(!inv.use_held());
        // Tools aren't used up.
        inv.selected = 2;
        assert!(!inv.use_held());
        assert_eq!(inv.count(Item::Trash), 1);
    }

    #[test]
    fn bought_items_stack_or_take_a_free_slot() {
        let mut inv = Inventory::default();
        assert!(inv.add(Item::Food, 2));
        assert_eq!(inv.slots[1], Some(Stack { item: Item::Food, count: 3 }));
        assert!(inv.add(Item::Treadmill, 1));
        assert_eq!(inv.slots[3], Some(Stack { item: Item::Treadmill, count: 1 }));
        // Full up: nothing more fits.
        for slot in &mut inv.slots {
            slot.get_or_insert(Stack { item: Item::Trash, count: 1 });
        }
        assert!(inv.add(Item::Food, 1), "food still stacks");
        inv.slots[1] = Some(Stack { item: Item::Trash, count: 1 });
        assert!(!inv.add(Item::Food, 1));
    }

    #[test]
    fn dragging_swaps_or_merges_and_the_selection_follows() {
        let mut inv = Inventory::default();
        inv.selected = 1;
        inv.move_slot(1, 10);
        assert_eq!(inv.slots[1], None);
        assert_eq!(inv.slots[10].map(|s| s.item), Some(Item::Food));
        assert_eq!(inv.selected, 10);
        // Onto another tool: they swap.
        inv.move_slot(0, 2);
        assert_eq!(inv.slots[0].map(|s| s.item), Some(Item::Trash));
        assert_eq!(inv.slots[2].map(|s| s.item), Some(Item::Hand));
        // Two stacks of food merge.
        inv.slots[5] = Some(Stack { item: Item::Food, count: 4 });
        inv.move_slot(5, 10);
        assert_eq!(inv.slots[5], None);
        assert_eq!(inv.slots[10], Some(Stack { item: Item::Food, count: 5 }));
    }

    #[test]
    fn inventories_round_trip_and_repair() {
        let mut inv = Inventory::default();
        inv.add(Item::Treadmill, 2);
        let text = ron::to_string(&inv).unwrap();
        let back: Inventory = ron::from_str(&text).unwrap();
        assert_eq!(inv, back);
        let mut short = Inventory { slots: vec![Some(Stack { item: Item::Food, count: 0 })], selected: 99 };
        short.repair();
        assert_eq!(short.slots.len(), SLOTS);
        assert_eq!(short.slots[0], None);
        assert_eq!(short.selected, 0);
    }
}
