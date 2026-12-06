//! Gold: coins that treadmills shoot out, the cursor magnet that pulls them
//! in, and the HUD widget that sucks collected coins up.
//!
//! A treadmill in use builds up gold ([`Treadmill::pending`]); every
//! [`COIN_VALUE`] of it is fired off the back of the belt as a [`Coin`]. A loose
//! coin lives in its room's local space with a fake height above the floor, so
//! it can arc, bounce and slide to a stop on walkable floor while its shadow
//! stays on the ground. When the cursor comes near, the coin is pulled toward
//! it, accelerating, and is collected on contact: a golden flash and sparkles
//! burst at the cursor, then the coin leaves its room and flies along a curve
//! into the HUD's coin icon, speeding up and shrinking as it goes, trailing
//! sparkles. Only when it arrives is its value added to [`Gold`], and the widget
//! pulses and glows.
//!
//! The cursor and the widget are read through the [`PointerWorld`] and
//! [`GoldWidgetTarget`] resources (both in world space), so the coin logic
//! itself is testable without a window.

use std::f32::consts::PI;

use bevy::prelude::*;

use crate::behavior::Treadmill;
use crate::room::{RoomId, Rooms};
use crate::{CarriedByCursor, can_drop, room_center};

/// Gold in one coin (a treadmill makes [`crate::behavior::GOLD_PER_SEC`]).
pub const COIN_VALUE: f32 = 5.0;
/// Where a coin leaves the treadmill, relative to the runner's spot: the back
/// roller, just above the belt.
const LAUNCH_OFFSET: Vec2 = Vec2::new(-27.0, 0.0);
const LAUNCH_HEIGHT: f32 = 4.0;
/// Fake-3D physics of loose coins (px, px/s, px/s²).
const GRAVITY: f32 = 420.0;
/// Fraction of vertical speed kept on a bounce, and of floor speed per bounce.
const BOUNCE: f32 = 0.45;
const BOUNCE_SLOWDOWN: f32 = 0.7;
/// Below this impact speed a coin stops bouncing.
const BOUNCE_MIN: f32 = 25.0;
/// Rate at which a coin sliding on the floor slows down (1/s).
const FRICTION: f32 = 5.0;
/// The cursor attracts coins within this distance (world units), lets go of
/// them beyond `MAGNET_RADIUS * MAGNET_RELEASE`, and collects them within
/// `COLLECT_RADIUS`.
const MAGNET_RADIUS: f32 = 36.0;
const MAGNET_RELEASE: f32 = 1.5;
const COLLECT_RADIUS: f32 = 4.0;
/// Pull speed of the magnet: starting speed and acceleration.
const PULL_START: f32 = 30.0;
const PULL_ACCEL: f32 = 900.0;
/// Seconds a collected coin takes to reach the HUD widget.
const FLIGHT_SECS: f32 = 0.55;
/// Seconds between trail sparkles of a flying coin.
const TRAIL_EVERY: f32 = 0.03;
/// Layers: loose coins are drawn by where they are on the floor (see
/// [`crate::depth`]); collected coins fly above everything in the world
/// (including other rooms' dim overlays).
fn coin_z(coin: &Coin) -> f32 {
    crate::depth::sort_z(coin.ground.y)
}
const FLY_Z: f32 = 200.0;
/// Colour of the collection flash.
const FLASH: Color = Color::srgb(1.0, 0.78, 0.15);
/// Seconds per spin frame, while loose and while moving fast.
const SPIN_SECS: f32 = 0.12;
const FAST_SPIN_SECS: f32 = 0.05;
/// The spin cycle through `obj/coin_<n>.png`: face, turning, edge, turning.
const SPIN_ORDER: [usize; 6] = [0, 1, 2, 3, 2, 1];

pub struct GoldPlugin;

impl Plugin for GoldPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Gold>()
            .init_resource::<PointerWorld>()
            .init_resource::<GoldWidgetTarget>()
            .init_resource::<HudPulse>()
            .insert_resource(CoinRng::new(0x5EED_C01D))
            .add_systems(Startup, (load_coin_art, setup_hud))
            .add_systems(
                Update,
                (
                    (track_pointer, track_widget),
                    emit_coins,
                    coin_physics,
                    coin_magnet,
                    place_coins,
                    coin_flight,
                    spin_coins,
                    fade_glows,
                    (hud_pulse, update_hud, update_readouts),
                )
                    .chain(),
            );
    }
}

