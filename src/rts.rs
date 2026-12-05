use std::fmt::Debug;
use bevy::prelude::*;

pub struct RtsPlugin;

impl Plugin for RtsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RtsController>()
            .add_systems(Update, add_indicators)
            .add_observer(select_on_press);
    }
}

/// Tracks the player's current RTS selection.
#[derive(Resource, Default, Debug)]
pub struct RtsController {
    pub selected_entity: Option<Entity>,
}

/// Marker for entities the player can click to select.
#[derive(Component)]
pub struct Selectable;

/// Marker placed on the entity that is currently selected.
#[derive(Component)]
pub struct RtsSelected;

/// Marker on the selection-ring sprite parented to a selected entity.
#[derive(Component)]
pub struct SelectionIndicator;

/// Clears the selection (e.g. when the selected pet is thrown away).
pub fn deselect(
    commands: &mut Commands,
    controller: &mut RtsController,
    children: &Query<&Children>,
    indicators: &Query<(), With<SelectionIndicator>>,
) {
    if let Some(prev) = controller.selected_entity.take() {
        if let Ok(mut e) = commands.get_entity(prev) {
            e.remove::<RtsSelected>();
        }
        if let Ok(kids) = children.get(prev) {
            for child in kids.iter() {
                if indicators.contains(child) {
                    commands.entity(child).despawn();
                }
            }
        }
    }
}
pub fn add_indicators(
    mut commands: Commands,
    assets: Res<AssetServer>,
    selection: Query<Entity, Added<RtsSelected>>,
) {
    for entity in selection.iter() {
        let indicator = commands
            .spawn((
                Sprite {
                    image: assets.load("ui/indicator.png"),
                    ..Default::default()
                },
                // On the floor, the ring framing its feet.
                Transform::from_xyz(0.0, 0.0, -0.1),
                crate::depth::FloorDecal,
                SelectionIndicator,
            ))
            .id();
        commands.entity(entity).add_child(indicator);
    }
}
pub fn recolor_on<E: Debug + Clone + Reflect + EntityEvent>(color: Color) -> impl Fn(On<E>, Query<&mut Sprite>) {
    move |ev, mut sprites| {
        let Ok(mut sprite) = sprites.get_mut(ev.event_target()) else {
            return;
        };
        sprite.color = color;
    }
}

/// Left-click selects the clicked [`Selectable`], deselecting any previous
/// selection and despawning its indicator. Non-primary buttons and
/// non-selectable targets are ignored so the current selection sticks.
fn select_on_press(
    press: On<PointerPress>,
    mut commands: Commands,
    mut controller: ResMut<RtsController>,
    selectable: Query<(), With<Selectable>>,
    children: Query<&Children>,
    indicators: Query<(), With<SelectionIndicator>>,
    tool: Option<Res<crate::inventory::Tool>>,
) {
    // Selecting is the hand's job; other tools act on what they click.
    if press.button != PointerButton::Primary || tool.is_some_and(|t| !t.is_hand()) {
        return;
    }
    let target = press.entity;
    if !selectable.contains(target) || controller.selected_entity == Some(target) {
        return;
    }
    if let Some(prev) = controller.selected_entity {
        commands.entity(prev).remove::<RtsSelected>();
        if let Ok(kids) = children.get(prev) {
            for child in kids.iter() {
                if indicators.contains(child) {
                    commands.entity(child).despawn();
                }
            }
        }
    }
    controller.selected_entity = Some(target);
    commands.entity(target).insert(RtsSelected);
}


pub struct Grab(Entity);
pub struct Grabbed(Entity);
pub struct Attack {
    pub target: Entity,
    pub value: f32,
}
pub struct Use {
    source: Entity,
    target: Entity,
}

// pub trait Span {
//     fn in_bounds(&self, transform: Transform, entity: Entity) -> Option<Entity>;
//     fn all_inside(&self, targets: &[(Entity, Transform)]) -> Option<Entity>;
// }
// pub struct Region<T: Span> {
//     pub contents: Vec<Entity>,
//     pub area: T,
// }
pub struct Region {
    pub contents: Vec<Entity>,
    pub area: Rect,
}
impl Region {
    pub fn in_bounds(&self, transform: Transform) -> bool {
        self.area.contains(transform.translation.truncate())
    }
}
pub struct RegionEntry(Vec<Entity>);
pub struct RegionExit(Vec<Entity>);

/// Marker struct for entities controllable by RtsController
#[derive(Component)]
pub struct NavigationDestination(pub Option<Vec2>);

pub enum Action {
    Idle,
    Moving,
    Using,
}

#[derive(Event)]
pub struct MoveCommand {
    destination: Vec2,
    entity: Entity,
}
