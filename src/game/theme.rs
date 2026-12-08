//! Colours and small UI helpers shared by every screen.

use super::Fonts;
use crate::quantum::{Cell, Gate};
use bevy::{picking::hover::Hovered, prelude::*, ui::Pressed, ui_widgets::Button};

/// Builds an opaque colour from a `0xRRGGBB` literal.
const fn hex(rgb: u32) -> Color {
    Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// Window and clear colour.
pub const BG: Color = hex(0x0b1020);
/// Panels.
pub const PANEL: Color = hex(0x141b33);
/// Raised panels, buttons and tags.
pub const PANEL_LIGHT: Color = hex(0x1e2748);
/// Wires and dim outlines.
pub const WIRE: Color = hex(0x5b6a9a);
/// Primary text.
pub const TEXT: Color = hex(0xe8ecff);
/// Secondary text.
pub const TEXT_DIM: Color = hex(0x9aa5cf);
/// Accent (cyan).
pub const ACCENT: Color = hex(0x4cc9f0);
/// Magenta highlight.
pub const MAGENTA: Color = hex(0xf72585);
/// Gold, used for Hadamard and tags.
pub const GOLD: Color = hex(0xffd166);
/// Success.
pub const GREEN: Color = hex(0x06d6a0);
/// Errors and Pauli-X.
pub const RED: Color = hex(0xef476f);
/// Purple, used for S.
pub const PURPLE: Color = hex(0x9b5de5);
/// Orange, used for T.
pub const ORANGE: Color = hex(0xf79d65);

/// The display colour of a circuit cell.
pub fn cell_color(cell: Cell) -> Color {
    match cell {
        Cell::Empty => WIRE,
        Cell::Gate(Gate::H) => GOLD,
        Cell::Gate(Gate::X) => RED,
        Cell::Gate(Gate::Y) => GREEN,
        Cell::Gate(Gate::Z) => ACCENT,
        Cell::Gate(Gate::S) => PURPLE,
        Cell::Gate(Gate::T) => ORANGE,
        Cell::Control => TEXT,
        Cell::Swap => hex(0x2ec4b6),
    }
}

/// The short symbol drawn on a circuit cell. Empty string for [`Cell::Empty`].
pub fn cell_label(cell: Cell) -> &'static str {
    match cell {
        Cell::Empty => "",
        Cell::Gate(gate) => gate.label(),
        Cell::Control => "●",
        Cell::Swap => "×",
    }
}

/// A human-readable name for a circuit cell.
pub fn cell_name(cell: Cell) -> &'static str {
    match cell {
        Cell::Empty => "Empty",
        Cell::Gate(gate) => match gate {
            Gate::H => "Hadamard",
            Gate::X => "Pauli-X",
            Gate::Y => "Pauli-Y",
            Gate::Z => "Pauli-Z",
            Gate::S => "S gate",
            Gate::T => "T gate",
        },
        Cell::Control => "Control",
        Cell::Swap => "Swap",
    }
}

/// A text bundle with the given font, size in logical pixels and colour.
pub fn text<S: Into<String>>(
    s: S,
    font: &Handle<Font>,
    size: f32,
    color: Color,
) -> impl Bundle + use<S> {
    (
        Text::new(s),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    )
}

/// Base colour of a themed button, used to restyle it on hover and press.
#[derive(Component, Clone, Copy, Debug)]
pub struct ThemedButton {
    /// The colour when neither hovered nor pressed.
    pub base: Color,
}

/// A styled headless button with a text label. It has no click behaviour yet: add an
/// observer, e.g. `commands.spawn((button("Play", &fonts), observe(|_: On<Activate>| ..)))`.
pub fn button<S: Into<String>>(label: S, fonts: &Fonts) -> impl Bundle + use<S> {
    themed_button(label, fonts.bold.clone(), PANEL_LIGHT, TEXT)
}

/// A button filled with the accent colour, for the main call to action on a screen.
pub fn primary_button<S: Into<String>>(label: S, fonts: &Fonts) -> impl Bundle + use<S> {
    themed_button(label, fonts.bold.clone(), ACCENT, BG)
}

fn themed_button<S: Into<String>>(
    label: S,
    font: Handle<Font>,
    base: Color,
    text_color: Color,
) -> impl Bundle + use<S> {
    (
        Button,
        Hovered::default(),
        ThemedButton { base },
        Node {
            padding: UiRect::axes(px(22), px(12)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(px(10)),
            ..default()
        },
        BackgroundColor(base),
        children![text(label, &font, 18.0, text_color)],
    )
}

/// A full-screen column that centres its children, on the background colour.
pub fn full_screen() -> impl Bundle {
    (
        Node {
            width: percent(100),
            height: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            row_gap: px(16),
            padding: UiRect::all(px(24)),
            ..default()
        },
        BackgroundColor(BG),
    )
}

/// Lightens a colour by mixing it towards white.
fn lighten(c: Color, amount: f32) -> Color {
    let c = c.to_srgba();
    Color::srgba(
        c.red + (1.0 - c.red) * amount,
        c.green + (1.0 - c.green) * amount,
        c.blue + (1.0 - c.blue) * amount,
        c.alpha,
    )
}

/// Restyles every [`ThemedButton`] according to hover and press state.
pub fn restyle_buttons(
    mut buttons: Query<(&Hovered, Has<Pressed>, &ThemedButton, &mut BackgroundColor), With<Button>>,
) {
    for (hovered, pressed, themed, mut background) in &mut buttons {
        let target = if pressed {
            lighten(themed.base, 0.25)
        } else if hovered.get() {
            lighten(themed.base, 0.10)
        } else {
            themed.base
        };
        // Only write when the colour changes, so change detection stays quiet.
        if background.0 != target {
            background.0 = target;
        }
    }
}
