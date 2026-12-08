//! The puzzle screen: top bar, lesson panel, editor and visualisation containers, and the status bar.
//!
//! Session lifecycle: entering [`Screen::Play`] builds a [`Session`] from [`Selected`] and spawns the
//! layout; leaving it removes the session, and every entity is despawned via [`DespawnOnExit`].

use super::progress::Progress;
use super::theme::{
    ACCENT, BG, GOLD, GREEN, PANEL, PANEL_LIGHT, TEXT, TEXT_DIM, button, primary_button, text,
};
use super::{EditorRoot, Fonts, Levels, Screen, Selected, Session, Sfx, VizRoot};
use crate::quantum::{Cell, Gate, Level};
use bevy::{
    input::mouse::{MouseScrollUnit, MouseWheel},
    picking::hover::Hovered,
    prelude::*,
    ui_widgets::{Activate, observe},
};

/// Pixels scrolled per wheel line.
const LINE_HEIGHT: f32 = 21.0;
/// Layout of the play screen at the 1280 px design width, in logical pixels.
pub const WINDOW_W: f32 = 1280.0;
pub const BODY_PAD: f32 = 12.0;
pub const BODY_GAP: f32 = 12.0;
pub const LESSON_W: f32 = 300.0;
pub const VIZ_W: f32 = 380.0;
pub const EDITOR_PAD: f32 = 16.0;

/// Marker for the status line at the bottom of the screen.
#[derive(Component)]
struct StatusText;

/// Marker for the "Next level" button, shown after a campaign level is solved.
#[derive(Component)]
struct NextLevelButton;

/// Marker for the "Back to menu" button, shown after the last campaign level is solved.
#[derive(Component)]
struct CampaignDoneButton;

/// Marker for the hint paragraph, hidden until "Show hint" is pressed.
#[derive(Component)]
struct HintText;

/// Marker for a panel that scrolls with the mouse wheel while hovered.
#[derive(Component)]
struct WheelScroll;

/// Builds the play screen and its game flow (solving, status bar, navigation).
pub struct PlayPlugin;

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Screen::Play), enter_play)
            .add_systems(OnExit(Screen::Play), exit_play)
            .add_systems(OnEnter(Screen::Reload), restart_play)
            .add_systems(
                Update,
                (detect_solution, update_status_bar, play_escape)
                    .run_if(in_state(Screen::Play))
                    .run_if(resource_exists::<Session>),
            )
            .add_systems(Update, wheel_scroll);
    }
}

/// The puzzle used when the sandbox is opened: three wires, eight columns, every piece available.
fn sandbox_level() -> Level {
    let mut palette: Vec<Cell> = Gate::ALL.iter().map(|&g| Cell::Gate(g)).collect();
    palette.extend([Cell::Control, Cell::Swap]);
    Level {
        id: "sandbox".into(),
        title: "Sandbox".into(),
        concept: "Free play".into(),
        lesson: "Free play. Build any circuit you like on three wires and watch the state change on the right. Nothing is checked, so there is no wrong answer.\n\nPick a piece from the palette and click a slot to place it. Click a placed piece again to remove it.".into(),
        goal: "Build anything you like.".into(),
        hint: String::new(),
        qubits: 3,
        columns: 8,
        palette,
        prep: Vec::new(),
        solution: Vec::new(),
        par: None,
    }
}

/// Builds the session for a selected level index. Falls back to the sandbox for `None` or a bad index.
fn new_session(index: Option<usize>, levels: &[Level]) -> Session {
    let (level_index, level) = match index {
        Some(i) => match levels.get(i) {
            Some(level) => (Some(i), level.clone()),
            None => {
                warn!("no level {i}; opening the sandbox instead");
                (None, sandbox_level())
            }
        },
        None => (None, sandbox_level()),
    };
    let circuit = level.empty_circuit();
    let cursor = circuit.n_columns();
    Session {
        level_index,
        level,
        circuit,
        selected: None,
        cursor,
        solved: false,
        shots: None,
        last_measurement: None,
    }
}

