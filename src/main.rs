//! Desktop entry point for Qubit Quest.

// Do not open a console window next to the game on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bevy::prelude::*;
use qubit_quest::game::{GamePlugin, theme};

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Qubit Quest".into(),
                resolution: (1280, 800).into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(GamePlugin)
        .insert_resource(ClearColor(theme::BG))
        .add_systems(Startup, spawn_camera)
        .run();
}

/// The single 2D camera that draws all UI.
fn spawn_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}