/// The player's currency. Only counts coins that have reached the HUD.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct Gold(pub f32);

/// The cursor in world space, if it is over the window.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct PointerWorld(pub Option<Vec2>);

/// The HUD coin icon in world space: where collected coins fly to.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct GoldWidgetTarget(pub Option<Vec2>);

/// 1 when a coin has just landed in the widget, easing back to 0.
#[derive(Resource, Default)]
struct HudPulse(f32);

/// Coin, shadow and sparkle images (default handles in tests).
#[derive(Resource, Default, Clone)]
pub struct CoinArt {
    pub frames: Vec<Handle<Image>>,
    pub shadow: Handle<Image>,
    pub sparkle: Handle<Image>,
    pub glow: Handle<Image>,
}

/// A small deterministic RNG (xorshift) for coin launches and sparkles, so
/// scenario runs are repeatable.
#[derive(Resource)]
pub struct CoinRng(u64);

impl CoinRng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    fn next_f32(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 40) as f32 / (1u64 << 24) as f32
    }
    pub(crate) fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }
}

/// A gold coin. While loose or being pulled it is a child of its room, drawn
/// at `ground` raised by `height`; once collected it is a world-space entity
/// flying to the HUD.
#[derive(Component, Clone, Debug)]
pub struct Coin {
    pub value: f32,
    /// Room-local point on the floor under the coin.
    pub ground: Vec2,
    /// Height above the floor.
    pub height: f32,
    /// Velocity along the floor.
    pub vel: Vec2,
    /// Vertical velocity.
    pub vz: f32,
    pub state: CoinState,
}

impl Coin {
    /// A coin lying still on the floor.
    pub fn resting(value: f32, ground: Vec2) -> Self {
        Self { value, ground, height: 0.0, vel: Vec2::ZERO, vz: 0.0, state: CoinState::Loose }
    }
    /// Where the coin is drawn, room-local.
    fn drawn(&self) -> Vec2 {
        self.ground + Vec2::Y * self.height
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CoinState {
    /// Flying, bouncing or lying on the floor.
    Loose,
    /// Being pulled toward the cursor.
    Pulled { speed: f32 },
    /// Collected: flying from `from` (world) to the HUD widget; `t` runs 0..1.
    Collected { from: Vec2, t: f32, bulge: f32, trail: f32 },
}

/// The coin's floor shadow (child of a loose coin).
#[derive(Component)]
struct CoinShadow;

/// Spin animation of a coin.
#[derive(Component, Default)]
struct CoinSpin {
    timer: f32,
    step: usize,
}

/// A short-lived light effect (flash or sparkle): drifts, grows and fades out.
#[derive(Component)]
struct Glow {
    age: f32,
    life: f32,
    scale: (f32, f32),
    color: Color,
    vel: Vec2,
}

/// The HUD gold panel, its coin icon (the fly-to target) and its readout.
#[derive(Component)]
struct GoldPanel;
#[derive(Component)]
struct GoldIcon;
#[derive(Component)]
struct GoldText;

const PANEL_BG: Color = Color::srgba(0.18, 0.14, 0.08, 0.6);
const TEXT_GOLD: Color = Color::srgb(1.0, 0.86, 0.3);

fn load_coin_art(mut commands: Commands, assets: Res<AssetServer>, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(CoinArt {
        frames: (0..4).map(|i| assets.load(format!("obj/coin_{i}.png"))).collect(),
        shadow: assets.load("obj/coin_shadow.png"),
        sparkle: assets.load("obj/sparkle.png"),
        glow: images.add(glow_image(32)),
    });
}

/// A soft white disc fading to transparent at the rim, tinted per use.
fn glow_image(size: u32) -> Image {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let c = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let r = (Vec2::new(x as f32 - c, y as f32 - c).length() / (c + 0.5)).min(1.0);
            let a = (1.0 - r).powi(2);
            data.extend_from_slice(&[255, 255, 255, (a * 255.0) as u8]);
        }
    }
    Image::new(
        Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::all(),
    )
}

