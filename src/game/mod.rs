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
use bevy::{
    ecs::system::RunSystemOnce,
    input::mouse::{MouseScrollUnit, MouseWheel},
    picking::hover::Hovered,
    prelude::*,
    ui::ScrollPosition,
    window::PrimaryWindow,
};

/// The size the UI is designed for, in logical pixels. The UI scales with the window relative to it.
pub const DESIGN_SIZE: Vec2 = Vec2::new(1280.0, 800.0);
/// Width, in design units, of a phone in portrait (and height in landscape). Phone UIs are laid out in
/// this design space and [`UiScale`] maps it onto the real screen.
pub const PHONE_DESIGN: f32 = 400.0;
/// Shortest logical side at or above which the desktop (wide) layout is used.
pub const WIDE_MIN_SHORT_SIDE: f32 = 600.0;

/// Which arrangement of the UI is in use, chosen from the logical window size.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LayoutMode {
    /// Desktops and tablets: the three-column design at 1280x800.
    #[default]
    Wide,
    /// Phones held upright: one column that scrolls.
    PhonePortrait,
    /// Phones held sideways: editor on the left, visualisation on the right.
    PhoneLandscape,
}

/// When present, the UI is laid out for this logical size instead of the primary window's size.
/// Used by the headless screenshot harness and tests, which have no window.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct ViewportOverride(pub Vec2);

/// Extra factor on [`UiScale`] for the screenshot harness: it draws `density` times as many pixels
/// per logical pixel, so the image is sharper while the layout (in design units) is unchanged.
/// A real window gets its pixel density from the window itself and does not use this.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct PixelDensity(pub f32);

impl Default for PixelDensity {
    fn default() -> Self {
        PixelDensity(1.0)
    }
}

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
            .init_resource::<LayoutMode>()
            .init_resource::<UiMetrics>()
            // The layout is settled in PreUpdate, before any Update system queues commands on UI
            // entities, so a rebuild never races with a command that targets the old entities.
            .add_systems(
                PreUpdate,
                (
                    scale_ui,
                    rebuild_screen.run_if(resource_changed::<UiMetrics>),
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (theme::restyle_buttons, wheel_scroll::<WheelScroll>),
            );
    }
}

/// The layout mode and UI scale for a logical viewport of `size`.
///
/// A short side of at least [`WIDE_MIN_SHORT_SIDE`] is a desktop or tablet and uses the wide layout,
/// scaled as before. Anything narrower is a phone: upright when it is taller than it is wide,
/// otherwise sideways. Phone scales map the 400-unit design side onto the screen's short side.
pub fn layout_for(size: Vec2) -> (LayoutMode, f32) {
    let short = size.x.min(size.y);
    if short >= WIDE_MIN_SHORT_SIDE {
        (LayoutMode::Wide, ui_scale_for(size))
    } else if size.y >= size.x {
        (LayoutMode::PhonePortrait, size.x / PHONE_DESIGN)
    } else {
        (LayoutMode::PhoneLandscape, size.y / PHONE_DESIGN)
    }
}

/// The UI scale for a window of `size` logical pixels: the smaller of the width and height ratios to
/// [`DESIGN_SIZE`], clamped to 0.3..=3.0.
pub fn ui_scale_for(size: Vec2) -> f32 {
    (size.x / DESIGN_SIZE.x)
        .min(size.y / DESIGN_SIZE.y)
        .clamp(0.3, 3.0)
}

