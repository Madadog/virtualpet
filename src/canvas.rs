//! Pixel-perfect drawing, when the setting's on (see [`crate::settings`]).
//!
//! The world is drawn by a second camera into a small canvas image, one
//! canvas pixel to one pixel of art, and that canvas is blown up to fill the
//! window. It's meant to look like a filter over the ordinary view: the same
//! zoom, the same framing, only anything rotated or between pixels snaps to
//! the art's grid. The UI is drawn straight to the window, over the canvas,
//! at the window's own resolution.
//!
//! Three cameras:
//! - the world camera (with [`CameraController`]), which everything else
//!   uses to work out where the cursor is and what's under it. With the
//!   setting on it still targets the window, so picking works as ever, but
//!   its picture isn't shown.
//! - the canvas camera, following the world camera rounded to whole pixels,
//!   drawing into the canvas.
//! - the present camera, drawing the canvas (shifted by what the rounding
//!   took off) and then the UI.
//!
//! Zoomed in, the canvas is blown up by the camera's own zoom, which may not
//! be whole: then some pixels of art come out a window pixel bigger than
//! others. With whole-step zoom also on, the world camera's zoom is held to
//! whole magnifications instead (it still glides between them underneath,
//! see [`SmoothScale`]), so every pixel comes out the same size. Zoomed out
//! past one to one (the overview), there's no magnification: the canvas is
//! window-sized and drawn at the camera's zoom.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{CameraOutputMode, ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureFormat};

use crate::room::CameraController;
use crate::settings::Settings;

/// The layer only the present camera draws: the canvas.
const PRESENT_LAYER: usize = 1;

pub struct CanvasPlugin;

impl Plugin for CanvasPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_canvas).add_systems(
            Update,
            (
                restore_smooth_scale.before(crate::room::CameraSet),
                (hold_whole_zoom, follow).chain().after(crate::room::CameraSet),
            ),
        );
    }
}

#[derive(Component)]
struct CanvasCamera;

#[derive(Component)]
struct PresentCamera;

#[derive(Component)]
struct CanvasSprite;

#[derive(Resource)]
struct Canvas(Handle<Image>);

/// With the setting on, the world camera's zoom as it glides, before it's
/// held to a whole magnification for the frame.
#[derive(Component)]
pub struct SmoothScale(f32);

fn setup_canvas(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = images.add(Image::new_target_texture(320, 240, TextureFormat::Rgba8UnormSrgb, None));
    commands.insert_resource(Canvas(image.clone()));
    commands.spawn((
        Camera2d,
        Camera { order: -1, is_active: false, ..default() },
        RenderTarget::Image(ImageRenderTarget { handle: image.clone(), scale_factor: 1.0 }),
        Msaa::Off,
        CanvasCamera,
    ));
    commands.spawn((
        Camera2d,
        // Over the world camera, and what the UI's drawn by: with the setting
        // off it draws just that, over the world camera's picture.
        Camera { order: 1, clear_color: ClearColorConfig::None, ..default() },
        // (The window's cameras share its multisampling.)
        RenderLayers::layer(PRESENT_LAYER),
        IsDefaultUiCamera,
        PresentCamera,
    ));
    commands.spawn((
        Sprite::from_image(image),
        Transform::default(),
        Visibility::Hidden,
        RenderLayers::layer(PRESENT_LAYER),
        CanvasSprite,
    ));
}

/// Gives the world camera back its gliding zoom before the camera's moved
/// for the frame (see [`hold_whole_zoom`]).
fn restore_smooth_scale(mut cam: Query<(&mut Transform, &SmoothScale), With<CameraController>>) {
    for (mut tf, smooth) in &mut cam {
        tf.scale = Vec3::new(smooth.0, smooth.0, 1.0);
    }
}

/// How many times the canvas is blown up at zoom `scale` (world units a
/// window pixel): the nearest whole number, or one zoomed out past one to
/// one.
pub fn magnification(scale: f32) -> u32 {
    if scale >= 1.0 { 1 } else { (1.0 / scale).round().max(1.0) as u32 }
}

/// The canvas size for a `window`: enough to cover it at one to one (and so
/// at any magnification), a pixel spare all round for the shift, and even,
/// so its middle falls between pixels like the window's. It doesn't follow
/// the zoom: a canvas camera only sees its canvas has been resized a couple
/// of frames late, drawing those frames as if it hadn't, so resizing as the
/// zoom passed each whole magnification made the view jump.
pub fn canvas_size(window: UVec2) -> UVec2 {
    (window + UVec2::splat(2)).map(|v| v.div_ceil(2) * 2)
}

/// With whole-step zoom on, holds the world camera's zoom to a whole
/// magnification for the frame (keeping the gliding one aside).
fn hold_whole_zoom(
    mut commands: Commands,
    settings: Res<Settings>,
    mut cam: Query<(Entity, &mut Transform, Option<&mut SmoothScale>), With<CameraController>>,
) {
    for (e, mut tf, smooth) in &mut cam {
        let scale = tf.scale.x;
        if !(settings.pixel_perfect && settings.whole_zoom) {
            if smooth.is_some() {
                commands.entity(e).remove::<SmoothScale>();
            }
            continue;
        }
        match smooth {
            Some(mut s) => s.0 = scale,
            None => {
                commands.entity(e).insert(SmoothScale(scale));
            }
        }
        if scale < 1.0 {
            let held = 1.0 / magnification(scale) as f32;
            tf.scale = Vec3::new(held, held, 1.0);
        }
    }
}

