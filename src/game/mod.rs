//! Application shell: screens, the shared puzzle session and the plugin that wires it together.
//!
//! - [`theme`]: colours, fonts helpers and the button widget style.
//! - [`menu`]: title screen and level select.
//! - [`play`]: the puzzle screen (lesson, editor and visualisation containers, status bar).
//! - [`editor`] and [`viz`]: filled in separately; they populate [`EditorRoot`] and [`VizRoot`].
//! - [`audio`]: sound effects from [`Sfx`] messages.
//! - [`progress`]: which levels the player has completed, saved to disk.

pub mod audio;
pub mod editor;
pub mod menu;
pub mod play;
pub mod progress;
pub mod theme;
pub mod viz;

use crate::quantum::{Cell, Circuit, Level, LevelSet, StateVector};
use bevy::{prelude::*, window::PrimaryWindow};

/// The size the UI is designed for, in logical pixels. The UI scales with the window relative to it.
pub const DESIGN_SIZE: Vec2 = Vec2::new(1280.0, 800.0);

/// The top-level screens of the application.
#[derive(States, Debug, Clone, Copy, Default, Eq, PartialEq, Hash)]
pub enum Screen {
    /// Title screen.
    #[default]
    Menu,
    /// Grid of campaign levels.
    LevelSelect,
    /// A puzzle (or the sandbox), driven by [`Session`].
    Play,
    /// Transient: immediately returns to [`Screen::Play`]. Used to restart the play screen with a different level.
    Reload,
}

/// All campaign levels, parsed from `assets/levels/levels.ron` at startup.
#[derive(Resource)]
pub struct Levels(pub Vec<Level>);

/// Which level the Play screen should open. `None` means the sandbox.
#[derive(Resource, Default)]
pub struct Selected(pub Option<usize>);

/// Everything about the puzzle currently on screen.
///
/// Inserted when entering [`Screen::Play`] and removed when leaving it.
#[derive(Resource)]
pub struct Session {
    /// Index into [`Levels`], or `None` for the sandbox.
    pub level_index: Option<usize>,
    /// The puzzle. The sandbox uses a synthetic level with every piece in the palette.
    pub level: Level,
    /// The player's editable circuit, starting as `level.empty_circuit()`.
    pub circuit: Circuit,
    /// Palette piece currently held by the player, if any.
    pub selected: Option<Cell>,
    /// How many of the player's columns are applied for display, `0..=circuit.n_columns()`.
    pub cursor: usize,
    /// Whether the circuit currently solves the level. Maintained by the play screen.
    pub solved: bool,
    /// Counts per basis index from the last "measure x100", cleared when the circuit is edited.
    pub shots: Option<Vec<usize>>,
    /// Basis index of the last single measurement, if any.
    pub last_measurement: Option<usize>,
}

impl Session {
    /// Whether this is the free-play sandbox rather than a campaign level.
    pub fn is_sandbox(&self) -> bool {
        self.level_index.is_none()
    }

    /// The state before any of the player's gates: `|0...0>` after the level's fixed `prep`.
    pub fn start_state(&self) -> StateVector {
        self.level.start_state()
    }

    /// The state after the first `cursor` columns of the player's circuit.
    pub fn current_state(&self) -> StateVector {
        StateVector::run_steps(&self.start_state(), &self.circuit, self.cursor)
    }

    /// The state after the whole of the player's circuit.
    pub fn final_state(&self) -> StateVector {
        StateVector::run_from(&self.start_state(), &self.circuit)
    }

    /// The state the player must reach. `None` in the sandbox.
    pub fn target_state(&self) -> Option<StateVector> {
        if self.is_sandbox() {
            None
        } else {
            Some(self.level.target_state())
        }
    }
}

/// Marker for the empty centre container that the editor plugin fills.
#[derive(Component)]
pub struct EditorRoot;

/// Marker for the empty right-hand container that the visualisation plugin fills.
#[derive(Component)]
pub struct VizRoot;

/// Sound effects. Any system may write this message.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sfx {
    /// A button or palette click.
    Click,
    /// A gate was placed on the circuit.
    Place,
    /// A gate was removed from the circuit.
    Remove,
    /// An action was refused.
    Error,
    /// A measurement was made.
    Measure,
    /// A level was solved.
    Success,
}

/// Fonts loaded at startup. Use these for all text: the default Bevy font lacks many glyphs.
#[derive(Resource, Clone)]
pub struct Fonts {
    /// Body text.
    pub regular: Handle<Font>,
    /// Headings and emphasis.
    pub bold: Handle<Font>,
    /// Numbers and code-like labels.
    pub mono: Handle<Font>,
}