/// Applies [`layout_for`] to the viewport: sets [`UiScale`], [`LayoutMode`] and [`UiMetrics`].
///
/// The viewport is [`ViewportOverride`] when present, otherwise the primary window. With neither (a
/// headless app) nothing changes.
fn scale_ui(
    windows: Query<&Window, With<PrimaryWindow>>,
    viewport: Option<Res<ViewportOverride>>,
    density: Option<Res<PixelDensity>>,
    ui_scale: Option<ResMut<UiScale>>,
    mut mode: ResMut<LayoutMode>,
    mut metrics: ResMut<UiMetrics>,
) {
    let size = match (viewport, windows.single()) {
        (Some(viewport), _) => viewport.0,
        (None, Ok(window)) => window.size(),
        (None, Err(_)) => return,
    };
    let (new_mode, scale) = layout_for(size);
    let density = density.map_or(1.0, |d| d.0);
    if let Some(mut ui_scale) = ui_scale
        && ui_scale.0 != scale * density
    {
        ui_scale.0 = scale * density;
    }
    // Compare first, so the resources are only marked changed when something really changed.
    if *mode != new_mode {
        *mode = new_mode;
    }
    // Only a mode or width change rebuilds the screen. Every layout reads the width, never the height,
    // so a phone's browser bar coming and going does not rebuild anything.
    let new_metrics = UiMetrics::new(new_mode, size, scale);
    if metrics.mode != new_metrics.mode || (metrics.design.x - new_metrics.design.x).abs() > 0.5 {
        *metrics = new_metrics;
    }
}

/// Rebuilds the UI of the current screen after [`UiMetrics`] changed, for example on rotation.
///
/// Only the screen's own entities are despawned and spawned again. The [`Session`] is never touched,
/// and neither is the lesson state, so the player's circuit, held piece, cursor and measurements
/// survive. Screen entry (and its one-off effects, like opening the lesson) is not run again.
fn rebuild_screen(world: &mut World) {
    let screen = *world.resource::<State<Screen>>().get();
    let stale: Vec<Entity> = world
        .query::<(Entity, &DespawnOnExit<Screen>)>()
        .iter(world)
        .filter(|(_, owner)| owner.0 == screen)
        .map(|(entity, _)| entity)
        .collect();
    for entity in stale {
        world.entity_mut(entity).despawn();
    }
    match screen {
        Screen::Menu => {
            let _ = world.run_system_once(menu::spawn_menu);
        }
        Screen::LevelSelect => {
            let _ = world.run_system_once(menu::spawn_level_select);
        }
        Screen::Play => {
            if world.contains_resource::<Session>() {
                viz::release_render_target(world);
                let _ = world.run_system_once(play::rebuild_play);
            }
        }
        Screen::Reload => {}
    }
}

/// The UI layout in design units for the current [`LayoutMode`].
///
/// `play`, `editor`, `viz` and `menu` read every size that differs between the wide and phone layouts
/// through this, so that no screen code branches on the mode itself. Wide values are the original
/// constants, so the desktop layout does not change.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct UiMetrics {
    /// The layout in use.
    pub mode: LayoutMode,
    /// The size of the UI in design units: the logical size divided by [`UiScale`]. Always
    /// [`DESIGN_SIZE`] in wide mode, so that resizing a desktop window does not rebuild the UI. Only
    /// the width matters to the layouts; the height is kept for information.
    pub design: Vec2,
}

impl Default for UiMetrics {
    fn default() -> Self {
        UiMetrics {
            mode: LayoutMode::Wide,
            design: DESIGN_SIZE,
        }
    }
}

impl UiMetrics {
    /// The metrics for a viewport of `logical` pixels shown at `scale`.
    pub fn new(mode: LayoutMode, logical: Vec2, scale: f32) -> Self {
        let design = match mode {
            LayoutMode::Wide => DESIGN_SIZE,
            _ => logical / scale,
        };
        UiMetrics { mode, design }
    }

    /// Whether this is a phone layout (either orientation).
    pub fn is_phone(&self) -> bool {
        self.mode != LayoutMode::Wide
    }

    /// Whether this is the sideways phone layout.
    pub fn is_landscape(&self) -> bool {
        self.mode == LayoutMode::PhoneLandscape
    }

