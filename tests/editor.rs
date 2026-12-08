//! Headless tests for the circuit editor: runs the real `GamePlugin` without a window and drives the
//! session the way a click would (through the editor's pure click logic).

use bevy::{
    asset::AssetPlugin, audio::AudioSource, image::Image, input::InputPlugin, prelude::*,
    state::app::StatesPlugin, text::Font,
};
use qubit_quest::game::{
    EditorRoot, GamePlugin, Levels, Screen, Selected, Session,
    editor::{Slot, click_slot},
};
use qubit_quest::quantum::{Cell, Circuit};

/// An `App` with the game plugin and just enough of Bevy to run its systems headlessly.
///
/// Sets `QUBIT_QUEST_DATA_DIR` to a fresh temporary directory, so progress never touches the
/// real save file.
fn headless_test_app() -> App {
    let dir = std::env::temp_dir().join(format!("qubit-quest-editor-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // SAFETY: called from test code before the app is built; no other thread reads the environment here.
    unsafe { std::env::set_var("QUBIT_QUEST_DATA_DIR", &dir) };

    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        StatesPlugin,
        AssetPlugin::default(),
        InputPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_asset::<AudioSource>()
    .init_asset::<Mesh>()
    .init_asset::<StandardMaterial>()
    .add_plugins(GamePlugin);
    app
}

fn frames(app: &mut App, n: usize) {
    for _ in 0..n {
        app.update();
    }
}

fn go(app: &mut App, screen: Screen) {
    app.world_mut()
        .resource_mut::<NextState<Screen>>()
        .set(screen);
    frames(app, 3);
}

fn count<C: Component>(app: &mut App) -> usize {
    app.world_mut()
        .query_filtered::<(), With<C>>()
        .iter(app.world())
        .count()
}

/// Index of the campaign level with the given id.
fn level_index(app: &App, id: &str) -> usize {
    app.world()
        .resource::<Levels>()
        .0
        .iter()
        .position(|level| level.id == id)
        .unwrap_or_else(|| panic!("no level '{id}'"))
}

/// Opens a campaign level on the play screen and runs a few frames.
fn open_level(app: &mut App, index: Option<usize>) {
    app.world_mut().resource_mut::<Selected>().0 = index;
    go(app, Screen::Play);
    assert_eq!(count::<EditorRoot>(app), 1);
}

/// Clicks every cell of `circuit` in turn, holding the matching palette piece, as a player would.
fn build_by_clicking(app: &mut App, circuit: &Circuit) {
    let mut session = app.world_mut().resource_mut::<Session>();
    for col in 0..circuit.n_columns() {
        for qubit in 0..circuit.n_qubits() {
            let cell = circuit.get(col, qubit);
            if cell == Cell::Empty {
                continue;
            }
            session.selected = Some(cell);
            let sfx = click_slot(&mut session, col, qubit, false);
            assert!(sfx.is_some());
        }
    }
    session.selected = None;
}

/// The reference solution of a level, laid out across the level's columns.
fn solution_circuit(app: &App, index: usize) -> Circuit {
    let level = &app.world().resource::<Levels>().0[index];
    let mut circuit = level.empty_circuit();
    for (col, column) in level.solution.iter().enumerate() {
        for (qubit, cell) in column.iter().enumerate() {
            circuit.set(col, qubit, *cell);
        }
    }
    circuit
}

#[test]
fn board_has_one_slot_per_wire_and_column() {
    let mut app = headless_test_app();
    let bell = level_index(&app, "bell");
    open_level(&mut app, Some(bell));

    let (qubits, columns) = {
        let session = app.world().resource::<Session>();
        (session.circuit.n_qubits(), session.circuit.n_columns())
    };
    assert_eq!(qubits, 2);
    assert_eq!(count::<Slot>(&mut app), qubits * columns);
}

#[test]
fn building_the_solution_by_clicking_solves_the_level() {
    let mut app = headless_test_app();
    let bell = level_index(&app, "bell");
    open_level(&mut app, Some(bell));

    let solution = solution_circuit(&app, bell);
    build_by_clicking(&mut app, &solution);
    frames(&mut app, 2);

    let session = app.world().resource::<Session>();
    assert_eq!(session.circuit, solution);
    assert!(session.solved, "the reference solution should solve 'bell'");
    assert_eq!(session.cursor, session.circuit.n_columns());
    assert!(session.shots.is_none());
    assert!(session.last_measurement.is_none());
}

#[test]
fn editing_after_a_measurement_clears_it() {
    let mut app = headless_test_app();
    let bell = level_index(&app, "bell");
    open_level(&mut app, Some(bell));

    {
        let mut session = app.world_mut().resource_mut::<Session>();
        session.last_measurement = Some(1);
        session.shots = Some(vec![50, 50, 0, 0]);
        session.cursor = 0;
    }
    {
        let mut session = app.world_mut().resource_mut::<Session>();
        session.selected = Some(Cell::Gate(qubit_quest::quantum::Gate::H));
        assert_eq!(
            click_slot(&mut session, 0, 0, false),
            Some(qubit_quest::game::Sfx::Place)
        );
    }
    frames(&mut app, 2);

    let session = app.world().resource::<Session>();
    assert!(session.shots.is_none());
    assert!(session.last_measurement.is_none());
    assert_eq!(session.cursor, session.circuit.n_columns());
}

#[test]
fn sandbox_and_prep_levels_render_and_survive_frames() {
    let mut app = headless_test_app();

    // A level with fixed prep columns: the board still has one editable slot per wire and column.
    let prep = app
        .world()
        .resource::<Levels>()
        .0
        .iter()
        .position(|level| !level.prep.is_empty())
        .expect("some level has prep columns");
    open_level(&mut app, Some(prep));
    let (qubits, columns) = {
        let session = app.world().resource::<Session>();
        assert!(!session.level.prep.is_empty());
        (session.circuit.n_qubits(), session.circuit.n_columns())
    };
    assert_eq!(count::<Slot>(&mut app), qubits * columns);
    frames(&mut app, 5);

    // Some clicks, including a refused one on an empty slot and a right-click removal.
    {
        let mut session = app.world_mut().resource_mut::<Session>();
        assert!(click_slot(&mut session, 0, 0, false).is_some());
        session.selected = Some(Cell::Gate(qubit_quest::quantum::Gate::X));
        click_slot(&mut session, 0, 0, false);
        click_slot(&mut session, 0, 0, true);
    }
    frames(&mut app, 3);

    // Sandbox: nothing is checked and there is still one slot per wire and column.
    go(&mut app, Screen::Menu);
    open_level(&mut app, None);
    let sandbox_columns = app.world().resource::<Session>().circuit.n_columns();
    assert_eq!(count::<Slot>(&mut app), 3 * sandbox_columns);
    frames(&mut app, 5);
    assert!(!app.world().resource::<Session>().solved);

    // Leaving the screen removes the editor entities.
    go(&mut app, Screen::Menu);
    assert_eq!(count::<EditorRoot>(&mut app), 0);
    assert_eq!(count::<Slot>(&mut app), 0);
}