/// Adds the whole game: states, resources, messages and every screen plugin.
///
/// Must be added after `DefaultPlugins` (it needs the `AssetServer` to load fonts).
pub struct GamePlugin;

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        let assets = app.world().resource::<AssetServer>().clone();
        let levels = LevelSet::from_ron_str(include_str!("../../assets/levels/levels.ron"))
            .unwrap_or_else(|e| panic!("assets/levels/levels.ron is invalid: {e}"));

        app.init_state::<Screen>()
            .insert_resource(Levels(levels.levels))
            .init_resource::<Selected>()
            .insert_resource(Fonts {
                regular: assets.load("fonts/DejaVuSans.ttf"),
                bold: assets.load("fonts/DejaVuSans-Bold.ttf"),
                mono: assets.load("fonts/DejaVuSansMono.ttf"),
            })
            .add_message::<Sfx>()
            .add_plugins((
                progress::ProgressPlugin,
                audio::AudioPlugin,
                menu::MenuPlugin,
                play::PlayPlugin,
                editor::EditorPlugin,
                viz::VizPlugin,
            ))
            .add_systems(Update, (theme::restyle_buttons, scale_ui));
    }
}

/// Sets [`UiScale`] so the whole UI shrinks or grows with the primary window, clamped to 0.3..=3.0.
/// The low end is small enough for phones held in landscape.
/// Does nothing when there is no primary window (headless runs and the screenshot harness).
fn scale_ui(windows: Query<&Window, With<PrimaryWindow>>, ui_scale: Option<ResMut<UiScale>>) {
    let (Ok(window), Some(mut ui_scale)) = (windows.single(), ui_scale) else {
        return;
    };
    let target = ui_scale_for(window.size());
    // Compare first, so the resource is only marked changed when the window size really changed the scale.
    if ui_scale.0 != target {
        ui_scale.0 = target;
    }
}

/// The UI scale for a window of `size` logical pixels: the smaller of the width and height ratios to
/// [`DESIGN_SIZE`], clamped to 0.3..=3.0.
pub fn ui_scale_for(size: Vec2) -> f32 {
    (size.x / DESIGN_SIZE.x)
        .min(size.y / DESIGN_SIZE.y)
        .clamp(0.3, 3.0)
}

/// How far a scroll container's content overflows it vertically, in logical pixels. The largest useful
/// `ScrollPosition.y`.
pub fn max_scroll_y(node: &ComputedNode) -> f32 {
    ((node.content_size() - node.size()) * node.inverse_scale_factor())
        .y
        .max(0.0)
}

/// Moves a scroll offset by `change` and clamps it to `0.0..=max`, so it never leaves the content.
pub fn scroll_by(offset: f32, change: f32, max: f32) -> f32 {
    (offset + change).clamp(0.0, max.max(0.0))
}

/// Drag-to-scroll for the scroll containers (`WheelScroll` in `play.rs`, `VizScroll` in `viz.rs`).
///
/// Pointer events bubble up the hierarchy, so this runs for a drag that starts on the container or
/// on any of its descendants. The content follows the pointer: dragging up scrolls down.
pub fn drag_scroll(drag: On<PointerDrag>, mut panels: Query<(&mut ScrollPosition, &ComputedNode)>) {
    let Ok((mut position, computed)) = panels.get_mut(drag.event_target()) else {
        return;
    };
    position.y = scroll_by(position.y, -drag.delta.y, max_scroll_y(computed));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_by_moves_and_clamps() {
        assert_eq!(scroll_by(10.0, 5.0, 100.0), 15.0);
        assert_eq!(scroll_by(10.0, -50.0, 100.0), 0.0);
        assert_eq!(scroll_by(90.0, 50.0, 100.0), 100.0);
        // Content that fits (max 0) never scrolls.
        assert_eq!(scroll_by(0.0, 30.0, 0.0), 0.0);
        assert_eq!(scroll_by(0.0, -30.0, -5.0), 0.0);
    }

    #[test]
    fn ui_scale_follows_window_and_clamps() {
        assert_eq!(ui_scale_for(DESIGN_SIZE), 1.0);
        assert_eq!(ui_scale_for(DESIGN_SIZE * 2.0), 2.0);
        // Phones in landscape: a small window reaches the lower bound instead of 0.5.
        assert_eq!(ui_scale_for(Vec2::new(400.0, 200.0)), 0.3);
        assert_eq!(ui_scale_for(Vec2::splat(100_000.0)), 3.0);
    }
}
