use std::fmt::Debug;
use bevy::prelude::*;

pub struct RtsPlugin;

impl Plugin for RtsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, add_indicators);
    }
}

pub struct Rooms {
    pub rooms: Vec<(RoomId, Vec<Entity>)>,
}
pub struct RoomId(u32);

/// Marker struct for entities selected by the user
#[derive(Component)]
pub struct RtsSelected(Entity);
pub fn add_indicators(
    mut commands: Commands,
    assets: Res<AssetServer>,
    selection: Query<Entity, Added<RtsSelected>>,
) {
    for entity in selection.iter() {
        let indicator = commands.spawn(Sprite {
            image: assets.load("assets/indicator.png"),
            ..Default::default()
        }).id();
        commands.entity(entity).add_child(indicator);
    }
}
pub fn recolor_on<E: Debug + Clone + Reflect + EntityEvent>(color: Color) -> impl Fn(Trigger<E>, Query<&mut Sprite>) {
    move |ev, mut sprites| {
        let Ok(mut sprite) = sprites.get_mut(ev.target()) else {
            return;
        };
        sprite.color = color;
    }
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