fn setup_hud(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(8.0),
            left: Val::Px(8.0),
            padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
            column_gap: Val::Px(8.0),
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(PANEL_BG),
        // The readout sits over the play area; never let it eat clicks.
        Pickable::IGNORE,
        GoldPanel,
        children![
            (
                ImageNode::new(assets.load("obj/coin_0.png")),
                // 3x the 7px art, so it stays pixel-crisp.
                Node { width: Val::Px(21.0), height: Val::Px(21.0), ..default() },
                UiTransform::IDENTITY,
                Pickable::IGNORE,
                GoldIcon,
            ),
            (
                Text::new("0"),
                TextFont {
                    font: assets.load("fonts/unifont-16.0.03.otf").into(),
                    font_size: FontSize::Px(24.0),
                    ..default()
                },
                TextColor(TEXT_GOLD),
                Pickable::IGNORE,
                GoldText,
            ),
        ],
    ));
}

fn track_pointer(
    windows: Query<&Window>,
    camera: Single<(&Camera, &GlobalTransform), With<crate::room::CameraController>>,
    mut pointer: ResMut<PointerWorld>,
) {
    let (camera, camera_tf) = *camera;
    pointer.0 = windows
        .single()
        .ok()
        .and_then(|w| w.cursor_position())
        .and_then(|p| camera.viewport_to_world_2d(camera_tf, p).ok());
}

fn track_widget(
    ui: Res<UiScale>,
    icon: Query<(&UiGlobalTransform, &ComputedNode), With<GoldIcon>>,
    camera: Single<(&Camera, &GlobalTransform), With<crate::room::CameraController>>,
    mut target: ResMut<GoldWidgetTarget>,
) {
    let (camera, camera_tf) = *camera;
    target.0 = icon.single().ok().and_then(|(tf, node)| {
        // UI transforms are in physical pixels; the camera wants logical ones
        // (the node's scale factor counts the UI's own scale in too).
        let logical = tf.translation * node.inverse_scale_factor() * ui.0;
        camera.viewport_to_world_2d(camera_tf, logical).ok()
    });
}

/// Spawns a coin as a child of `room` (used for launches and for loading).
///
/// Only if the room is still there when the spawn is applied: a treadmill can
/// fire a coin on the very frame a reload despawns its room, and that coin
/// would be left floating on its own.
pub fn spawn_coin(commands: &mut Commands, art: &CoinArt, room: Entity, room_id: RoomId, coin: Coin) {
    let shadow_y = -coin.height - 3.5;
    let bundle = (
        Sprite::from_image(art.frames.first().cloned().unwrap_or_default()),
        Transform::from_translation(coin.drawn().extend(coin_z(&coin))),
        coin,
        CoinSpin::default(),
        room_id,
        ChildOf(room),
        children![(
            Sprite::from_image(art.shadow.clone()),
            Transform::from_xyz(0.0, shadow_y, -0.05),
            crate::depth::FloorDecal,
            CoinShadow,
        )],
    );
    commands.queue(move |world: &mut World| {
        if world.get_entity(room).is_ok() {
            world.spawn(bundle);
        }
    });
}

/// Fires a coin off the back of each treadmill for every [`COIN_VALUE`] of gold
/// it has built up.
fn emit_coins(
    mut commands: Commands,
    art: Res<CoinArt>,
    mut rng: ResMut<CoinRng>,
    mut treadmills: Query<(&Transform, &RoomId, &ChildOf, &mut Treadmill), Without<CarriedByCursor>>,
) {
    for (tf, room_id, parent, mut treadmill) in &mut treadmills {
        while treadmill.pending >= COIN_VALUE {
            treadmill.pending -= COIN_VALUE;
            let coin = Coin {
                value: COIN_VALUE,
                ground: tf.translation.truncate() + LAUNCH_OFFSET,
                height: LAUNCH_HEIGHT,
                // Flung backwards off the belt, fanning out a little in depth.
                vel: Vec2::new(-rng.range(25.0, 55.0), rng.range(-18.0, 10.0)),
                vz: rng.range(80.0, 120.0),
                state: CoinState::Loose,
            };
            spawn_coin(&mut commands, &art, parent.parent(), *room_id, coin);
        }
    }
}

