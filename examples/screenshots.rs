//! Off-screen screenshot harness: renders the real game UI to PNG files without opening a window.
//!
//! Run with `cargo run --example screenshots`. The PNGs are written to `target/screenshots/`.
//!
//! The app has no primary window and no winit. A 1280x800 image is the render target of a `Camera2d`
//! that is the default UI camera, so all of the game's root UI nodes draw onto it. The Bloch-sphere
//! camera in `viz.rs` renders to its own texture as usual. A frame counter drives a fixed list of
//! [`Scene`]s: each one opens a screen, applies its setup, lets assets and layout settle, then captures
//! the frame with Bevy's [`Screenshot`] component.
//!
//! Progress is written to a fresh temporary directory, never to the user's real save file.

use bevy::{
    app::{AppExit, ScheduleRunnerPlugin},
    camera::{ClearColorConfig, RenderTarget},
    prelude::*,
    render::view::screenshot::{Capturing, Screenshot, save_to_disk},
    ui::IsDefaultUiCamera,
    window::ExitCondition,
    winit::WinitPlugin,
};
use qubit_quest::game::{GamePlugin, Levels, Screen, Selected, Session, editor, theme};
use qubit_quest::quantum::{Cell, Gate, Level};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Output size of every screenshot, in pixels.
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 800;
/// Frames to wait after a scene is set up, so fonts and images load and layout and animations settle.
const SETTLE_FRAMES: u32 = 40;
/// Frames to wait for a screen to appear or for a file to be written before giving up.
const TIMEOUT_FRAMES: u32 = 600;
/// Frames to wait on the empty menu between scenes, so the next scene starts from a clean screen.
const RESET_FRAMES: u32 = 3;

/// The image every screenshot is taken from: the render target of the UI camera.
#[derive(Resource)]
struct ScreenshotTarget(Handle<Image>);

/// One screenshot: which screen to open, which level (by id; `None` for the sandbox or a screen
/// that does not use a level), the setup to apply, and the output file name.
struct Scene {
    name: &'static str,
    screen: Screen,
    level: Option<&'static str>,
    sandbox: bool,
    setup: fn(&mut World),
}

/// Where the driver currently is in the frame-by-frame script.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Switch to the menu so the next scene starts from a clean state.
    Reset,
    /// Let the menu settle for a few frames.
    Settle(u32),
    /// Request the scene's screen and level.
    Enter,
    /// Wait until the screen is active (and its session exists), then apply the setup.
    Ready(u32),
    /// Wait for the layout and assets to settle after the setup.
    Wait(u32),
    /// Request the screenshot.
    Capture,
    /// Wait until the screenshot is written to disk.
    Saving(u32),
}

/// The script and its progress.
#[derive(Resource)]
struct Script {
    scenes: Vec<Scene>,
    index: usize,
    phase: Phase,
    out_dir: PathBuf,
    /// The file currently being captured, so it can be checked for completion.
    pending: Option<PathBuf>,
}

fn main() {
    // Progress must never touch the user's real save file. Set this before the app reads it.
    let data_dir =
        std::env::temp_dir().join(format!("qubit-quest-screenshots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    // SAFETY: called on the main thread before any other thread is started.
    unsafe { std::env::set_var("QUBIT_QUEST_DATA_DIR", &data_dir) };

    let out_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/screenshots");
    std::fs::create_dir_all(&out_dir).expect("create target/screenshots");

    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f64(
            1.0 / 60.0,
        )))
        .add_plugins(GamePlugin)
        .insert_resource(ClearColor(theme::BG))
        .insert_resource(Script {
            scenes: scenes(),
            index: 0,
            phase: Phase::Reset,
            out_dir,
            pending: None,
        })
        .add_systems(Startup, spawn_camera)
        .add_systems(Update, drive)
        .run();
}

