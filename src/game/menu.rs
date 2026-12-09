//! The title screen and the level select grid.

use super::progress::Progress;
use super::theme::{
    ACCENT, GREEN, PANEL, PANEL_LIGHT, TEXT, TEXT_DIM, ThemedButton, WIRE, button, full_screen,
    primary_button, text,
};
use super::{Fonts, Levels, Screen, Selected};
#[cfg(not(target_arch = "wasm32"))]
use bevy::app::AppExit;
use bevy::{
    picking::hover::Hovered,
    prelude::*,
    ui_widgets::{Activate, Button, observe},
};

/// Width of the level card grid, sized so five cards fit per row.
const GRID_WIDTH: f32 = 1100.0;

/// Spawns the menu and level select screens.
pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Screen::Menu), spawn_menu)
            .add_systems(OnEnter(Screen::LevelSelect), spawn_level_select)
            .add_systems(
                Update,
                level_select_escape.run_if(in_state(Screen::LevelSelect)),
            );
    }
}

fn spawn_menu(mut commands: Commands, fonts: Res<Fonts>, assets: Res<AssetServer>) {
    let emblem = assets.load("images/emblem.png");
    commands
        .spawn((DespawnOnExit(Screen::Menu), full_screen()))
        .with_children(|root| {
            root.spawn((
                ImageNode::new(emblem),
                Node {
                    width: px(180),
                    height: px(180),
                    ..default()
                },
            ));
            root.spawn(text("QUBIT QUEST", &fonts.bold, 64.0, TEXT));
            root.spawn(text(
                "Learn quantum computing by building circuits",
                &fonts.regular,
                20.0,
                TEXT_DIM,
            ));
            root.spawn(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(12),
                margin: UiRect::top(px(28)),
                ..default()
            })
            .with_children(|buttons| {
                buttons.spawn((
                    primary_button("Play", &fonts),
                    observe(|_: On<Activate>, mut next: ResMut<NextState<Screen>>| {
                        next.set(Screen::LevelSelect);
                    }),
                ));
                buttons.spawn((
                    button("Sandbox", &fonts),
                    observe(
                        |_: On<Activate>,
                         mut selected: ResMut<Selected>,
                         mut next: ResMut<NextState<Screen>>| {
                            selected.0 = None;
                            next.set(Screen::Play);
                        },
                    ),
                ));
                // Browsers cannot quit, so the web build has no Quit button.
                #[cfg(not(target_arch = "wasm32"))]
                buttons.spawn((
                    button("Quit", &fonts),
                    observe(|_: On<Activate>, mut exit: MessageWriter<AppExit>| {
                        exit.write(AppExit::Success);
                    }),
                ));
            });
        });
}

fn spawn_level_select(
    mut commands: Commands,
    fonts: Res<Fonts>,
    levels: Res<Levels>,
    progress: Res<Progress>,
) {
    let root = commands
        .spawn((
            DespawnOnExit(Screen::LevelSelect),
            full_screen(),
            children![
                text("Choose a level", &fonts.bold, 40.0, TEXT),
                text(
                    "Finish a level to unlock the next one.",
                    &fonts.regular,
                    17.0,
                    TEXT_DIM,
                ),
            ],
        ))
        .id();

    let grid = commands
        .spawn((
            ChildOf(root),
            Node {
                width: px(GRID_WIDTH),
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                justify_content: JustifyContent::Center,
                column_gap: px(16),
                row_gap: px(16),
                ..default()
            },
        ))
        .id();

    for (index, level) in levels.0.iter().enumerate() {
        let completed = progress.is_completed(&level.id);
        let unlocked = index == 0 || progress.is_completed(&levels.0[index - 1].id);
        let border = if completed {
            GREEN
        } else if unlocked {
            WIRE
        } else {
            PANEL_LIGHT
        };
        let number = format!("{:02}", index + 1);
        let check = if completed { "✓" } else { "" };

        if unlocked {
            commands.spawn((
                ChildOf(grid),
                Button,
                Hovered::default(),
                ThemedButton { base: PANEL_LIGHT },
                card_node(border),
                BackgroundColor(PANEL_LIGHT),
                children![
                    header_row(number, check, &fonts),
                    text(level.title.clone(), &fonts.bold, 17.0, TEXT),
                    text(level.concept.clone(), &fonts.regular, 14.0, ACCENT),
                ],
                observe(
                    move |_: On<Activate>,
                          mut selected: ResMut<Selected>,
                          mut next: ResMut<NextState<Screen>>| {
                        selected.0 = Some(index);
                        next.set(Screen::Play);
                    },
                ),
            ));
        } else {
            commands.spawn((
                ChildOf(grid),
                card_node(border),
                BackgroundColor(PANEL),
                children![
                    header_row(number, "", &fonts),
                    text(level.title.clone(), &fonts.bold, 17.0, WIRE),
                    text("Locked", &fonts.regular, 14.0, WIRE),
                ],
            ));
        }
    }

    commands.spawn((
        ChildOf(root),
        button("Back", &fonts),
        observe(|_: On<Activate>, mut next: ResMut<NextState<Screen>>| {
            next.set(Screen::Menu);
        }),
    ));
}

/// Layout and border of one level card.
fn card_node(border: Color) -> impl Bundle {
    (
        Node {
            width: px(200),
            height: px(124),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(14)),
            row_gap: px(6),
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(12)),
            ..default()
        },
        BorderColor::all(border),
    )
}

/// The number on the left of a card and its tick (or nothing) on the right.
fn header_row(number: String, check: &str, fonts: &Fonts) -> impl Bundle + use<> {
    (
        Node {
            width: percent(100),
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            ..default()
        },
        children![
            text(number, &fonts.mono, 14.0, TEXT_DIM),
            text(check.to_owned(), &fonts.bold, 18.0, GREEN),
        ],
    )
}

fn level_select_escape(keys: Res<ButtonInput<KeyCode>>, mut next: ResMut<NextState<Screen>>) {
    if keys.just_pressed(KeyCode::Escape) {
        next.set(Screen::Menu);
    }
}