/// Moves loose coins: gravity and bounces in height, sliding with friction
/// along the floor, glancing off anything that isn't walkable floor.
fn coin_physics(
    time: Res<Time>,
    rooms: Res<Rooms>,
    room_q: Query<&crate::room::Room>,
    images: Res<Assets<Image>>,
    mut coins: Query<(&mut Coin, &RoomId)>,
) {
    let dt = time.delta_secs().min(0.05);
    for (mut coin, room_id) in &mut coins {
        if coin.state != CoinState::Loose {
            continue;
        }
        if coin.height > 0.0 || coin.vz > 0.0 {
            coin.vz -= GRAVITY * dt;
            coin.height += coin.vz * dt;
            if coin.height <= 0.0 {
                coin.height = 0.0;
                if coin.vz < -BOUNCE_MIN {
                    coin.vz = -coin.vz * BOUNCE;
                    coin.vel *= BOUNCE_SLOWDOWN;
                } else {
                    coin.vz = 0.0;
                }
            }
        } else {
            coin.vel *= (-FRICTION * dt).exp();
            if coin.vel.length_squared() < 1.0 {
                coin.vel = Vec2::ZERO;
            }
        }
        if coin.vel == Vec2::ZERO {
            continue;
        }
        let here = coin.ground;
        let next = here + coin.vel * dt;
        let floor = |p: Vec2| can_drop(p, room_id, &rooms, &room_q, &images);
        if floor(next) {
            coin.ground = next;
        } else if floor(Vec2::new(next.x, here.y)) {
            coin.ground.x = next.x;
            coin.vel.y *= -0.5;
        } else if floor(Vec2::new(here.x, next.y)) {
            coin.ground.y = next.y;
            coin.vel.x *= -0.5;
        } else {
            coin.vel *= -0.5;
        }
    }
}

/// Pulls coins near the cursor toward it and collects those that reach it.
fn coin_magnet(
    mut commands: Commands,
    time: Res<Time>,
    pointer: Res<PointerWorld>,
    art: Res<CoinArt>,
    mut rng: ResMut<CoinRng>,
    rooms: Res<Rooms>,
    room_q: Query<&crate::room::Room>,
    mut coins: Query<(Entity, &mut Coin, &RoomId)>,
) {
    let dt = time.delta_secs();
    for (entity, mut coin, room_id) in &mut coins {
        let center = room_center(&rooms, &room_q, room_id);
        let drawn = center + coin.drawn();
        let near = pointer.0.filter(|p| drawn.distance(*p) <= MAGNET_RADIUS);
        match coin.state {
            CoinState::Loose => {
                if near.is_some() {
                    coin.state = CoinState::Pulled { speed: PULL_START };
                }
            }
            CoinState::Pulled { speed } => {
                let held = pointer.0.filter(|p| drawn.distance(*p) <= MAGNET_RADIUS * MAGNET_RELEASE);
                let Some(cursor) = held else {
                    // Cursor got away: drop where it is.
                    coin.state = CoinState::Loose;
                    coin.vz = 0.0;
                    continue;
                };
                let speed = speed + PULL_ACCEL * dt;
                // Rise off the floor toward the cursor rather than slide.
                coin.height *= (-10.0 * dt).exp();
                let target = cursor - center;
                let step = coin.drawn().move_towards(target, speed * dt);
                coin.ground = step - Vec2::Y * coin.height;
                coin.vel = Vec2::ZERO;
                coin.state = CoinState::Pulled { speed };
                if step.distance(target) <= COLLECT_RADIUS {
                    let at = center + step;
                    collect(&mut commands, &art, &mut rng, entity, &mut coin, at);
                }
            }
            CoinState::Collected { .. } => {}
        }
    }
}

