//! Headless test of the visualisation column: runs the real `VizPlugin` systems on the Play screen
//! for several puzzles, mutates the circuit and measurements, and checks that nothing panics and
//! that everything is cleaned up on leaving the screen.

use bevy::{
    asset::AssetPlugin, audio::AudioSource, image::Image, input::InputPlugin, prelude::*,
    state::app::StatesPlugin, text::Font,
};
use qubit_quest::game::{GamePlugin, Levels, Screen, Selected, Session, VizRoot, viz::Bar};
use qubit_quest::quantum::{Cell, Circuit, Gate};

/// An `App` with the game plugin and just enough of Bevy to run its systems headlessly.
fn headless_test_app() -> App {
    let dir = std::env::temp_dir().join(format!("qubit-quest-viz-test-{}", std::process::id()));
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

/// Opens the play screen on the given selection (`None` is the sandbox) and runs a few frames.
fn open(app: &mut App, selection: Option<usize>) {
    app.world_mut().resource_mut::<Selected>().0 = selection;
    go(app, Screen::Play);
    frames(app, 10);
}

/// Index of the campaign level with the given id.
fn level_index(app: &App, id: &str) -> usize {
    app.world()
        .resource::<Levels>()
        .0
        .iter()
        .position(|l| l.id == id)
        .unwrap_or_else(|| panic!("no level named {id}"))
}

/// The reference solution of a level, laid out across all of the level's columns.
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

fn set_circuit(app: &mut App, circuit: Circuit) {
    app.world_mut().resource_mut::<Session>().circuit = circuit;
}

#[test]
fn visualisation_runs_on_every_kind_of_puzzle() {
    let mut app = headless_test_app();
    frames(&mut app, 3);

    // Level 0 has one qubit: two bars.
    open(&mut app, Some(0));
    assert_eq!(count::<VizRoot>(&mut app), 1);
    assert_eq!(count::<Bar>(&mut app), 2);
    assert_eq!(count::<Camera3d>(&mut app), 1);

    // Placing H on qubit 0 changes the state; the bars and Bloch arrows must follow.
    let mut circuit = app.world().resource::<Session>().circuit.clone();
    circuit.set(0, 0, Cell::Gate(Gate::H));
    set_circuit(&mut app, circuit);
    frames(&mut app, 10);
    assert_eq!(count::<Bar>(&mut app), 2);

    // The Bell level: two qubits, four bars, with a target. Play the reference solution.
    go(&mut app, Screen::Menu);
    assert_eq!(count::<Camera3d>(&mut app), 0);
    let bell = level_index(&app, "bell");
    open(&mut app, Some(bell));
    assert_eq!(count::<Bar>(&mut app), 4);
    assert!(app.world().resource::<Session>().target_state().is_some());
    let solution = solution_circuit(&app, bell);
    set_circuit(&mut app, solution);
    frames(&mut app, 10);
    assert_eq!(count::<Bar>(&mut app), 4);

    // Measurements and shots decorate the chart.
    {
        let mut session = app.world_mut().resource_mut::<Session>();
        session.shots = Some(vec![47, 0, 0, 53]);
        session.last_measurement = Some(3);
    }
    frames(&mut app, 10);
    assert_eq!(count::<Bar>(&mut app), 4);

    // The GHZ level: three qubits, eight bars.
    go(&mut app, Screen::Menu);
    let ghz = level_index(&app, "ghz");
    open(&mut app, Some(ghz));
    assert_eq!(count::<Bar>(&mut app), 8);
    let solution = solution_circuit(&app, ghz);
    set_circuit(&mut app, solution);
    frames(&mut app, 10);
    assert_eq!(count::<Bar>(&mut app), 8);

    // The sandbox: three qubits, no target.
    go(&mut app, Screen::Menu);
    open(&mut app, None);
    assert!(app.world().resource::<Session>().is_sandbox());
    assert_eq!(count::<Bar>(&mut app), 8);
    let mut circuit = app.world().resource::<Session>().circuit.clone();
    circuit.set(0, 0, Cell::Gate(Gate::H));
    circuit.set(1, 0, Cell::Gate(Gate::H));
    set_circuit(&mut app, circuit);
    frames(&mut app, 10);
    assert_eq!(count::<Bar>(&mut app), 8);

    // Leaving the play screen removes every visualisation entity, including the 3D camera.
    go(&mut app, Screen::Menu);
    assert_eq!(count::<VizRoot>(&mut app), 0);
    assert_eq!(count::<Bar>(&mut app), 0);
    assert_eq!(count::<Camera3d>(&mut app), 0);
    assert!(!app.world().contains_resource::<Session>());
}
