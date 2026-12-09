//! Desktop entry point for Qubit Quest.

// Do not open a console window next to the game on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bevy::{asset::AssetMetaCheck, prelude::*};
use qubit_quest::game::{GamePlugin, theme};

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Qubit Quest".into(),
                        resolution: (1280, 800).into(),
                        // Browser build: render into the page's canvas and fill its parent. Ignored on desktop.
                        canvas: Some("#game-canvas".into()),
                        fit_canvas_to_parent: true,
                        prevent_default_event_handling: true,
                        ..default()
                    }),
                    ..default()
                })
                // The assets have no `.meta` files, so do not ask for them (the browser would fetch 404s).
                .set(AssetPlugin {
                    meta_check: AssetMetaCheck::Never,
                    ..default()
                }),
        )
        .add_plugins(GamePlugin)
        .insert_resource(ClearColor(theme::BG))
        .add_systems(Startup, spawn_camera)
        .run();
}

/// The single 2D camera that draws all UI.
fn spawn_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}