/// Turns a coin into a world-space flyer heading for the HUD, with a flash and
/// a burst of sparkles where it was caught.
fn collect(
    commands: &mut Commands,
    art: &CoinArt,
    rng: &mut CoinRng,
    entity: Entity,
    coin: &mut Coin,
    at: Vec2,
) {
    // Alternate which way the flight path bows, so a stream of coins fans out.
    let bulge = if rng.next_f32() < 0.5 { -1.0 } else { 1.0 } * rng.range(20.0, 45.0);
    coin.state = CoinState::Collected { from: at, t: 0.0, bulge, trail: 0.0 };
    commands
        .entity(entity)
        .despawn_related::<Children>()
        .remove::<ChildOf>()
        .insert(Transform::from_translation(at.extend(FLY_Z)));
    spawn_glow(commands, &art.glow, at, FLASH, 0.3, (0.4, 1.4), Vec2::ZERO);
    for i in 0..6 {
        let angle = i as f32 / 6.0 * 2.0 * PI + rng.range(-0.3, 0.3);
        let vel = Vec2::from_angle(angle) * rng.range(30.0, 55.0);
        spawn_glow(commands, &art.sparkle, at, Color::WHITE, 0.35, (1.0, 0.4), vel);
    }
}

/// A burst of light: a big golden flash with sparkles flying out of it, at a
/// world point. `size` scales it.
pub fn burst(commands: &mut Commands, art: &CoinArt, at: Vec2, size: f32) {
    spawn_glow(commands, &art.glow, at, FLASH, 0.6, (0.8 * size, 3.0 * size), Vec2::ZERO);
    for i in 0..12 {
        let angle = i as f32 / 12.0 * 2.0 * PI;
        let speed = (45.0 + 20.0 * (i % 3) as f32) * size;
        spawn_glow(commands, &art.sparkle, at, Color::WHITE, 0.6, (1.3, 0.3), Vec2::from_angle(angle) * speed);
    }
}

fn spawn_glow(
    commands: &mut Commands,
    image: &Handle<Image>,
    at: Vec2,
    color: Color,
    life: f32,
    scale: (f32, f32),
    vel: Vec2,
) {
    commands.spawn((
        Sprite { image: image.clone(), color, ..default() },
        Transform::from_translation(at.extend(FLY_Z - 1.0)).with_scale(Vec3::splat(scale.0)),
        Glow { age: 0.0, life, scale, color, vel },
    ));
}

/// Draws loose and pulled coins at their height above the floor, with the
/// shadow left on the ground (and hidden while the magnet has hold of it).
fn place_coins(
    mut coins: Query<(&Coin, &mut Transform, &Children)>,
    mut shadows: Query<(&mut Transform, &mut Visibility), (With<CoinShadow>, Without<Coin>)>,
) {
    for (coin, mut tf, children) in &mut coins {
        if matches!(coin.state, CoinState::Collected { .. }) {
            continue;
        }
        tf.translation = coin.drawn().extend(coin_z(coin));
        for child in children.iter() {
            if let Ok((mut shadow_tf, mut vis)) = shadows.get_mut(child) {
                shadow_tf.translation.y = -coin.height - 3.5;
                *vis = if coin.state == CoinState::Loose { Visibility::Inherited } else { Visibility::Hidden };
            }
        }
    }
}

