//! The player's settings (see the menus' Settings screen in
//! [`crate::menu`]): how big the UI is drawn, and whether the world is drawn
//! pixel-perfect, and if so whether zoom keeps to whole steps (see
//! [`crate::canvas`]). Kept in `saves/settings.ron`, apart
//! from the save slots.

use std::fs;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::automation::AutomationActive;

/// The UI scales to pick from.
pub const UI_SCALES: [f32; 6] = [0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

#[derive(Resource, Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    /// How big the UI is drawn (one of [`UI_SCALES`]).
    #[serde(default = "one")]
    pub ui_scale: f32,
    /// Draw the world to a canvas of its own pixels, then blow that up to
    /// fill the window: every pixel of art comes out the same size, square.
    #[serde(default)]
    pub pixel_perfect: bool,
    /// With [`Self::pixel_perfect`] on, hold the zoom to whole
    /// magnifications so every pixel of art is the same size (otherwise the
    /// zoom glides as ever and the pixels are only as even as it allows).
    #[serde(default)]
    pub whole_zoom: bool,
}

fn one() -> f32 {
    1.0
}

impl Default for Settings {
    fn default() -> Self {
        Self { ui_scale: 1.0, pixel_perfect: false, whole_zoom: false }
    }
}

impl Settings {
    /// The UI scale one step bigger (`up`) or smaller, if there is one.
    pub fn step_ui_scale(&mut self, up: bool) {
        let at = UI_SCALES.iter().position(|s| (s - self.ui_scale).abs() < 1e-3).unwrap_or(1);
        let next = if up { (at + 1).min(UI_SCALES.len() - 1) } else { at.saturating_sub(1) };
        self.ui_scale = UI_SCALES[next];
    }

    /// Kept with the saves (apart from them, for scenarios: see
    /// [`crate::save::save_dir`]).
    fn path() -> String {
        format!("{}/settings.ron", crate::save::save_dir())
    }

    fn read() -> Option<Self> {
        let text = fs::read_to_string(Self::path()).ok()?;
        ron::from_str(&text).inspect_err(|err| warn!("failed to parse {}: {err}", Self::path())).ok()
    }

    pub fn write(&self) {
        let written = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
            .and_then(|text| {
                fs::create_dir_all(crate::save::save_dir()).and_then(|_| fs::write(Self::path(), text)).map_err(|e| e.to_string())
            });
        if let Err(err) = written {
            warn!("failed to write {}: {err}", Self::path());
        }
    }
}

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Settings>()
            .add_systems(PreStartup, load_settings)
            .add_systems(Update, apply_ui_scale);
    }
}

/// The settings saved last time (scenarios keep to the defaults, so they look
/// the same wherever they're run).
fn load_settings(mut settings: ResMut<Settings>, automation: Option<Res<AutomationActive>>) {
    if automation.is_none()
        && let Some(saved) = Settings::read()
    {
        *settings = saved;
    }
}

fn apply_ui_scale(settings: Res<Settings>, mut ui: ResMut<UiScale>) {
    if settings.is_changed() && ui.0 != settings.ui_scale {
        ui.0 = settings.ui_scale;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_scale_steps_stop_at_the_ends() {
        let mut s = Settings::default();
        s.step_ui_scale(true);
        assert_eq!(s.ui_scale, 1.25);
        for _ in 0..10 {
            s.step_ui_scale(true);
        }
        assert_eq!(s.ui_scale, 2.0);
        for _ in 0..10 {
            s.step_ui_scale(false);
        }
        assert_eq!(s.ui_scale, 0.75);
    }

    #[test]
    fn settings_round_trip_and_old_files_still_read() {
        let s = Settings { ui_scale: 1.5, pixel_perfect: true, whole_zoom: true };
        let text = ron::to_string(&s).unwrap();
        assert_eq!(ron::from_str::<Settings>(&text).unwrap(), s);
        assert_eq!(ron::from_str::<Settings>("()").unwrap(), Settings::default());
    }
}