/// The screen Esc and the Back button return to: the level list, or the menu for the sandbox.
fn back_target(session: &Session) -> Screen {
    if session.is_sandbox() {
        Screen::Menu
    } else {
        Screen::LevelSelect
    }
}

fn enter_play(
    mut commands: Commands,
    selected: Res<Selected>,
    levels: Res<Levels>,
    fonts: Res<Fonts>,
) {
    // The session is inserted before the UI is spawned so that the layout reads the real puzzle.
    let session = new_session(selected.0, &levels.0);
    spawn_play_ui(&mut commands, &session, fonts.clone());
    commands.insert_resource(session);
}

fn exit_play(mut commands: Commands) {
    commands.remove_resource::<Session>();
}

fn restart_play(mut next: ResMut<NextState<Screen>>) {
    next.set(Screen::Play);
}

fn spawn_play_ui(commands: &mut Commands, session: &Session, fonts: Fonts) {
    let title = match session.level_index {
        Some(i) => format!("Level {} · {}", i + 1, session.level.title),
        None => "Sandbox".to_owned(),
    };
    commands.spawn((
        DespawnOnExit(Screen::Play),
        Node {
            width: percent(100),
            // Viewport units rather than percent: a percent height here resolved against the content,
            // so the root grew past the window and pushed the status bar off the bottom.
            height: vh(100),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        BackgroundColor(BG),
        children![
            top_bar(title, session.level.concept.clone(), fonts.clone()),
            body(session, fonts.clone()),
            status_bar(fonts),
        ],
    ));
}

fn top_bar(title: String, concept: String, fonts: Fonts) -> impl Bundle + use<> {
    (
        Node {
            width: percent(100),
            height: px(60),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            padding: UiRect::axes(px(16), px(8)),
            column_gap: px(16),
            ..default()
        },
        BackgroundColor(PANEL),
        children![
            (
                button("Back", &fonts),
                observe(
                    |_: On<Activate>,
                     session: Res<Session>,
                     mut next: ResMut<NextState<Screen>>| {
                        next.set(back_target(&session));
                    }
                ),
            ),
            text(title, &fonts.bold, 20.0, TEXT),
            (
                Node {
                    padding: UiRect::axes(px(12), px(4)),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BackgroundColor(PANEL_LIGHT),
                children![text(concept, &fonts.bold, 14.0, GOLD)],
            ),
        ],
    )
}

/// The three columns below the top bar: lesson, editor, visualisation.
fn body(session: &Session, fonts: Fonts) -> impl Bundle + use<> {
    let is_sandbox = session.is_sandbox();
    let lesson = session.level.lesson.clone();
    let goal_heading = if is_sandbox { "HOW IT WORKS" } else { "GOAL" };
    let goal = session.level.goal.clone();
    let hint = session.level.hint.clone();
    (
        Node {
            width: percent(100),
            flex_grow: 1.0,
            // Start from zero so the row takes exactly the height left over, whatever its content.
            flex_basis: px(0),
            min_height: px(0),
            flex_direction: FlexDirection::Row,
            column_gap: px(BODY_GAP),
            padding: UiRect::all(px(BODY_PAD)),
            ..default()
        },
        children![
            lesson_panel(lesson, goal_heading, goal, hint, is_sandbox, fonts.clone()),
            (
                EditorRoot,
                WheelScroll,
                Hovered::default(),
                ScrollPosition::default(),
                Node {
                    flex_grow: 1.0,
                    min_width: px(0),
                    min_height: px(0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(EDITOR_PAD)),
                    border_radius: BorderRadius::all(px(12)),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                BackgroundColor(PANEL),
            ),
            (
                VizRoot,
                Node {
                    width: px(VIZ_W),
                    flex_shrink: 0.0,
                    min_width: px(0),
                    min_height: px(0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(EDITOR_PAD)),
                    border_radius: BorderRadius::all(px(12)),
                    ..default()
                },
                BackgroundColor(PANEL),
            ),
        ],
    )
}

/// The scrollable left panel: lesson text, goal, hint (or free-play legend in the sandbox).
fn lesson_panel(
    lesson: String,
    goal_heading: &'static str,
    goal: String,
    hint: String,
    is_sandbox: bool,
    fonts: Fonts,
) -> impl Bundle + use<> {
    let (hint_display, legend_display) = if is_sandbox {
        (Display::None, Display::Flex)
    } else {
        (Display::Flex, Display::None)
    };
    (
        WheelScroll,
        Hovered::default(),
        ScrollPosition::default(),
        Node {
            width: px(LESSON_W),
            flex_shrink: 0.0,
            min_height: px(0),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(18)),
            row_gap: px(12),
            border_radius: BorderRadius::all(px(12)),
            overflow: Overflow::scroll_y(),
            ..default()
        },
        BackgroundColor(PANEL),
        children![
            text(lesson, &fonts.regular, 17.0, TEXT),
            text(goal_heading, &fonts.bold, 14.0, ACCENT),
            text(goal, &fonts.regular, 18.0, TEXT),
            (
                Node {
                    display: hint_display,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(10),
                    ..default()
                },
                children![
                    (
                        button("Show hint", &fonts),
                        observe(
                            |_: On<Activate>, mut hints: Query<&mut Node, With<HintText>>| {
                                for mut node in &mut hints {
                                    node.display = Display::Flex;
                                }
                            }
                        ),
                    ),
                    (
                        HintText,
                        Node {
                            display: Display::None,
                            padding: UiRect::all(px(12)),
                            border_radius: BorderRadius::all(px(10)),
                            ..default()
                        },
                        BackgroundColor(PANEL_LIGHT),
                        children![text(hint, &fonts.regular, 16.0, GOLD)],
                    ),
                ],
            ),
            (
                Node {
                    display: legend_display,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(8),
                    ..default()
                },
                children![
                    text("GATES", &fonts.bold, 14.0, ACCENT),
                    text(gate_legend(), &fonts.regular, 15.0, TEXT_DIM),
                ],
            ),
        ],
    )
}

/// One line per palette piece, using each gate's own name and description.
fn gate_legend() -> String {
    let mut lines: Vec<String> = Gate::ALL
        .iter()
        .map(|g| format!("{}  {}: {}", g.label(), g.name(), g.description()))
        .collect();
    lines
        .push("●  Control: the gate in the same column only happens if this wire is 1.".to_owned());
    lines.push("×  Swap: exchanges two wires. Needs two × in one column.".to_owned());
    lines.join("\n\n")
}

/// Status line plus the buttons that appear once a level is solved.
fn status_bar(fonts: Fonts) -> impl Bundle + use<> {
    (
        Node {
            width: percent(100),
            height: px(64),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            padding: UiRect::axes(px(16), px(10)),
            column_gap: px(12),
            ..default()
        },
        BackgroundColor(PANEL),
        children![
            (
                Node {
                    flex_grow: 1.0,
                    min_width: px(0),
                    ..default()
                },
                children![(
                    StatusText,
                    text(String::new(), &fonts.regular, 18.0, TEXT_DIM)
                )],
            ),
            (
                NextLevelButton,
                primary_button("Next level", &fonts),
                observe(next_level),
            ),
            (
                CampaignDoneButton,
                primary_button("Back to menu", &fonts),
                observe(|_: On<Activate>, mut next: ResMut<NextState<Screen>>| {
                    next.set(Screen::Menu);
                }),
            ),
        ],
    )
}

fn next_level(
    _: On<Activate>,
    session: Res<Session>,
    mut selected: ResMut<Selected>,
    mut next: ResMut<NextState<Screen>>,
) {
    if let Some(index) = session.level_index {
        selected.0 = Some(index + 1);
        next.set(Screen::Reload);
    }
}

/// Recomputes whether the circuit solves the level, and records the result when it changes.
fn detect_solution(
    mut session: ResMut<Session>,
    mut progress: ResMut<Progress>,
    mut sfx: MessageWriter<Sfx>,
) {
    if !session.is_changed() {
        return;
    }
    let solved = !session.is_sandbox() && session.level.is_solved_by(&session.circuit);
    if solved != session.solved {
        // Write without triggering change detection, so this system does not re-run on its own write.
        session.bypass_change_detection().solved = solved;
        if solved {
            let id = session.level.id.clone();
            // Only mark when new: `mark_completed` needs a mutable borrow, which would rewrite the save file.
            if !progress.is_completed(&id) {
                progress.mark_completed(&id);
            }
            sfx.write(Sfx::Success);
        }
    }
}

/// Keeps the status line and the next/finish buttons in step with the session.
fn update_status_bar(
    session: Res<Session>,
    levels: Res<Levels>,
    mut status: Query<(&mut Text, &mut TextColor), With<StatusText>>,
    mut next_button: Query<&mut Node, (With<NextLevelButton>, Without<CampaignDoneButton>)>,
    mut done_button: Query<&mut Node, (With<CampaignDoneButton>, Without<NextLevelButton>)>,
) {
    let is_last = session.level_index.is_some_and(|i| i + 1 >= levels.0.len());
    let gates = session.circuit.gate_count();

    let (line, color) = if session.is_sandbox() {
        (
            "Free play: nothing is checked. Build anything you like.".to_owned(),
            TEXT_DIM,
        )
    } else if session.solved {
        let par = session
            .level
            .par
            .map_or_else(|| "?".to_owned(), |p| p.to_string());
        let headline = if is_last {
            "Campaign complete!"
        } else {
            "Solved!"
        };
        (format!("✓ {headline}  {gates} pieces (par {par})"), GREEN)
    } else {
        (format!("Goal: {}", session.level.goal), TEXT_DIM)
    };

    for (mut label, mut label_color) in &mut status {
        if label.0 != line {
            label.0 = line.clone();
        }
        if label_color.0 != color {
            label_color.0 = color;
        }
    }

    let show_next = session.solved && !session.is_sandbox() && !is_last;
    let show_done = session.solved && is_last;
    for mut node in &mut next_button {
        set_shown(&mut node, show_next);
    }
    for mut node in &mut done_button {
        set_shown(&mut node, show_done);
    }
}

/// Shows or hides a button by its layout display, so a hidden button takes no space.
fn set_shown(node: &mut Node, shown: bool) {
    let wanted = if shown { Display::Flex } else { Display::None };
    if node.display != wanted {
        node.display = wanted;
    }
}

fn play_escape(
    keys: Res<ButtonInput<KeyCode>>,
    mut session: ResMut<Session>,
    mut next: ResMut<NextState<Screen>>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        // Esc first puts down a held palette piece; only otherwise does it leave the screen.
        if session.selected.is_some() {
            session.selected = None;
            return;
        }
        next.set(back_target(&session));
    }
}

/// Scrolls whichever [`WheelScroll`] panel the pointer is over, clamped to its content.
fn wheel_scroll(
    mut wheel: MessageReader<MouseWheel>,
    mut panels: Query<(&Hovered, &mut ScrollPosition, &ComputedNode), With<WheelScroll>>,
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
        let max = ((computed.content_size() - computed.size()) * computed.inverse_scale_factor())
            .y
            .max(0.0);
        position.y = (position.y - dy).clamp(0.0, max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_has_every_piece() {
        let level = sandbox_level();
        assert_eq!(level.palette.len(), Gate::ALL.len() + 2);
        assert!(level.palette.contains(&Cell::Swap));
        assert!(level.palette.contains(&Cell::Control));
    }

    #[test]
    fn bad_index_falls_back_to_sandbox() {
        let levels = vec![sandbox_level()];
        let session = new_session(Some(5), &levels);
        assert!(session.is_sandbox());
    }
}