/// Flies collected coins into the HUD widget: accelerating along a bowed path,
/// swelling then shrinking, trailing sparkles. On arrival the gold is banked.
fn coin_flight(
    mut commands: Commands,
    time: Res<Time>,
    target: Res<GoldWidgetTarget>,
    art: Res<CoinArt>,
    mut gold: ResMut<Gold>,
    mut pulse: ResMut<HudPulse>,
    mut coins: Query<(Entity, &mut Coin, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (entity, mut coin, mut tf) in &mut coins {
        let CoinState::Collected { from, t, bulge, trail } = coin.state else {
            continue;
        };
        let t = t + dt / FLIGHT_SECS;
        let Some(to) = target.0.filter(|_| t < 1.0) else {
            // Arrived (or there's no widget to fly to): bank it.
            gold.0 += coin.value;
            pulse.0 = 1.0;
            commands.entity(entity).despawn();
            continue;
        };
        // Ease in: it lingers at the cursor, then gets sucked up.
        let e = t * t;
        let dir = (to - from).normalize_or_zero();
        let control = (from + to) / 2.0 + dir.perp() * bulge;
        let pos = from.lerp(control, e).lerp(control.lerp(to, e), e);
        tf.translation = pos.extend(FLY_Z);
        let swell = 1.0 + 0.6 * (t * PI).sin();
        tf.scale = Vec3::splat(swell * (1.0 - 0.6 * t.powi(3)));
        let mut trail = trail + dt;
        if trail >= TRAIL_EVERY {
            trail = 0.0;
            spawn_glow(&mut commands, &art.sparkle, pos, Color::WHITE, 0.3, (0.9, 0.2), Vec2::ZERO);
        }
        coin.state = CoinState::Collected { from, t, bulge, trail };
    }
}

/// Spins coins: steadily while lying around, fast while in motion.
fn spin_coins(
    time: Res<Time>,
    art: Res<CoinArt>,
    mut coins: Query<(&Coin, &mut CoinSpin, &mut Sprite)>,
) {
    if art.frames.len() < 4 {
        return;
    }
    for (coin, mut spin, mut sprite) in &mut coins {
        let moving = coin.state != CoinState::Loose || coin.height > 0.0 || coin.vel != Vec2::ZERO;
        let period = if moving { FAST_SPIN_SECS } else { SPIN_SECS };
        spin.timer += time.delta_secs();
        if spin.timer >= period {
            spin.timer = 0.0;
            spin.step = (spin.step + 1) % SPIN_ORDER.len();
            sprite.image = art.frames[SPIN_ORDER[spin.step]].clone();
        }
    }
}

fn fade_glows(
    mut commands: Commands,
    time: Res<Time>,
    mut glows: Query<(Entity, &mut Glow, &mut Transform, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (entity, mut glow, mut tf, mut sprite) in &mut glows {
        glow.age += dt;
        if glow.age >= glow.life {
            commands.entity(entity).despawn();
            continue;
        }
        let k = glow.age / glow.life;
        tf.translation += (glow.vel * dt).extend(0.0);
        tf.scale = Vec3::splat(glow.scale.0 + (glow.scale.1 - glow.scale.0) * k);
        let alpha = glow.color.alpha() * (1.0 - k).powi(2);
        sprite.color = glow.color.with_alpha(alpha);
    }
}

/// The widget's reaction to a coin landing: the icon pops and the panel and
/// readout light up, easing back.
fn hud_pulse(
    time: Res<Time>,
    mut pulse: ResMut<HudPulse>,
    mut icon: Query<&mut UiTransform, With<GoldIcon>>,
    mut panel: Query<&mut BackgroundColor, With<GoldPanel>>,
    mut text: Query<&mut TextColor, With<GoldText>>,
) {
    if pulse.0 <= 0.0 {
        return;
    }
    pulse.0 = (pulse.0 - 4.0 * time.delta_secs()).max(0.0);
    let p = pulse.0 * pulse.0;
    for mut tf in &mut icon {
        tf.scale = Vec2::splat(1.0 + 0.45 * p);
    }
    for mut bg in &mut panel {
        bg.0 = PANEL_BG.mix(&Color::srgba(1.0, 0.8, 0.25, 0.95), p);
    }
    for mut color in &mut text {
        color.0 = TEXT_GOLD.mix(&Color::WHITE, p);
    }
}

fn update_hud(gold: Res<Gold>, mut text: Query<&mut Text, With<GoldText>>) {
    if !gold.is_changed() {
        return;
    }
    for mut t in &mut text {
        t.0 = format!("{}", gold.0.floor() as u64);
    }
}

/// A screen on a wall that shows the player's [`Gold`] in lit digits. Its
/// image is drawn by [`update_readouts`] whenever the amount changes.
#[derive(Component, Default)]
pub struct GoldReadout {
    shown: Option<u64>,
}

/// Size of the readout art.
pub const READOUT_SIZE: UVec2 = UVec2::new(39, 13);
const READOUT_DIGITS: usize = 6;

/// A gold readout at `pos` (parent-local), on a wall.
pub fn gold_readout(pos: Vec2) -> impl Bundle {
    // Just in front of the wall, behind doors.
    (Sprite::default(), Transform::from_translation(pos.extend(0.15)), GoldReadout::default())
}

fn update_readouts(
    gold: Res<Gold>,
    mut images: ResMut<Assets<Image>>,
    mut readouts: Query<(&mut GoldReadout, &mut Sprite)>,
) {
    let value = gold.0.max(0.0).floor() as u64;
    for (mut readout, mut sprite) in &mut readouts {
        if readout.shown != Some(value) {
            readout.shown = Some(value);
            sprite.image = images.add(readout_image(value));
        }
    }
}

/// 3x5 pixel digits, one row per string, `#` lit.
pub(crate) const DIGITS: [[&str; 5]; 10] = [
    ["###", "#.#", "#.#", "#.#", "###"],
    [".#.", "##.", ".#.", ".#.", "###"],
    ["###", "..#", "###", "#..", "###"],
    ["###", "..#", "###", "..#", "###"],
    ["#.#", "#.#", "###", "..#", "..#"],
    ["###", "#..", "###", "..#", "###"],
    ["###", "#..", "###", "#.#", "###"],
    ["###", "..#", "..#", "..#", "..#"],
    ["###", "#.#", "###", "#.#", "###"],
    ["###", "#.#", "###", "..#", "###"],
];
/// The coin icon: `o` rim, `#` face, `*` glint.
pub(crate) const COIN_GLYPH: [&str; 5] = [".ooo.", "o*##o", "o###o", "o###o", ".ooo."];

/// The readout art: a framed dark screen with a coin and `value` in amber
/// digits over the faint unlit "8"s of a segment display.
pub fn readout_image(value: u64) -> Image {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let (w, h) = (READOUT_SIZE.x as usize, READOUT_SIZE.y as usize);
    let mut px = vec![[0u8; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
            let bevel = x == 1 || y == 1 || x == w - 2 || y == h - 2;
            px[y * w + x] = if edge {
                [96, 92, 100, 255]
            } else if bevel {
                [150, 146, 156, 255]
            } else {
                [36, 30, 40, 255]
            };
        }
    }
    // Content starts inside the frame with a 2px margin.
    let (ox, oy) = (4, 4);
    for (y, row) in COIN_GLYPH.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            let color = match c {
                'o' => [214, 146, 30, 255],
                '#' => [255, 206, 64, 255],
                '*' => [255, 248, 200, 255],
                _ => continue,
            };
            px[(oy + y) * w + ox + x] = color;
        }
    }
    let text = value.min(10u64.pow(READOUT_DIGITS as u32) - 1).to_string();
    let first = READOUT_DIGITS - text.len();
    let digits_x = ox + 5 + 3;
    for slot in 0..READOUT_DIGITS {
        let lit = slot.checked_sub(first).and_then(|i| text.as_bytes().get(i)).map(|b| (b - b'0') as usize);
        for y in 0..5 {
            for x in 0..3 {
                let on = |d: usize| DIGITS[d][y].as_bytes()[x] == b'#';
                let color = if lit.is_some_and(on) {
                    [255, 196, 60, 255]
                } else if on(8) {
                    [62, 50, 44, 255]
                } else {
                    continue;
                };
                px[(oy + y) * w + digits_x + slot * 4 + x] = color;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// An app with the coin systems, a 60 Hz clock, one room at the origin with
    /// no collision map (so the whole plane counts as floor).
    fn coin_app() -> (App, Entity) {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs_f32(1.0 / 60.0));
        app.insert_resource(time);
        app.init_resource::<Gold>()
            .init_resource::<PointerWorld>()
            .init_resource::<GoldWidgetTarget>()
            .init_resource::<HudPulse>()
            .init_resource::<CoinArt>()
            .init_resource::<Assets<Image>>()
            .insert_resource(CoinRng::new(7));
        let room = app
            .world_mut()
            .spawn((
                crate::room::Room {
                    id: RoomId(0),
                    center: Vec2::ZERO,
                    half_size: Vec2::splat(100.0),
                    collision: Handle::default(),
                },
                Transform::default(),
            ))
            .id();
        let mut rooms = Rooms::default();
        rooms.by_id.insert(RoomId(0), room);
        app.insert_resource(rooms);
        app.add_systems(
            Update,
            (emit_coins, coin_physics, coin_magnet, place_coins, coin_flight, fade_glows).chain(),
        );
        (app, room)
    }

    fn coins(app: &mut App) -> Vec<Coin> {
        app.world_mut().query::<&Coin>().iter(app.world()).cloned().collect()
    }

    #[test]
    fn treadmill_shoots_a_coin_per_coin_value() {
        let (mut app, room) = coin_app();
        let mill = app
            .world_mut()
            .spawn((
                Transform::from_xyz(10.0, -20.0, 0.0),
                RoomId(0),
                Treadmill { pending: 2.0 * COIN_VALUE + 1.0, in_use: true, runner: None },
                ChildOf(room),
            ))
            .id();
        app.update();

        let shot = coins(&mut app);
        assert_eq!(shot.len(), 2);
        assert!((app.world().get::<Treadmill>(mill).unwrap().pending - 1.0).abs() < 1e-4);
        for coin in &shot {
            assert!(coin.vel.x < 0.0 && coin.vz > 0.0, "not flung back and up: {coin:?}");
        }
        assert_eq!(app.world().resource::<Gold>().0, 0.0, "gold banked before collection");
    }

    #[test]
    fn launched_coin_lands_and_settles() {
        let (mut app, room) = coin_app();
        let coin = Coin { vel: Vec2::new(-40.0, 0.0), vz: 100.0, height: 4.0, ..Coin::resting(5.0, Vec2::ZERO) };
        spawn_coin(&mut app.world_mut().commands(), &CoinArt::default(), room, RoomId(0), coin);
        app.world_mut().flush();

        for _ in 0..300 {
            app.update();
        }
        let c = &coins(&mut app)[0];
        assert_eq!(c.height, 0.0, "still airborne");
        assert_eq!(c.vel, Vec2::ZERO, "still sliding");
        assert!(c.ground.x < -5.0, "did not travel backwards: {c:?}");
    }

    #[test]
    fn cursor_magnet_collects_coin_and_hud_banks_it() {
        let (mut app, room) = coin_app();
        app.world_mut().spawn((Coin::resting(5.0, Vec2::new(20.0, 0.0)), RoomId(0), ChildOf(room)));
        app.insert_resource(PointerWorld(Some(Vec2::new(0.0, 10.0))));
        app.insert_resource(GoldWidgetTarget(Some(Vec2::new(-300.0, 200.0))));

        // Pulled in and caught within half a second.
        let mut caught = false;
        for _ in 0..30 {
            app.update();
            if coins(&mut app).iter().any(|c| matches!(c.state, CoinState::Collected { .. })) {
                caught = true;
                break;
            }
        }
        assert!(caught, "magnet never collected the coin");
        assert_eq!(app.world().resource::<Gold>().0, 0.0, "banked before reaching the HUD");
        // Collected coins leave their room to fly in world space.
        let mut q = app.world_mut().query_filtered::<Entity, (With<Coin>, With<ChildOf>)>();
        assert_eq!(q.iter(app.world()).count(), 0);

        for _ in 0..60 {
            app.update();
        }
        assert!(coins(&mut app).is_empty(), "coin never arrived");
        assert_eq!(app.world().resource::<Gold>().0, 5.0);
    }

    #[test]
    fn distant_coins_ignore_the_cursor() {
        let (mut app, room) = coin_app();
        app.world_mut().spawn((Coin::resting(5.0, Vec2::new(80.0, 0.0)), RoomId(0), ChildOf(room)));
        app.insert_resource(PointerWorld(Some(Vec2::ZERO)));
        for _ in 0..30 {
            app.update();
        }
        let c = &coins(&mut app)[0];
        assert_eq!(c.state, CoinState::Loose);
        assert_eq!(c.ground, Vec2::new(80.0, 0.0));
    }
}