/// Renders the UI to an off-screen image through the one camera that draws all of it.
fn spawn_camera(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = Image::new_target_texture(
        WIDTH,
        HEIGHT,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        None,
    );
    let handle = images.add(image);
    commands.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(handle.clone().into()),
        Camera {
            clear_color: ClearColorConfig::Custom(theme::BG),
            ..default()
        },
    ));
    commands.insert_resource(ScreenshotTarget(handle));
}

/// The list of screenshots, in the order they are taken.
fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "01-menu",
            screen: Screen::Menu,
            level: None,
            sandbox: false,
            setup: nothing,
        },
        Scene {
            name: "02-level-select",
            screen: Screen::LevelSelect,
            level: None,
            sandbox: false,
            setup: nothing,
        },
        Scene {
            name: "03-level1-empty",
            screen: Screen::Play,
            level: Some("flip"),
            sandbox: false,
            setup: nothing,
        },
        Scene {
            name: "04-level1-held",
            screen: Screen::Play,
            level: Some("flip"),
            sandbox: false,
            setup: hold_x,
        },
        Scene {
            name: "05-level1-solved",
            screen: Screen::Play,
            level: Some("flip"),
            sandbox: false,
            setup: solve,
        },
        Scene {
            name: "06-level-select-progress",
            screen: Screen::LevelSelect,
            level: None,
            sandbox: false,
            setup: nothing,
        },
        Scene {
            name: "07-phase-prep",
            screen: Screen::Play,
            level: Some("phase"),
            sandbox: false,
            setup: nothing,
        },
        Scene {
            name: "08-bell-partial",
            screen: Screen::Play,
            level: Some("bell"),
            sandbox: false,
            setup: bell_partial,
        },
        Scene {
            name: "09-bell-solved",
            screen: Screen::Play,
            level: Some("bell"),
            sandbox: false,
            setup: solve_then_measure,
        },
        Scene {
            name: "10-bell-invalid",
            screen: Screen::Play,
            level: Some("bell"),
            sandbox: false,
            setup: bell_invalid,
        },
        Scene {
            name: "11-ghz-stepping",
            screen: Screen::Play,
            level: Some("ghz"),
            sandbox: false,
            setup: ghz_stepping,
        },
        Scene {
            name: "12-grover",
            screen: Screen::Play,
            level: Some("grover"),
            sandbox: false,
            setup: nothing,
        },
        Scene {
            name: "13-sandbox",
            screen: Screen::Play,
            level: None,
            sandbox: true,
            setup: sandbox_circuit,
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// Scene setup. Each runs once the scene's screen is active; `Session` exists on the Play screen.
// ---------------------------------------------------------------------------------------------

fn nothing(_: &mut World) {}

/// Runs `f` on the session of the Play screen.
fn with_session(world: &mut World, f: impl FnOnce(&mut Session)) {
    f(&mut world.resource_mut::<Session>());
}

/// Writes the level's reference solution into the player's circuit, one cell at a time.
fn fill_solution(session: &mut Session) {
    let solution = session.level.solution.clone();
    for (col, column) in solution.iter().enumerate() {
        for (qubit, cell) in column.iter().enumerate() {
            editor::edit_cell(session, col, qubit, *cell);
        }
    }
}

fn hold_x(world: &mut World) {
    with_session(world, |s| {
        editor::select(s, Some(Cell::Gate(Gate::X)));
    });
}

fn solve(world: &mut World) {
    with_session(world, fill_solution);
}

fn solve_then_measure(world: &mut World) {
    with_session(world, |s| {
        fill_solution(s);
        editor::measure_many(s, &mut rand::rng());
    });
}

fn bell_partial(world: &mut World) {
    with_session(world, |s| {
        editor::edit_cell(s, 0, 0, Cell::Gate(Gate::H));
    });
}

/// A lone control in a column, which has no target and so is an invalid column.
fn bell_invalid(world: &mut World) {
    with_session(world, |s| {
        editor::edit_cell(s, 0, 0, Cell::Control);
    });
}

fn ghz_stepping(world: &mut World) {
    with_session(world, |s| {
        fill_solution(s);
        editor::set_cursor(s, 1);
    });
}

/// A few gates across the three wires: a Hadamard, a controlled X, and a swap pair.
fn sandbox_circuit(world: &mut World) {
    with_session(world, |s| {
        editor::edit_cell(s, 0, 0, Cell::Gate(Gate::H));
        editor::edit_cell(s, 1, 0, Cell::Control);
        editor::edit_cell(s, 1, 2, Cell::Gate(Gate::X));
        editor::edit_cell(s, 2, 1, Cell::Gate(Gate::T));
        editor::edit_cell(s, 4, 0, Cell::Swap);
        editor::edit_cell(s, 4, 1, Cell::Swap);
    });
}

// ---------------------------------------------------------------------------------------------
// Driver
// ---------------------------------------------------------------------------------------------

/// Runs one step of the script per frame.
fn drive(world: &mut World) {
    let Some(mut script) = world.remove_resource::<Script>() else {
        return;
    };
    let finished = step(world, &mut script);
    if finished {
        world.write_message(AppExit::Success);
    }
    world.insert_resource(script);
}

/// Advances the script by one frame. Returns `true` when every scene has been written.
fn step(world: &mut World, script: &mut Script) -> bool {
    if script.index >= script.scenes.len() {
        return true;
    }
    let scene = &script.scenes[script.index];
    let current = *world.resource::<State<Screen>>().get();

    match script.phase {
        Phase::Reset => {
            world.resource_mut::<NextState<Screen>>().set(Screen::Menu);
            script.phase = Phase::Settle(RESET_FRAMES);
        }
        Phase::Settle(n) => {
            script.phase = if n == 0 {
                Phase::Enter
            } else {
                Phase::Settle(n - 1)
            };
        }
        Phase::Enter => {
            let selected = if scene.sandbox {
                None
            } else {
                scene.level.map(|id| {
                    let levels = &world.resource::<Levels>().0;
                    levels
                        .iter()
                        .position(|l: &Level| l.id == id)
                        .unwrap_or_else(|| panic!("no level with id {id:?}"))
                })
            };
            if scene.screen == Screen::Play {
                world.resource_mut::<Selected>().0 = selected;
            }
            world.resource_mut::<NextState<Screen>>().set(scene.screen);
            script.phase = Phase::Ready(0);
        }
        Phase::Ready(waited) => {
            let session_ready =
                scene.screen != Screen::Play || world.contains_resource::<Session>();
            if current == scene.screen && session_ready {
                (scene.setup)(world);
                script.phase = Phase::Wait(SETTLE_FRAMES);
            } else if waited >= TIMEOUT_FRAMES {
                panic!(
                    "{}: screen {:?} never became active",
                    scene.name, scene.screen
                );
            } else {
                script.phase = Phase::Ready(waited + 1);
            }
        }
        Phase::Wait(n) => {
            script.phase = if n == 0 {
                Phase::Capture
            } else {
                Phase::Wait(n - 1)
            };
        }
        Phase::Capture => {
            let path = script.out_dir.join(format!("{}.png", scene.name));
            // Remove any earlier file so that it is not mistaken for this capture.
            let _ = std::fs::remove_file(&path);
            let target = world.resource::<ScreenshotTarget>().0.clone();
            world
                .spawn(Screenshot::image(target))
                .observe(save_to_disk(path.clone()));
            script.pending = Some(path);
            script.phase = Phase::Saving(0);
        }
        Phase::Saving(waited) => {
            let path = script.pending.clone().expect("a capture is pending");
            let capturing = world
                .query_filtered::<(), With<Capturing>>()
                .iter(world)
                .count();
            if path.exists() && capturing == 0 {
                println!("wrote {}", path.display());
                script.pending = None;
                script.index += 1;
                script.phase = Phase::Reset;
                return script.index >= script.scenes.len();
            }
            if waited >= TIMEOUT_FRAMES {
                panic!("{}: screenshot was not written", scene.name);
            }
            script.phase = Phase::Saving(waited + 1);
        }
    }
    false
}