    /// `wide` on desktops, `phone` on phones.
    pub fn pick<T>(&self, wide: T, phone: T) -> T {
        if self.is_phone() { phone } else { wide }
    }

    /// Padding between the screen edge and the body, in design units.
    pub fn body_pad(&self) -> f32 {
        self.pick(crate::game::play::BODY_PAD, 4.0)
    }

    /// Gap between the editor and visualisation panels.
    pub fn body_gap(&self) -> f32 {
        self.pick(crate::game::play::BODY_GAP, 6.0)
    }

    /// Padding inside the editor and visualisation panels.
    pub fn panel_pad(&self) -> f32 {
        self.pick(crate::game::play::EDITOR_PAD, 6.0)
    }

    /// Corner radius of panels.
    pub fn radius(&self) -> f32 {
        self.pick(12.0, 8.0)
    }

    /// Height of the top bar of the play screen.
    pub fn top_bar_h(&self) -> f32 {
        self.pick(60.0, 44.0)
    }

    /// Width of the editor panel. In portrait it is the full body width. In landscape it is 56% of
    /// the body, and the visualisation takes the rest. Not used in wide mode, where the editor flexes.
    pub fn editor_w(&self) -> f32 {
        let inner = self.design.x - 2.0 * self.body_pad();
        if self.is_landscape() {
            (inner - self.body_gap()) * 0.56
        } else {
            inner
        }
    }

    /// Width of the visualisation panel: fixed at 380 in wide mode, the full body in portrait, and the
    /// remaining 44% in landscape.
    pub fn viz_w(&self) -> f32 {
        if !self.is_phone() {
            crate::game::play::VIZ_W
        } else if self.is_landscape() {
            let inner = self.design.x - 2.0 * self.body_pad() - self.body_gap();
            inner - self.editor_w()
        } else {
            self.design.x - 2.0 * self.body_pad()
        }
    }

    /// Width inside the visualisation panel, where the Bloch spheres and the chart are drawn.
    pub fn viz_inner_w(&self) -> f32 {
        self.viz_w() - 2.0 * self.panel_pad()
    }

    /// Padding inside a board slot's frame (wide: 16, phone: 6).
    pub fn board_pad(&self) -> f32 {
        self.pick(crate::game::editor::BOARD_PAD, 6.0)
    }

    /// Width of the wire label column (wide: "q0 |0⟩", phone: "q0") and the gap after it.
    pub fn label_w(&self) -> f32 {
        self.pick(crate::game::editor::LABEL_W, 22.0)
    }

    /// Gap between the wire label and the first slot.
    pub fn label_gap(&self) -> f32 {
        self.pick(crate::game::editor::LABEL_GAP, 4.0)
    }

    /// The width available to one wire of the board, from the editor panel's width.
    pub fn board_wire_w(&self) -> f32 {
        if !self.is_phone() {
            return crate::game::editor::BOARD_WIRE_W;
        }
        let editor_inner = self.editor_w() - 2.0 * self.panel_pad();
        editor_inner - 2.0 * self.board_pad() - self.label_w() - self.label_gap()
    }

    /// Height of the probability chart's bar area, in logical units.
    pub fn chart_h(&self) -> f32 {
        self.pick(120.0, 80.0)
    }

    /// Slot size limits and gap rule for the board.
    pub fn board_fit(&self) -> crate::game::editor::BoardFit {
        crate::game::editor::BoardFit::for_mode(self.is_phone())
    }
}

/// Marks a scroll container that scrolls with the mouse wheel while the pointer is over it.
#[derive(Component)]
pub struct WheelScroll;