/// Points the canvas camera where the world camera's looking (to the whole
/// pixel), sizes the canvas to the window, and lays it over the window,
/// shifted by what the rounding took off; or with the setting off, leaves
/// the world camera to draw straight to the window.
#[allow(clippy::type_complexity)]
fn follow(
    settings: Res<Settings>,
    canvas: Res<Canvas>,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window>,
    mut world_cam: Query<(&mut Camera, &Transform), (With<CameraController>, Without<CanvasCamera>, Without<PresentCamera>)>,
    mut canvas_cam: Query<(&mut Camera, &mut Transform), (With<CanvasCamera>, Without<CameraController>, Without<PresentCamera>)>,
    mut present_cam: Query<&mut Camera, (With<PresentCamera>, Without<CameraController>, Without<CanvasCamera>)>,
    mut sprite: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<CanvasSprite>, Without<Camera>)>,
) {
    let (Ok((mut world, world_tf)), Ok((mut cam, mut cam_tf)), Ok(mut present), Ok((mut sprite, mut sprite_tf, mut vis))) =
        (world_cam.single_mut(), canvas_cam.single_mut(), present_cam.single_mut(), sprite.single_mut())
    else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    let win = window.physical_size();
    let size = canvas_size(win);
    if settings.pixel_perfect
        && let Some(image) = images.get(&canvas.0)
        && image.size() != size
        && let Some(mut image) = images.get_mut(&canvas.0)
    {
        image.resize(Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 });
    }
    if cam.is_active != settings.pixel_perfect {
        cam.is_active = settings.pixel_perfect;
    }
    // Shown once the canvas camera has caught up with the canvas's size (see
    // [`canvas_size`]); till then the world camera draws as usual.
    let on = settings.pixel_perfect && cam.physical_target_size() == Some(size);
    // Who draws the world to the window, and whether the window's cleared
    // under the UI.
    if matches!(world.output_mode, CameraOutputMode::Skip) != on {
        world.output_mode = if on { CameraOutputMode::Skip } else { CameraOutputMode::default() };
    }
    if matches!(present.clear_color, ClearColorConfig::None) == on {
        present.clear_color = if on { ClearColorConfig::Default } else { ClearColorConfig::None };
    }
    vis.set_if_neq(if on { Visibility::Inherited } else { Visibility::Hidden });
    if !settings.pixel_perfect {
        return;
    }
    let scale = world_tf.scale.x;
    // How many window pixels a canvas pixel covers: the camera's own zoom,
    // or (with whole-step zoom, which has held it there) a whole number.
    let whole = settings.whole_zoom;
    let m = if scale >= 1.0 {
        1.0
    } else if whole {
        magnification(scale) as f32
    } else {
        1.0 / scale
    };
    // Whole canvas pixels; zoomed out, the camera's own zoom.
    let (snapped, canvas_scale) = if scale < 1.0 {
        (world_tf.translation.truncate().round(), 1.0)
    } else {
        (world_tf.translation.truncate(), scale)
    };
    cam_tf.translation = snapped.extend(world_tf.translation.z);
    cam_tf.scale = Vec3::new(canvas_scale, canvas_scale, 1.0);
    // What rounding took off, in window pixels: exactly, so the view lines up
    // with the ordinary one; or with whole-step zoom, whole ones, so the
    // canvas's pixels stay on the window's.
    let shift = (snapped - world_tf.translation.truncate()) / scale;
    let shift = if whole { shift.round() } else { shift };
    let shown = size.as_vec2() * m;
    // A window an odd number of pixels across has its middle in a pixel
    // (which only matters keeping to the window's pixels).
    let odd = if whole { (win % 2).as_vec2() * 0.5 } else { Vec2::ZERO };
    sprite.custom_size = Some(shown / window.scale_factor());
    sprite_tf.translation = ((shift + odd) / window.scale_factor()).extend(0.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnification_is_whole_and_at_least_one() {
        assert_eq!(magnification(0.5), 2);
        assert_eq!(magnification(1.0 / 3.0), 3);
        assert_eq!(magnification(0.25), 4);
        assert_eq!(magnification(0.4), 3);
        assert_eq!(magnification(1.0), 1);
        assert_eq!(magnification(2.0), 1);
    }

    #[test]
    fn the_canvas_covers_the_window_and_is_even() {
        for win in [UVec2::new(640, 480), UVec2::new(641, 479), UVec2::new(800, 600)] {
            let size = canvas_size(win);
            assert!(size.x >= win.x + 2 && size.y >= win.y + 2, "{win}: {size}");
            assert_eq!(size % 2, UVec2::ZERO);
        }
    }
}
