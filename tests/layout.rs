//! Headless test of the phone layouts: rotating the device rebuilds the play screen without touching
//! the puzzle, and the lesson modal opens only when a level is entered.

use bevy::{
    asset::AssetPlugin, audio::AudioSource, image::Image, input::InputPlugin, prelude::*,
    state::app::StatesPlugin, text::Font,
};
use qubit_quest::game::{
    EditorRoot, GamePlugin, LayoutMode, Screen, Selected, Session, ViewportOverride, VizRoot,
    editor, play::LessonState,
};
use qubit_quest::quantum::{Cell, Circuit, Gate};

/// An `App` with the game plugin and just enough of Bevy to run its systems headlessly.
fn headless_test_app() -> App {
    let dir = std::env::temp_dir().join(format!("qubit-quest-layout-test-{}", std::process::id()));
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

fn view(app: &mut App, size: Vec2) {
    app.world_mut().insert_resource(ViewportOverride(size));
    frames(app, 4);
}

/// The parts of the session that the player controls, so that they can be compared before and after.
#[derive(PartialEq, Debug)]
struct Work {
    circuit: Circuit,
    selected: Option<Cell>,
    cursor: usize,
    has_shots: bool,
    last_measurement: Option<usize>,
    solved: bool,
    level_index: Option<usize>,
}

fn work(app: &App) -> Work {
    let s = app.world().resource::<Session>();
    Work {
        circuit: s.circuit.clone(),
        selected: s.selected,
        cursor: s.cursor,
        has_shots: s.shots.is_some(),
        last_measurement: s.last_measurement,
        solved: s.solved,
        level_index: s.level_index,
    }
}

#[test]
fn rotating_a_phone_keeps_the_session_and_rebuilds_the_screen() {
    let mut app = headless_test_app();
    view(&mut app, Vec2::new(390.0, 844.0));
    assert_eq!(
        *app.world().resource::<LayoutMode>(),
        LayoutMode::PhonePortrait
    );

    // Entering a level on a phone opens its lesson.
    app.world_mut().resource_mut::<Selected>().0 = Some(0);
    go(&mut app, Screen::Play);
    assert!(app.world().resource::<LessonState>().open);
    assert!(app.world().resource::<LessonState>().auto);

    // The player closes the lesson and does some work: a gate, a held piece, a measurement.
    app.world_mut().resource_mut::<LessonState>().open = false;
    {
        let mut session = app.world_mut().resource_mut::<Session>();
        editor::edit_cell(&mut session, 0, 0, Cell::Gate(Gate::X));
        editor::select(&mut session, Some(Cell::Gate(Gate::H)));
        editor::set_cursor(&mut session, 0);
        editor::measure_many(&mut session, &mut rand::rng());
    }
    // Let the solve detection see the edit, so that the snapshot is the settled state.
    frames(&mut app, 2);
    let before = work(&app);
    assert_eq!(before.level_index, Some(0));
    assert!(before.solved, "the X gate solves level 1");

    // Turn the phone sideways: the screen is rebuilt, and the puzzle is exactly as it was.
    view(&mut app, Vec2::new(844.0, 390.0));
    assert_eq!(
        *app.world().resource::<LayoutMode>(),
        LayoutMode::PhoneLandscape
    );
    assert_eq!(work(&app), before, "rotation must not change the session");
    assert_eq!(
        count::<EditorRoot>(&mut app),
        1,
        "one editor after rotating"
    );
    assert_eq!(
        count::<VizRoot>(&mut app),
        1,
        "one visualisation after rotating"
    );
    assert!(
        !app.world().resource::<LessonState>().open,
        "a closed lesson stays closed when the phone turns"
    );

    // And back to a desktop window, which uses the wide layout.
    view(&mut app, Vec2::new(1280.0, 800.0));
    assert_eq!(*app.world().resource::<LayoutMode>(), LayoutMode::Wide);
    assert_eq!(work(&app), before);
    assert_eq!(count::<EditorRoot>(&mut app), 1);
    assert_eq!(count::<VizRoot>(&mut app), 1);

    // Going to the next level from the phone opens its lesson again.
    view(&mut app, Vec2::new(390.0, 844.0));
    app.world_mut().resource_mut::<Selected>().0 = Some(1);
    go(&mut app, Screen::Reload);
    assert!(app.world().resource::<LessonState>().open);
    assert!(app.world().resource::<Session>().level_index == Some(1));
    assert_eq!(count::<EditorRoot>(&mut app), 1);

    // Leaving the screen removes everything, as before.
    go(&mut app, Screen::Menu);
    assert!(!app.world().contains_resource::<Session>());
    assert_eq!(count::<EditorRoot>(&mut app), 0);
    assert_eq!(count::<VizRoot>(&mut app), 0);
}