/// Scrolls whichever `M` panel the pointer is over, clamped to its content.
pub fn wheel_scroll<M: Component>(
    mut wheel: MessageReader<MouseWheel>,
    mut panels: Query<(&Hovered, &mut ScrollPosition, &ComputedNode), With<M>>,
) {
    let mut dy = 0.0;
    for event in wheel.read() {
        dy += match event.unit {
            MouseScrollUnit::Line => event.y * LINE_HEIGHT,
            MouseScrollUnit::Pixel => event.y,
        };
    }
    if dy == 0.0 {
        return;
    }
    for (hovered, mut position, computed) in &mut panels {
        if !hovered.get() {
            continue;
        }
        position.y = scroll_by(position.y, -dy, max_scroll_y(computed));
    }
}

/// Pixels scrolled per wheel line.
pub const LINE_HEIGHT: f32 = 21.0;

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
    fn layout_modes_for_common_viewports() {
        let mode = |w: f32, h: f32| layout_for(Vec2::new(w, h)).0;
        assert_eq!(mode(1280.0, 800.0), LayoutMode::Wide);
        // An iPad keeps the wide layout, scaled down.
        assert_eq!(mode(1180.0, 820.0), LayoutMode::Wide);
        assert_eq!(mode(390.0, 844.0), LayoutMode::PhonePortrait);
        assert_eq!(mode(360.0, 740.0), LayoutMode::PhonePortrait);
        assert_eq!(mode(844.0, 390.0), LayoutMode::PhoneLandscape);
        assert_eq!(mode(932.0, 430.0), LayoutMode::PhoneLandscape);
    }

    #[test]
    fn layout_scales_map_the_design_side_to_the_screen() {
        // Desktop: the old rule, unchanged.
        let (wide, scale) = layout_for(DESIGN_SIZE);
        assert_eq!((wide, scale), (LayoutMode::Wide, 1.0));
        assert_eq!(layout_for(Vec2::new(1180.0, 820.0)).1, 1180.0 / 1280.0);
        // Phones: 400 units across when upright, 400 high when sideways.
        let (_, scale) = layout_for(Vec2::new(390.0, 844.0));
        assert!((scale - 0.975).abs() < 1e-6);
        assert!(
            (844.0 / scale - 865.6).abs() < 0.5,
            "design height {}",
            844.0 / scale
        );
        let (_, scale) = layout_for(Vec2::new(844.0, 390.0));
        assert!((390.0 / scale - 400.0).abs() < 1e-3);
        assert!((844.0 / scale - 865.6).abs() < 0.5);
        let (_, scale) = layout_for(Vec2::new(360.0, 740.0));
        assert!((scale - 0.9).abs() < 1e-6);
    }

    #[test]
    fn metrics_keep_the_wide_values_and_size_phone_columns() {
        let wide = UiMetrics::new(LayoutMode::Wide, Vec2::new(1920.0, 1080.0), 1.5);
        assert_eq!(
            wide.design, DESIGN_SIZE,
            "wide design size ignores the window"
        );
        assert_eq!(wide.board_wire_w(), crate::game::editor::BOARD_WIRE_W);
        assert_eq!(wide.viz_inner_w(), crate::game::viz::COLUMN_INNER_W);
        assert_eq!(wide.chart_h(), 120.0);

        let portrait = UiMetrics::new(LayoutMode::PhonePortrait, Vec2::new(390.0, 844.0), 0.975);
        assert!(!portrait.is_landscape() && portrait.is_phone());
        assert!((portrait.design.x - 400.0).abs() < 1e-3);
        // The editor takes the body's full width, and the viz panel does too, one under the other.
        assert_eq!(portrait.viz_w(), portrait.editor_w());
        assert!(portrait.viz_inner_w() > 300.0 && portrait.chart_h() == 80.0);

        let landscape = UiMetrics::new(LayoutMode::PhoneLandscape, Vec2::new(844.0, 390.0), 0.975);
        // 56% editor, 44% visualisation, with the body gap between them.
        let body = landscape.design.x - 2.0 * landscape.body_pad() - landscape.body_gap();
        assert!((landscape.editor_w() / body - 0.56).abs() < 1e-4);
        assert!((landscape.viz_w() / body - 0.44).abs() < 1e-4);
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
