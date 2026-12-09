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

/// How a button looks: its colour family, label size and touch-sized minimums. Desktop buttons use
/// [`ButtonLook::plain`] and [`ButtonLook::accent`]; phone layouts use the `touch` variants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonLook {
    /// Accent-filled (the main call to action) rather than the usual raised panel colour.
    pub primary: bool,
    /// Label size in logical pixels.
    pub font_px: f32,
    /// Smallest width and height, in logical pixels.
    pub min_w: f32,
    pub min_h: f32,
    /// Padding inside the button.
    pub pad: UiRect,
}

impl ButtonLook {
    /// The desktop look: 18 px label with generous padding.
    pub fn plain(primary: bool) -> Self {
        ButtonLook {
            primary,
            font_px: 18.0,
            min_w: 0.0,
            min_h: 0.0,
            pad: UiRect::axes(px(22), px(12)),
        }
    }

    /// The desktop look of a primary button, filled with the accent colour.
    pub fn accent() -> Self {
        Self::plain(true)
    }

    /// A phone look: at least `min_w` by 40 with a label of `font_px`, so it is a comfortable tap target.
    pub fn touch(primary: bool, font_px: f32, min_w: f32) -> Self {
        ButtonLook {
            primary,
            font_px,
            min_w,
            min_h: 40.0,
            pad: UiRect::axes(px(6), px(6)),
        }
    }

    /// A tighter phone look for a row of many buttons: the same 40 high, with less side padding.
    pub fn compact(primary: bool, font_px: f32, min_w: f32) -> Self {
        ButtonLook {
            pad: UiRect::axes(px(4), px(6)),
            ..Self::touch(primary, font_px, min_w)
        }
    }
}

/// A styled headless button with a text label. It has no click behaviour yet: add an
/// observer, e.g. `commands.spawn((button("Play", &fonts), observe(|_: On<Activate>| ..)))`.
pub fn button<S: Into<String>>(label: S, fonts: &Fonts) -> impl Bundle + use<S> {
    styled_button(label, fonts, ButtonLook::plain(false))
}

/// A button filled with the accent colour, for the main call to action on a screen.
pub fn primary_button<S: Into<String>>(label: S, fonts: &Fonts) -> impl Bundle + use<S> {
    styled_button(label, fonts, ButtonLook::accent())
}

/// A button drawn with `look`. Desktop and phone buttons share this type, so one call site can pick
/// either look at runtime.
pub fn styled_button<S: Into<String>>(
    label: S,
    fonts: &Fonts,
    look: ButtonLook,
) -> impl Bundle + use<S> {
    let (base, text_color) = if look.primary {
        (ACCENT, BG)
    } else {
        (PANEL_LIGHT, TEXT)
    };
    let node = Node {
        min_width: px(look.min_w),
        min_height: px(look.min_h),
        padding: look.pad,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        border_radius: BorderRadius::all(px(if look.min_h > 0.0 { 8.0 } else { 10.0 })),
        ..default()
    };
    themed_button_with(
        label,
        fonts.bold.clone(),
        base,
        text_color,
        look.font_px,
        node,
    )
}

fn themed_button_with<S: Into<String>>(
    label: S,
    font: Handle<Font>,
    base: Color,
    text_color: Color,
    font_px: f32,
    node: Node,
) -> impl Bundle + use<S> {
    (
        Button,
        Hovered::default(),
        ThemedButton { base },
        node,
        BackgroundColor(base),
        children![text(label, &font, font_px, text_color)],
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
