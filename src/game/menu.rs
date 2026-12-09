//! The title screen and the level select grid.

use super::progress::Progress;
use super::theme::{
    ACCENT, BG, ButtonLook, GREEN, PANEL, PANEL_LIGHT, TEXT, TEXT_DIM, ThemedButton, WIRE, button,
    full_screen, styled_button, text,
};
use super::{Fonts, Levels, Screen, Selected, UiMetrics, WheelScroll, drag_scroll};
#[cfg(not(target_arch = "wasm32"))]
use bevy::app::AppExit;
use bevy::{
    picking::hover::Hovered,
    prelude::*,
    ui::ScrollPosition,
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

pub fn spawn_menu(
    mut commands: Commands,
    fonts: Res<Fonts>,
    assets: Res<AssetServer>,
    metrics: Res<UiMetrics>,
) {
    let emblem = assets.load("images/emblem.png");
    if metrics.is_phone() {
        spawn_phone_menu(&mut commands, &fonts, emblem, &metrics);
        return;
    }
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
            .with_children(|buttons| menu_buttons(buttons, &fonts, &metrics));
        });
}

/// The title screen on a phone. Upright, the emblem, title and buttons stack; sideways, the
/// brand is on the left and the buttons on the right. Every button is at least 200 by 48.
fn spawn_phone_menu(
    commands: &mut Commands,
    fonts: &Fonts,
    emblem: Handle<Image>,
    metrics: &UiMetrics,
) {
    let landscape = metrics.is_landscape();
    let root = Node {
        width: percent(100),
        height: percent(100),
        flex_direction: if landscape {
            FlexDirection::Row
        } else {
            FlexDirection::Column
        },
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        column_gap: px(32),
        row_gap: px(12),
        padding: UiRect::all(px(12)),
        min_width: px(0),
        ..default()
    };
    let emblem_px = 120.0;
    commands
        .spawn((DespawnOnExit(Screen::Menu), root, BackgroundColor(BG)))
        .with_children(|root| {
            root.spawn(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(8),
                ..default()
            })
            .with_children(|brand| {
                brand.spawn((
                    ImageNode::new(emblem),
                    Node {
                        width: px(emblem_px),
                        height: px(emblem_px),
                        ..default()
                    },
                ));
                brand.spawn(text("QUBIT QUEST", &fonts.bold, 40.0, TEXT));
                brand.spawn(text(
                    "Learn quantum computing by building circuits",
                    &fonts.regular,
                    14.0,
                    TEXT_DIM,
                ));
            });
            root.spawn(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(12),
                ..default()
            })
            .with_children(|buttons| menu_buttons(buttons, fonts, metrics));
        });
}

/// The menu's buttons: Play, Sandbox and, on desktops, Quit.
fn menu_buttons(buttons: &mut ChildSpawnerCommands, fonts: &Fonts, metrics: &UiMetrics) {
    let look = |primary: bool| {
        if metrics.is_phone() {
            ButtonLook {
                primary,
                font_px: 18.0,
                min_w: 200.0,
                min_h: 48.0,
                pad: UiRect::axes(px(12), px(8)),
            }
        } else {
            ButtonLook::plain(primary)
        }
    };
    buttons.spawn((
        styled_button("Play", fonts, look(true)),
        observe(|_: On<Activate>, mut next: ResMut<NextState<Screen>>| {
            next.set(Screen::LevelSelect);
        }),
    ));
    buttons.spawn((
        styled_button("Sandbox", fonts, look(false)),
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
        styled_button("Quit", fonts, look(false)),
        observe(|_: On<Activate>, mut exit: MessageWriter<AppExit>| {
            exit.write(AppExit::Success);
        }),
    ));
}

pub fn spawn_level_select(
    mut commands: Commands,
    fonts: Res<Fonts>,
    levels: Res<Levels>,
    progress: Res<Progress>,
    metrics: Res<UiMetrics>,
) {
    if metrics.is_phone() {
        spawn_phone_level_select(&mut commands, &fonts, &levels, &progress, &metrics);
        return;
    }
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

/// The level select on a phone: a fixed header with Back and the title, then a grid of cards that
/// scrolls. Two columns upright, four sideways.
fn spawn_phone_level_select(
    commands: &mut Commands,
    fonts: &Fonts,
    levels: &Levels,
    progress: &Progress,
    metrics: &UiMetrics,
) {
    let columns = if metrics.is_landscape() { 4 } else { 2 };
    let root = commands
        .spawn((
            DespawnOnExit(Screen::LevelSelect),
            Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(8)),
                row_gap: px(8),
                min_width: px(0),
                ..default()
            },
            BackgroundColor(BG),
        ))
        .id();
    commands.spawn((
        ChildOf(root),
        Node {
            width: percent(100),
            height: px(44),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            column_gap: px(10),
            ..default()
        },
        children![
            (
                styled_button("Back", fonts, ButtonLook::touch(false, 14.0, 40.0)),
                observe(|_: On<Activate>, mut next: ResMut<NextState<Screen>>| {
                    next.set(Screen::Menu);
                }),
            ),
            text("Choose a level", &fonts.bold, 18.0, TEXT),
        ],
    ));

    let grid = commands
        .spawn((
            ChildOf(root),
            WheelScroll,
            Hovered::default(),
            ScrollPosition::default(),
            observe(drag_scroll),
            Node {
                width: percent(100),
                flex_grow: 1.0,
                min_height: px(0),
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::flex(columns, 1.0),
                align_content: AlignContent::Start,
                column_gap: px(8),
                row_gap: px(8),
                overflow: Overflow::scroll_y(),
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
                phone_card_node(border),
                BackgroundColor(PANEL_LIGHT),
                children![
                    header_row(number, check, fonts),
                    text(level.title.clone(), &fonts.bold, 16.0, TEXT),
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
                phone_card_node(border),
                BackgroundColor(PANEL),
                children![
                    header_row(number, "", fonts),
                    text(level.title.clone(), &fonts.bold, 16.0, WIRE),
                    text("Locked", &fonts.regular, 14.0, WIRE),
                ],
            ));
        }
    }
}

/// Layout and border of one phone level card: as tall as its text, with a touch-sized body.
fn phone_card_node(border: Color) -> impl Bundle {
    (
        Node {
            min_height: px(80),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(8)),
            row_gap: px(4),
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(8)),
            ..default()
        },
        BorderColor::all(border),
    )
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
