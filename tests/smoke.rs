//! Headless smoke test for the game shell: runs the real `GamePlugin` systems without a window,
//! renderer or audio device, so runtime panics (system param conflicts, missing resources) surface here.

use bevy::{
    asset::AssetPlugin, audio::AudioSource, image::Image, input::InputPlugin, prelude::*,
    state::app::StatesPlugin, text::Font,
};
use qubit_quest::game::{
    EditorRoot, GamePlugin, Levels, Screen, Selected, Session, VizRoot, progress::Progress,
};
use qubit_quest::quantum::Circuit;

/// An `App` with the game plugin and just enough of Bevy to run its systems headlessly.
///
/// Sets `QUBIT_QUEST_DATA_DIR` to a fresh temporary directory, so progress never touches the
/// real save file. Call it before any other test that uses `GamePlugin`.
pub fn headless_test_app() -> App {
    let dir = std::env::temp_dir().join(format!("qubit-quest-test-{}", std::process::id()));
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

fn current(app: &App) -> Screen {
    *app.world().resource::<State<Screen>>().get()
}

fn count<C: Component>(app: &mut App) -> usize {
    app.world_mut()
        .query_filtered::<(), With<C>>()
        .iter(app.world())
        .count()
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

#[test]
fn game_flow_runs_headless() {
    let mut app = headless_test_app();

    frames(&mut app, 3);
    assert_eq!(current(&app), Screen::Menu);
    assert!(!app.world().contains_resource::<Session>());

    go(&mut app, Screen::LevelSelect);
    assert_eq!(current(&app), Screen::LevelSelect);

    // Open level 0 and check the play screen layout.
    app.world_mut().resource_mut::<Selected>().0 = Some(0);
    go(&mut app, Screen::Play);
    assert!(app.world().contains_resource::<Session>());
    assert_eq!(count::<EditorRoot>(&mut app), 1);
    assert_eq!(count::<VizRoot>(&mut app), 1);
    assert_eq!(app.world().resource::<Session>().level_index, Some(0));
    assert!(!app.world().resource::<Session>().solved);

    // Solve it: the solve detection should mark the level completed.
    let solution = solution_circuit(&app, 0);
    app.world_mut().resource_mut::<Session>().circuit = solution;
    frames(&mut app, 2);
    let level_id = app.world().resource::<Levels>().0[0].id.clone();
    assert!(app.world().resource::<Session>().solved);
    assert!(app.world().resource::<Progress>().is_completed(&level_id));

    // Restart the play screen with level 1 via the Reload screen.
    app.world_mut().resource_mut::<Selected>().0 = Some(1);
    go(&mut app, Screen::Reload);
    assert_eq!(current(&app), Screen::Play);
    {
        let session = app.world().resource::<Session>();
        assert_eq!(session.level_index, Some(1));
        assert!(!session.solved);
    }
    assert_eq!(count::<EditorRoot>(&mut app), 1);

    // Sandbox: no solving, still one editor container.
    app.world_mut().resource_mut::<Selected>().0 = None;
    go(&mut app, Screen::Reload);
    assert!(app.world().resource::<Session>().is_sandbox());
    assert_eq!(count::<EditorRoot>(&mut app), 1);

    // Back to the menu: the session is gone and the play entities are despawned.
    go(&mut app, Screen::Menu);
    assert_eq!(current(&app), Screen::Menu);
    assert!(!app.world().contains_resource::<Session>());
    assert_eq!(count::<EditorRoot>(&mut app), 0);
    assert_eq!(count::<VizRoot>(&mut app), 0);
}
