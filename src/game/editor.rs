//! Circuit editor: the board, palette and controls shown in the centre of the Play screen.
//!
//! The pure functions in this module (what a click or key does to a [`Session`], which wires a
//! column's connector spans) take plain data so they can be unit tested without Bevy. The Bevy
//! systems only translate input into those calls and rebuild the UI from the session.
//!
//! Change detection: systems that mutate the session go through [`with_session`] or
//! `bypass_change_detection`, and only mark the session changed when something really changed.

use super::audio::NoClickSound;
use super::play::{BODY_GAP, BODY_PAD, EDITOR_PAD, LESSON_W, VIZ_W, WINDOW_W};
use super::theme::{
    ACCENT, BG, ButtonLook, GOLD, PANEL, RED, TEXT, TEXT_DIM, WIRE, cell_color, cell_label,
    cell_name, styled_button, text,
};
use super::{EditorRoot, Fonts, Screen, Session, Sfx, UiMetrics};
use crate::quantum::{Cell, Circuit, ColumnStatus, Gate, basis_label};
use bevy::{
    color::Alpha,
    picking::{Pickable, events::PointerClick, hover::Hovered, pointer::PointerButton},
    prelude::*,
    ui_widgets::{Activate, observe},
};
use rand::Rng;

/// Smallest and largest side length of a circuit slot, in logical pixels.
pub const SLOT_MIN: f32 = 40.0;
pub const SLOT_MAX: f32 = 64.0;
/// Gap between neighbouring slots, as a fraction of the slot size (10 px at 64 px).
const GAP_RATIO: f32 = 10.0 / 64.0;
/// Size of a cell's symbol, as a fraction of the slot size (28 px at 64 px).
const FONT_RATIO: f32 = 28.0 / 64.0;
/// Side length of a palette tile on the desktop, which does not change with the board.
const PALETTE_SLOT: f32 = 64.0;
/// Phone palette tiles: the side is 44 when they fit in one row, never less than 40.
const PHONE_TILE_MAX: f32 = 44.0;
const PHONE_TILE_MIN: f32 = 40.0;
/// Gap between phone palette tiles.
const PHONE_TILE_GAP: f32 = 4.0;
/// Width of the divider between prep and editable columns, including its margins.
const DIVIDER_W: f32 = 10.0;
/// Padding of the board panel, and the wire label's width and gap, in logical pixels.
pub const BOARD_PAD: f32 = 16.0;
pub const LABEL_W: f32 = 84.0;
pub const LABEL_GAP: f32 = 10.0;
/// The width available to one wire row at the 1280 px design width: the centre column's inner width
/// less the board padding, the wire label and its gap.
pub const BOARD_WIRE_W: f32 = WINDOW_W
    - 2.0 * BODY_PAD
    - 2.0 * BODY_GAP
    - LESSON_W
    - VIZ_W
    - 2.0 * EDITOR_PAD
    - 2.0 * BOARD_PAD
    - LABEL_W
    - LABEL_GAP;
/// Number of shots taken by "Measure ×100".
pub const SHOTS: usize = 100;

/// How the slots of a board are sized: the limits on a slot's side, and whether the gap between
/// slots is a fraction of the slot (desktop) or a fixed number of pixels (phone).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardFit {
    /// Smallest and largest side of a slot.
    pub slot_min: f32,
    pub slot_max: f32,
    /// A fixed gap in logical pixels, or `None` for the desktop's proportional gap.
    pub fixed_gap: Option<f32>,
}

impl BoardFit {
    /// The desktop rule: slots from 40 to 64, with proportional gaps.
    pub const WIDE: BoardFit = BoardFit {
        slot_min: SLOT_MIN,
        slot_max: SLOT_MAX,
        fixed_gap: None,
    };
    /// The phone rule. Slots stay at least 40 so they remain tap targets, and the gap is 3 so that
    /// eight columns still fit a 400-unit wide phone.
    pub const PHONE: BoardFit = BoardFit {
        slot_min: 40.0,
        slot_max: 56.0,
        fixed_gap: Some(3.0),
    };

    /// The rule for a layout: phone when `phone` is true.
    pub fn for_mode(phone: bool) -> Self {
        if phone { Self::PHONE } else { Self::WIDE }
    }
}

/// The side of a phone palette tile for `n` tiles in `available_w` logical pixels.
pub fn palette_tile_size(available_w: f32, n: usize) -> f32 {
    if n == 0 {
        return PHONE_TILE_MAX;
    }
    let gaps = (n - 1) as f32 * PHONE_TILE_GAP;
    ((available_w - gaps) / n as f32).clamp(PHONE_TILE_MIN, PHONE_TILE_MAX)
}

/// An editable slot on the board: wire `qubit` in column `col`. Prep columns have no `Slot`.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Column index in the player's circuit.
    pub col: usize,
    /// Wire index, 0 is the top wire.
    pub qubit: usize,
}

/// Marker for the container whose children are rebuilt from the session.
#[derive(Component)]
struct EditorHost;

/// A palette tile, carrying the piece it selects.
#[derive(Component, Clone, Copy)]
struct PalettePiece(Cell);

/// The translucent hover preview drawn inside a slot.
#[derive(Component)]
struct PreviewNode;

/// Plugin for the circuit editor. Fills [`EditorRoot`] when the Play screen opens.
pub struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (spawn_editor, rebuild_editor, update_previews, keyboard)
                .run_if(in_state(Screen::Play))
                .run_if(resource_exists::<Session>),
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Pure logic
// ---------------------------------------------------------------------------------------------

/// Marks an edit: shows the whole circuit and forgets earlier measurements.
fn after_edit(session: &mut Session) {
    session.cursor = session.circuit.n_columns();
    forget_measurements(session);
}

/// Drops the measurement readouts, which describe a state that is no longer on screen.
fn forget_measurements(session: &mut Session) {
    session.shots = None;
    session.last_measurement = None;
}

/// Writes `cell` at `(col, qubit)`. Returns whether anything changed. Out-of-range slots are ignored.
pub fn edit_cell(session: &mut Session, col: usize, qubit: usize, cell: Cell) -> bool {
    if col >= session.circuit.n_columns() || qubit >= session.circuit.n_qubits() {
        return false;
    }
    if session.circuit.get(col, qubit) == cell {
        return false;
    }
    session.circuit.set(col, qubit, cell);
    after_edit(session);
    true
}

/// What a click on a board slot does, and which sound it makes.
///
/// `secondary` is the right mouse button. With a piece held, a left click places it, or removes
/// it if the slot already holds that piece. With nothing held, a left click removes a filled slot
/// and is refused (`Sfx::Error`) on an empty one. A right click removes a filled slot and does
/// nothing on an empty one.
///
/// Returns `None` when nothing happens, including for out-of-range slots.
pub fn click_slot(session: &mut Session, col: usize, qubit: usize, secondary: bool) -> Option<Sfx> {
    if col >= session.circuit.n_columns() || qubit >= session.circuit.n_qubits() {
        return None;
    }
    let current = session.circuit.get(col, qubit);
    if secondary {
        if current == Cell::Empty {
            return None;
        }
        edit_cell(session, col, qubit, Cell::Empty);
        return Some(Sfx::Remove);
    }
    match session.selected {
        Some(piece) if current == piece => {
            edit_cell(session, col, qubit, Cell::Empty);
            Some(Sfx::Remove)
        }
        Some(piece) => {
            edit_cell(session, col, qubit, piece);
            Some(Sfx::Place)
        }
        None if current != Cell::Empty => {
            edit_cell(session, col, qubit, Cell::Empty);
            Some(Sfx::Remove)
        }
        None => Some(Sfx::Error),
    }
}

/// Toggles the held palette piece: selecting the held piece again puts it down.
pub fn toggle_selection(session: &mut Session, piece: Cell) -> bool {
    session.selected = if session.selected == Some(piece) {
        None
    } else {
        Some(piece)
    };
    true
}

/// Sets the held piece. Returns whether it changed.
pub fn select(session: &mut Session, piece: Option<Cell>) -> bool {
    if session.selected == piece {
        return false;
    }
    session.selected = piece;
    true
}

/// Moves the cursor to `cursor`, clamped to `0..=n_columns`. Returns whether it changed.
pub fn set_cursor(session: &mut Session, cursor: usize) -> bool {
    let target = cursor.min(session.circuit.n_columns());
    if session.cursor == target {
        return false;
    }
    session.cursor = target;
    // Measurements were taken of the state at the old cursor position.
    forget_measurements(session);
    true
}

/// Steps the cursor one column forward or back, clamped. Returns whether it changed.
pub fn step_cursor(session: &mut Session, forward: bool) -> bool {
    let current = session.cursor;
    let target = if forward {
        current + 1
    } else {
        current.saturating_sub(1)
    };
    set_cursor(session, target)
}

/// Empties the circuit, keeping its size. Returns whether anything was removed.
pub fn clear_circuit(session: &mut Session) -> bool {
    if session.circuit.gate_count() == 0 {
        return false;
    }
    session.circuit.clear();
    after_edit(session);
    true
}

/// Samples one measurement of the state shown at the cursor into `session.last_measurement`.
/// The circuit itself is not changed.
pub fn measure_once(session: &mut Session, rng: &mut impl Rng) {
    let counts = session.current_state().sample(1, rng);
    session.last_measurement = counts.iter().position(|&count| count > 0);
}

/// Takes [`SHOTS`] measurements of the state shown at the cursor into `session.shots`.
/// The circuit itself is not changed.
pub fn measure_many(session: &mut Session, rng: &mut impl Rng) {
    session.shots = Some(session.current_state().sample(SHOTS, rng));
}

/// Sizes of the board, derived from the slot size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardScale {
    /// Side length of one slot.
    pub slot: f32,
    /// Gap between neighbouring slots.
    pub gap: f32,
}

impl BoardScale {
    /// The scale for a board with `prep` fixed columns and `editable` player columns, on a wire
    /// `available_w` wide.
    pub fn for_columns(available_w: f32, prep: usize, editable: usize, fit: BoardFit) -> Self {
        let slot = fit_slot_size(available_w, prep, editable, fit);
        BoardScale {
            slot,
            gap: fit.fixed_gap.unwrap_or(slot * GAP_RATIO),
        }
    }

    /// Font size of a cell's symbol.
    pub fn font(self) -> f32 {
        self.slot * FONT_RATIO
    }
}

/// The largest slot size, within the limits of `fit`, at which one wire of `prep + editable` columns
/// fits in `available_w` logical pixels.
pub fn fit_slot_size(available_w: f32, prep: usize, editable: usize, fit: BoardFit) -> f32 {
    let cells = prep + editable;
    if cells == 0 {
        return fit.slot_max;
    }
    let dividers = usize::from(prep > 0);
    let items = cells + dividers;
    let fixed = dividers as f32 * DIVIDER_W;
    let slot = match fit.fixed_gap {
        // Every slot is one slot wide; the gaps between items have a fixed width.
        Some(gap) => (available_w - fixed - (items - 1) as f32 * gap) / cells as f32,
        // Every slot is one slot wide; every gap between items is GAP_RATIO slots wide.
        None => {
            let per_slot = cells as f32 + (items - 1) as f32 * GAP_RATIO;
            (available_w - fixed) / per_slot
        }
    };
    slot.clamp(fit.slot_min, fit.slot_max)
}

/// The width of one wire row at `scale` with `prep` fixed and `editable` player columns.
pub fn wire_row_width(scale: BoardScale, prep: usize, editable: usize) -> f32 {
    let cells = prep + editable;
    if cells == 0 {
        return 0.0;
    }
    let dividers = usize::from(prep > 0);
    let items = cells + dividers;
    cells as f32 * scale.slot + dividers as f32 * DIVIDER_W + (items - 1) as f32 * scale.gap
}

/// The palette piece a key selects, if the key names a piece and the palette contains it.
///
/// H X Y Z S T name the gates, C is Control and W is Swap. Esc is handled by the play screen.
pub fn piece_for_key(key: KeyCode, palette: &[Cell]) -> Option<Cell> {
    let piece = match key {
        KeyCode::KeyH => Cell::Gate(Gate::H),
        KeyCode::KeyX => Cell::Gate(Gate::X),
        KeyCode::KeyY => Cell::Gate(Gate::Y),
        KeyCode::KeyZ => Cell::Gate(Gate::Z),
        KeyCode::KeyS => Cell::Gate(Gate::S),
        KeyCode::KeyT => Cell::Gate(Gate::T),
        KeyCode::KeyC => Cell::Control,
        KeyCode::KeyW => Cell::Swap,
        _ => return None,
    };
    palette.contains(&piece).then_some(piece)
}

/// The keyboard shortcut shown under a palette tile. Empty for [`Cell::Empty`].
pub fn shortcut(cell: Cell) -> &'static str {
    match cell {
        Cell::Empty => "",
        Cell::Gate(gate) => gate.label(),
        Cell::Control => "C",
        Cell::Swap => "W",
    }
}

/// A one-sentence description of a piece, shown when it is held.
pub fn description(cell: Cell) -> &'static str {
    match cell {
        Cell::Empty => "",
        Cell::Gate(gate) => gate.description(),
        Cell::Control => "The gate in the same column only happens if this wire is 1.",
        Cell::Swap => "Exchanges two wires. Place two × in the same column.",
    }
}

/// The vertical connector of a column, as the top and bottom wire indices it links.
///
/// Only a valid column with a control or a swap has one. It runs from the top-most to the
/// bottom-most non-empty cell. Returns `None` otherwise, or when that span is a single wire.
pub fn connector_span(circuit: &Circuit, col: usize) -> Option<(usize, usize)> {
    if circuit.column_status(col) != ColumnStatus::Ok {
        return None;
    }
    let cells = circuit.column(col);
    if !cells
        .iter()
        .any(|cell| matches!(cell, Cell::Control | Cell::Swap))
    {
        return None;
    }
    let mut involved = cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| **cell != Cell::Empty)
        .map(|(qubit, _)| qubit);
    let top = involved.next()?;
    let bottom = involved.next_back().unwrap_or(top);
    (top < bottom).then_some((top, bottom))
}

/// The columns that cannot be applied, with the reason, in column order.
pub fn invalid_columns(circuit: &Circuit) -> Vec<(usize, &'static str)> {
    (0..circuit.n_columns())
        .filter_map(|col| match circuit.column_status(col) {
            ColumnStatus::Invalid(reason) => Some((col, reason)),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------------------------

/// Runs an edit on the session and marks it changed only if `edit` reports a change.
fn with_session(session: &mut ResMut<Session>, edit: impl FnOnce(&mut Session) -> bool) -> bool {
    let changed = edit(session.bypass_change_detection());
    if changed {
        session.set_changed();
    }
    changed
}

/// Adds the host container under every new [`EditorRoot`]. Its contents are built by [`rebuild_editor`].
fn spawn_editor(
    mut commands: Commands,
    roots: Query<Entity, Added<EditorRoot>>,
    metrics: Res<UiMetrics>,
) {
    for root in &roots {
        commands.spawn((
            EditorHost,
            ChildOf(root),
            Node {
                width: percent(100),
                flex_direction: FlexDirection::Column,
                row_gap: px(metrics.pick(12.0, 8.0)),
                ..default()
            },
        ));
    }
}

/// Rebuilds the board, palette and controls whenever the session changes or a host appears.
fn rebuild_editor(
    mut commands: Commands,
    session: Res<Session>,
    fonts: Res<Fonts>,
    metrics: Res<UiMetrics>,
    hosts: Query<Entity, With<EditorHost>>,
    new_hosts: Query<(), Added<EditorHost>>,
) {
    if !session.is_changed() && new_hosts.is_empty() && !metrics.is_changed() {
        return;
    }
    let session: &Session = &session;
    let fonts: &Fonts = &fonts;
    let metrics: &UiMetrics = &metrics;
    for host in &hosts {
        commands.entity(host).despawn_children();
        commands.entity(host).with_children(|p| {
            spawn_board(p, session, fonts, metrics);
            spawn_palette(p, session, fonts, metrics);
            spawn_controls(p, session, fonts, metrics);
        });
    }
}

/// The circuit board: one row per wire, with prep tiles, editable slots, connectors and the cursor.
fn spawn_board(
    p: &mut ChildSpawnerCommands,
    session: &Session,
    fonts: &Fonts,
    metrics: &UiMetrics,
) {
    let circuit = &session.circuit;
    let n_qubits = circuit.n_qubits();
    let n_columns = circuit.n_columns();
    let prep = &session.level.prep;
    let reasons = invalid_columns(circuit);
    let scale = BoardScale::for_columns(
        metrics.board_wire_w(),
        prep.len(),
        n_columns,
        metrics.board_fit(),
    );
    let label = |qubit: usize| {
        if metrics.is_phone() {
            format!("q{qubit}")
        } else {
            format!("q{qubit} |0⟩")
        }
    };

    p.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            padding: UiRect::all(px(metrics.board_pad())),
            border_radius: BorderRadius::all(px(metrics.radius())),
            ..default()
        },
        BackgroundColor(BG),
    ))
    .with_children(|board| {
        for qubit in 0..n_qubits {
            board
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(metrics.label_gap()),
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        Node {
                            width: px(metrics.label_w()),
                            flex_shrink: 0.0,
                            ..default()
                        },
                        text(label(qubit), &fonts.mono, metrics.pick(16.0, 14.0), TEXT),
                    ));
                    row.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: px(scale.gap),
                        ..default()
                    })
                    .with_children(|wire| {
                        wire.spawn(wire_line(scale));
                        for prep_column in prep {
                            let cell = prep_column.get(qubit).copied().unwrap_or(Cell::Empty);
                            wire.spawn(prep_tile(cell, scale, fonts));
                        }
                        if !prep.is_empty() {
                            wire.spawn(prep_divider(scale));
                        }
                        for col in 0..n_columns {
                            wire.spawn(slot_bundle(session, col, qubit, scale, fonts));
                        }
                    });
                });
        }
        if !reasons.is_empty() {
            let lines: Vec<String> = reasons
                .iter()
                .map(|(col, reason)| format!("Column {}: {reason}", col + 1))
                .collect();
            board.spawn((
                Node {
                    margin: UiRect::top(px(metrics.pick(10.0, 6.0))),
                    ..default()
                },
                text(
                    lines.join("\n"),
                    &fonts.regular,
                    metrics.pick(15.0, 14.0),
                    RED,
                ),
            ));
        }
    });
}

/// The horizontal wire behind a row of slots. Spawned first so it draws underneath the tiles.
fn wire_line(scale: BoardScale) -> impl Bundle {
    (
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            top: px(scale.slot / 2.0 - 1.0),
            height: px(2),
            ..default()
        },
        BackgroundColor(WIRE),
    )
}

/// A greyed, non-interactive tile for one cell of the level's fixed `prep` columns.
fn prep_tile(cell: Cell, scale: BoardScale, fonts: &Fonts) -> impl Bundle + use<> {
    let fill = if cell == Cell::Empty {
        PANEL
    } else {
        cell_color(cell).with_alpha(0.3)
    };
    (
        Pickable::IGNORE,
        Node {
            width: px(scale.slot),
            height: px(scale.slot),
            flex_shrink: 0.0,
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(10)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(fill),
        BorderColor::all(WIRE.with_alpha(0.4)),
        children![(
            Pickable::IGNORE,
            text(cell_label(cell), &fonts.bold, scale.font(), TEXT_DIM)
        )],
    )
}

/// The thin divider between the prep tiles and the editable columns.
fn prep_divider(scale: BoardScale) -> impl Bundle {
    (
        Pickable::IGNORE,
        Node {
            width: px(2),
            height: px(scale.slot),
            flex_shrink: 0.0,
            margin: UiRect::horizontal(px(4)),
            ..default()
        },
        BackgroundColor(WIRE),
    )
}

/// One editable slot. Its colours and outline follow the circuit; its hover preview is updated
/// by [`update_previews`] so that hovering never rebuilds the board.
fn slot_bundle(
    session: &Session,
    col: usize,
    qubit: usize,
    scale: BoardScale,
    fonts: &Fonts,
) -> impl Bundle + use<> {
    let cell = session.circuit.get(col, qubit);
    let alpha = if col >= session.cursor { 0.35 } else { 1.0 };
    let (up, down) = match connector_span(&session.circuit, col) {
        Some((top, bottom)) => (
            qubit > top && qubit <= bottom,
            qubit >= top && qubit < bottom,
        ),
        None => (false, false),
    };
    let cursor_here = col == session.cursor && session.cursor < session.circuit.n_columns();
    let (outline_width, outline_color) = match session.circuit.column_status(col) {
        ColumnStatus::Invalid(_) => (2.0, RED),
        _ => (0.0, Color::NONE),
    };
    let (fill, border, label_color) = if cell == Cell::Empty {
        (PANEL, WIRE.with_alpha(0.6 * alpha), BG)
    } else {
        (
            cell_color(cell).with_alpha(alpha),
            Color::NONE,
            BG.with_alpha(alpha),
        )
    };

    (
        Slot { col, qubit },
        Hovered::default(),
        Node {
            width: px(scale.slot),
            height: px(scale.slot),
            flex_shrink: 0.0,
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(10)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(fill),
        BorderColor::all(border),
        Outline {
            width: px(outline_width),
            offset: px(0),
            color: outline_color,
        },
        observe(on_slot_click),
        children![
            connector_half(up, false, scale),
            connector_half(down, true, scale),
            cursor_marker(cursor_here, scale),
            (
                PreviewNode,
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0),
                    top: px(0),
                    width: percent(100),
                    height: percent(100),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(px(10)),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                Visibility::Hidden,
                text("", &fonts.bold, scale.font(), BG),
            ),
            (
                Pickable::IGNORE,
                text(cell_label(cell), &fonts.bold, scale.font(), label_color),
            ),
        ],
    )
}

/// Half of a column's connector inside one slot: the upper half (`lower == false`) runs from the
/// top edge to the centre, the lower half from the centre to the bottom edge.
fn connector_half(on: bool, lower: bool, scale: BoardScale) -> impl Bundle {
    (
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            left: px(scale.slot / 2.0 - 1.0),
            top: if lower { percent(50) } else { px(0) },
            width: px(2),
            height: percent(50),
            display: if on { Display::Flex } else { Display::None },
            ..default()
        },
        BackgroundColor(TEXT_DIM),
    )
}

/// The thin accent bar in the gap just left of the cursor column.
fn cursor_marker(on: bool, scale: BoardScale) -> impl Bundle {
    (
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            left: px(-(scale.gap / 2.0 + 1.5)),
            top: px(0),
            width: px(3),
            height: px(scale.slot),
            display: if on { Display::Flex } else { Display::None },
            ..default()
        },
        BackgroundColor(ACCENT),
    )
}

/// The palette: one tile per piece. On the desktop each tile has its name and shortcut under it; on
/// a phone the tiles are one row of bare squares, and the held piece's description sits below.
fn spawn_palette(
    p: &mut ChildSpawnerCommands,
    session: &Session,
    fonts: &Fonts,
    metrics: &UiMetrics,
) {
    let phone = metrics.is_phone();
    let inner_w = metrics.editor_w() - 2.0 * metrics.panel_pad() - 8.0;
    p.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(metrics.pick(10.0, 6.0)),
            padding: UiRect::all(px(metrics.pick(12.0, 4.0))),
            border_radius: BorderRadius::all(px(metrics.radius())),
            ..default()
        },
        BackgroundColor(BG),
    ))
    .with_children(|panel| {
        panel
            .spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: if phone {
                    FlexWrap::NoWrap
                } else {
                    FlexWrap::Wrap
                },
                column_gap: px(if phone { PHONE_TILE_GAP } else { 10.0 }),
                row_gap: px(10),
                ..default()
            })
            .with_children(|row| {
                let tile = palette_tile_size(inner_w, session.level.palette.len());
                for &piece in &session.level.palette {
                    let selected = session.selected == Some(piece);
                    if phone {
                        row.spawn(palette_tile_phone(piece, selected, fonts, tile));
                    } else {
                        row.spawn(palette_tile(piece, selected, fonts));
                    }
                }
            });
        let hint = match (session.selected, phone) {
            (Some(piece), _) => format!("{}: {}", cell_name(piece), description(piece)),
            (None, true) => "Tap a piece, then a slot.".to_owned(),
            (None, false) => {
                "Click a piece to pick it up, then click a slot. Esc puts it down.".to_owned()
            }
        };
        panel.spawn(text(
            hint,
            &fonts.regular,
            metrics.pick(15.0, 14.0),
            TEXT_DIM,
        ));
    });
}

/// One desktop palette tile. Selecting it picks the piece up; the selected tile has a bright outline.
fn palette_tile(piece: Cell, selected: bool, fonts: &Fonts) -> impl Bundle + use<> {
    let (outline_width, outline_color) = if selected {
        (3.0, TEXT)
    } else {
        (0.0, Color::NONE)
    };
    (
        PalettePiece(piece),
        Node {
            width: px(92),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(4),
            ..default()
        },
        observe(on_palette_click),
        children![
            (
                Pickable::IGNORE,
                Node {
                    width: px(PALETTE_SLOT),
                    height: px(PALETTE_SLOT),
                    border_radius: BorderRadius::all(px(10)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(cell_color(piece)),
                Outline {
                    width: px(outline_width),
                    offset: px(2),
                    color: outline_color,
                },
                children![(
                    Pickable::IGNORE,
                    text(cell_label(piece), &fonts.bold, 28.0, BG)
                )],
            ),
            (
                Pickable::IGNORE,
                text(cell_name(piece), &fonts.regular, 12.0, TEXT),
            ),
            (
                Pickable::IGNORE,
                text(shortcut(piece), &fonts.mono, 14.0, ACCENT),
            ),
        ],
    )
}

/// One phone palette tile: a bare square of `side` with the piece's symbol.
fn palette_tile_phone(
    piece: Cell,
    selected: bool,
    fonts: &Fonts,
    side: f32,
) -> impl Bundle + use<> {
    let (outline_width, outline_color) = if selected {
        (3.0, TEXT)
    } else {
        (0.0, Color::NONE)
    };
    (
        PalettePiece(piece),
        Node {
            width: px(side),
            height: px(side),
            flex_shrink: 0.0,
            border_radius: BorderRadius::all(px(8)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(cell_color(piece)),
        Outline {
            width: px(outline_width),
            offset: px(2),
            color: outline_color,
        },
        observe(on_palette_click),
        children![(
            Pickable::IGNORE,
            text(cell_label(piece), &fonts.bold, 22.0, BG)
        )],
    )
}

/// The controls row (cursor, clear, measure) and the readouts under it.
fn spawn_controls(
    p: &mut ChildSpawnerCommands,
    session: &Session,
    fonts: &Fonts,
    metrics: &UiMetrics,
) {
    let n_columns = session.circuit.n_columns();
    let readout = readout_text(session);
    // Phone buttons are touch-sized, so each is at least 40 high; the row has seven of them.
    let nav = if metrics.is_phone() {
        ButtonLook::compact(false, 14.0, 40.0)
    } else {
        ButtonLook::plain(false)
    };
    let action = if metrics.is_phone() {
        ButtonLook::compact(false, 14.0, 0.0)
    } else {
        ButtonLook::plain(false)
    };
    let step_label = if metrics.is_phone() {
        format!("{}/{}", session.cursor, n_columns)
    } else {
        format!("Step {} / {}", session.cursor, n_columns)
    };
    p.spawn(Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(8),
        ..default()
    })
    .with_children(|controls| {
        controls
            .spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: if metrics.is_phone() {
                    FlexWrap::NoWrap
                } else {
                    FlexWrap::Wrap
                },
                align_items: AlignItems::Center,
                column_gap: px(metrics.pick(8.0, 3.0)),
                row_gap: px(8),
                ..default()
            })
            .with_children(|row| {
                row.spawn((
                    styled_button("|◀", fonts, nav),
                    NoClickSound,
                    observe(
                        |_: On<Activate>,
                         mut session: ResMut<Session>,
                         mut sfx: MessageWriter<Sfx>| {
                            if with_session(&mut session, |s| set_cursor(s, 0)) {
                                sfx.write(Sfx::Click);
                            }
                        },
                    ),
                ));
                row.spawn((
                    styled_button(
                        if metrics.is_phone() {
                            "◀"
                        } else {
                            "◀ Step"
                        },
                        fonts,
                        nav,
                    ),
                    NoClickSound,
                    observe(
                        |_: On<Activate>,
                         mut session: ResMut<Session>,
                         mut sfx: MessageWriter<Sfx>| {
                            if with_session(&mut session, |s| step_cursor(s, false)) {
                                sfx.write(Sfx::Click);
                            }
                        },
                    ),
                ));
                row.spawn((
                    styled_button(
                        if metrics.is_phone() {
                            "▶"
                        } else {
                            "Step ▶"
                        },
                        fonts,
                        nav,
                    ),
                    NoClickSound,
                    observe(
                        |_: On<Activate>,
                         mut session: ResMut<Session>,
                         mut sfx: MessageWriter<Sfx>| {
                            if with_session(&mut session, |s| step_cursor(s, true)) {
                                sfx.write(Sfx::Click);
                            }
                        },
                    ),
                ));
                row.spawn((
                    styled_button("▶|", fonts, nav),
                    NoClickSound,
                    observe(
                        |_: On<Activate>,
                         mut session: ResMut<Session>,
                         mut sfx: MessageWriter<Sfx>| {
                            if with_session(&mut session, |s| set_cursor(s, usize::MAX)) {
                                sfx.write(Sfx::Click);
                            }
                        },
                    ),
                ));
                row.spawn((
                    styled_button("Clear", fonts, action),
                    NoClickSound,
                    observe(
                        |_: On<Activate>,
                         mut session: ResMut<Session>,
                         mut sfx: MessageWriter<Sfx>| {
                            if with_session(&mut session, clear_circuit) {
                                sfx.write(Sfx::Remove);
                            }
                        },
                    ),
                ));
                row.spawn((
                    styled_button("Measure", fonts, action),
                    NoClickSound,
                    observe(
                        |_: On<Activate>,
                         mut session: ResMut<Session>,
                         mut sfx: MessageWriter<Sfx>| {
                            let mut rng = rand::rng();
                            with_session(&mut session, |s| {
                                measure_once(s, &mut rng);
                                true
                            });
                            sfx.write(Sfx::Measure);
                        },
                    ),
                ));
                row.spawn((
                    styled_button(
                        if metrics.is_phone() {
                            "×100"
                        } else {
                            "Measure ×100"
                        },
                        fonts,
                        action,
                    ),
                    NoClickSound,
                    observe(
                        |_: On<Activate>,
                         mut session: ResMut<Session>,
                         mut sfx: MessageWriter<Sfx>| {
                            let mut rng = rand::rng();
                            with_session(&mut session, |s| {
                                measure_many(s, &mut rng);
                                true
                            });
                            sfx.write(Sfx::Measure);
                        },
                    ),
                ));
                row.spawn(text(
                    step_label,
                    &fonts.mono,
                    metrics.pick(16.0, 14.0),
                    GOLD,
                ));
            });
        controls.spawn(text(
            readout,
            &fonts.mono,
            metrics.pick(16.0, 14.0),
            TEXT_DIM,
        ));
    });
}

/// The measurement readout: the last single measurement and the histogram of the last x100 run.
fn readout_text(session: &Session) -> String {
    let n = session.circuit.n_qubits();
    let mut lines = Vec::new();
    if let Some(index) = session.last_measurement {
        lines.push(format!("Measured {}", basis_label(index, n)));
    }
    if let Some(shots) = &session.shots {
        let parts: Vec<String> = shots
            .iter()
            .enumerate()
            .filter(|(_, count)| **count > 0)
            .map(|(index, count)| format!("{} {count}", basis_label(index, n)))
            .collect();
        lines.push(format!("{SHOTS} shots: {}", parts.join("  ")));
    }
    lines.join("\n")
}

/// Slot click: left places, removes or is refused; right removes. See [`click_slot`].
fn on_slot_click(
    click: On<PointerClick>,
    slots: Query<&Slot>,
    mut session: ResMut<Session>,
    mut sfx: MessageWriter<Sfx>,
) {
    let Ok(slot) = slots.get(click.entity) else {
        return;
    };
    let secondary = match click.button {
        PointerButton::Primary => false,
        PointerButton::Secondary => true,
        PointerButton::Middle => return,
    };
    let outcome = click_slot(
        session.bypass_change_detection(),
        slot.col,
        slot.qubit,
        secondary,
    );
    if matches!(outcome, Some(Sfx::Place | Sfx::Remove)) {
        session.set_changed();
    }
    if let Some(effect) = outcome {
        sfx.write(effect);
    }
}

/// Palette tile click: toggles the held piece.
fn on_palette_click(
    click: On<PointerClick>,
    pieces: Query<&PalettePiece>,
    mut session: ResMut<Session>,
    mut sfx: MessageWriter<Sfx>,
) {
    if click.button != PointerButton::Primary {
        return;
    }
    let Ok(PalettePiece(piece)) = pieces.get(click.entity) else {
        return;
    };
    let piece = *piece;
    with_session(&mut session, |s| toggle_selection(s, piece));
    sfx.write(Sfx::Click);
}

/// Shows the held piece as a translucent preview in the hovered slot.
fn update_previews(
    session: Res<Session>,
    slots: Query<(&Slot, &Hovered)>,
    mut previews: Query<
        (&ChildOf, &mut Visibility, &mut BackgroundColor, &mut Text),
        With<PreviewNode>,
    >,
) {
    for (parent, mut visibility, mut background, mut label) in &mut previews {
        let Ok((slot, hovered)) = slots.get(parent.parent()) else {
            continue;
        };
        let preview = session
            .selected
            .filter(|&piece| hovered.get() && session.circuit.get(slot.col, slot.qubit) != piece);
        let wanted = if preview.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
        if let Some(piece) = preview {
            let color = cell_color(piece).with_alpha(0.5);
            if background.0 != color {
                background.0 = color;
            }
            if label.0 != cell_label(piece) {
                label.0 = cell_label(piece).to_owned();
            }
        }
    }
}

/// Keyboard: H X Y Z S T C W pick a piece, arrows step the cursor, Backspace/Delete clear,
/// M measures once. Esc is handled by the play screen.
fn keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    mut session: ResMut<Session>,
    mut sfx: MessageWriter<Sfx>,
) {
    const PIECE_KEYS: [KeyCode; 8] = [
        KeyCode::KeyH,
        KeyCode::KeyX,
        KeyCode::KeyY,
        KeyCode::KeyZ,
        KeyCode::KeyS,
        KeyCode::KeyT,
        KeyCode::KeyC,
        KeyCode::KeyW,
    ];
    for key in PIECE_KEYS {
        if keys.just_pressed(key) {
            if let Some(piece) = piece_for_key(key, &session.level.palette) {
                with_session(&mut session, |s| select(s, Some(piece)));
            }
            break;
        }
    }
    if keys.just_pressed(KeyCode::ArrowLeft) {
        with_session(&mut session, |s| step_cursor(s, false));
    }
    if keys.just_pressed(KeyCode::ArrowRight) {
        with_session(&mut session, |s| step_cursor(s, true));
    }
    let clear_pressed = keys.just_pressed(KeyCode::Backspace) || keys.just_pressed(KeyCode::Delete);
    if clear_pressed && with_session(&mut session, clear_circuit) {
        sfx.write(Sfx::Remove);
    }
    if keys.just_pressed(KeyCode::KeyM) {
        let mut rng = rand::rng();
        with_session(&mut session, |s| {
            measure_once(s, &mut rng);
            true
        });
        sfx.write(Sfx::Measure);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quantum::Level;

    /// A two-wire, three-column session with an empty circuit and the given palette.
    fn session(palette: Vec<Cell>) -> Session {
        let level = Level {
            id: "test".into(),
            title: "Test".into(),
            concept: String::new(),
            lesson: String::new(),
            goal: String::new(),
            hint: String::new(),
            qubits: 2,
            columns: 3,
            palette,
            prep: Vec::new(),
            solution: Vec::new(),
            par: None,
        };
        let circuit = level.empty_circuit();
        Session {
            level_index: Some(0),
            level,
            circuit,
            selected: None,
            cursor: 3,
            solved: false,
            shots: None,
            last_measurement: None,
        }
    }

    fn h() -> Cell {
        Cell::Gate(Gate::H)
    }

    #[test]
    fn left_click_places_then_removes_the_held_piece() {
        let mut s = session(vec![h()]);
        s.selected = Some(h());
        assert_eq!(click_slot(&mut s, 0, 1, false), Some(Sfx::Place));
        assert_eq!(s.circuit.get(0, 1), h());
        assert_eq!(click_slot(&mut s, 0, 1, false), Some(Sfx::Remove));
        assert_eq!(s.circuit.get(0, 1), Cell::Empty);
    }

    #[test]
    fn placing_a_different_piece_replaces_it() {
        let mut s = session(vec![h(), Cell::Control]);
        s.selected = Some(h());
        click_slot(&mut s, 1, 0, false);
        s.selected = Some(Cell::Control);
        assert_eq!(click_slot(&mut s, 1, 0, false), Some(Sfx::Place));
        assert_eq!(s.circuit.get(1, 0), Cell::Control);
    }

    #[test]
    fn left_click_without_selection_removes_or_refuses() {
        let mut s = session(vec![h()]);
        assert_eq!(click_slot(&mut s, 0, 0, false), Some(Sfx::Error));
        assert_eq!(s.circuit.gate_count(), 0);
        s.circuit.set(2, 1, h());
        assert_eq!(click_slot(&mut s, 2, 1, false), Some(Sfx::Remove));
        assert_eq!(s.circuit.gate_count(), 0);
    }

    #[test]
    fn right_click_removes_filled_slots_only() {
        let mut s = session(vec![h()]);
        s.selected = Some(h());
        assert_eq!(click_slot(&mut s, 0, 0, true), None);
        s.circuit.set(0, 0, h());
        assert_eq!(click_slot(&mut s, 0, 0, true), Some(Sfx::Remove));
        assert_eq!(s.circuit.get(0, 0), Cell::Empty);
    }

    #[test]
    fn edits_reset_cursor_shots_and_measurement() {
        let mut s = session(vec![h()]);
        s.cursor = 0;
        s.shots = Some(vec![1, 2, 3, 4]);
        s.last_measurement = Some(2);
        s.selected = Some(h());
        click_slot(&mut s, 1, 1, false);
        assert_eq!(s.cursor, 3);
        assert!(s.shots.is_none());
        assert!(s.last_measurement.is_none());
    }

    #[test]
    fn out_of_range_and_no_op_edits_change_nothing() {
        let mut s = session(vec![h()]);
        s.cursor = 1;
        s.selected = Some(h());
        assert_eq!(click_slot(&mut s, 9, 0, false), None);
        assert!(!edit_cell(&mut s, 0, 0, Cell::Empty));
        assert_eq!(s.cursor, 1);
        assert!(!clear_circuit(&mut s));
        assert_eq!(s.cursor, 1);
    }

    #[test]
    fn clear_empties_and_shows_whole_circuit() {
        let mut s = session(vec![h()]);
        s.circuit.set(0, 0, h());
        s.cursor = 0;
        assert!(clear_circuit(&mut s));
        assert_eq!(s.circuit.gate_count(), 0);
        assert_eq!(s.cursor, 3);
    }

    #[test]
    fn toggle_and_select_behave() {
        let mut s = session(vec![h()]);
        toggle_selection(&mut s, h());
        assert_eq!(s.selected, Some(h()));
        toggle_selection(&mut s, h());
        assert_eq!(s.selected, None);
        assert!(select(&mut s, Some(h())));
        assert!(!select(&mut s, Some(h())));
    }

    #[test]
    fn cursor_steps_and_clamps() {
        let mut s = session(vec![h()]);
        assert!(set_cursor(&mut s, 0));
        assert!(!step_cursor(&mut s, false));
        assert!(step_cursor(&mut s, true));
        assert_eq!(s.cursor, 1);
        assert!(set_cursor(&mut s, usize::MAX));
        assert_eq!(s.cursor, 3);
        assert!(!step_cursor(&mut s, true));
    }

    #[test]
    fn keys_only_select_palette_pieces() {
        let palette = [h(), Cell::Control];
        assert_eq!(piece_for_key(KeyCode::KeyH, &palette), Some(h()));
        assert_eq!(piece_for_key(KeyCode::KeyC, &palette), Some(Cell::Control));
        assert_eq!(piece_for_key(KeyCode::KeyX, &palette), None);
        assert_eq!(piece_for_key(KeyCode::KeyW, &palette), None);
        assert_eq!(piece_for_key(KeyCode::KeyM, &palette), None);
        assert_eq!(
            piece_for_key(KeyCode::KeyW, &[Cell::Swap]),
            Some(Cell::Swap)
        );
    }

    #[test]
    fn connector_spans_involved_wires_of_a_valid_column() {
        // The test session has two wires.
        let mut s = session(vec![h(), Cell::Control, Cell::Swap]);
        // Control on wire 0, gate on wire 1: spans 0..=1.
        s.circuit.set(0, 0, Cell::Control);
        s.circuit.set(0, 1, h());
        assert_eq!(connector_span(&s.circuit, 0), Some((0, 1)));
        // A gate alone needs no connector.
        s.circuit.set(1, 1, h());
        assert_eq!(connector_span(&s.circuit, 1), None);
        // An invalid column (control with nothing to control) has no connector.
        s.circuit.set(2, 0, Cell::Control);
        assert_eq!(connector_span(&s.circuit, 2), None);
        // A valid swap pair spans its two wires.
        s.circuit.set(2, 0, Cell::Swap);
        s.circuit.set(2, 1, Cell::Swap);
        assert_eq!(connector_span(&s.circuit, 2), Some((0, 1)));
    }

    #[test]
    fn invalid_columns_are_reported_in_order() {
        let mut s = session(vec![h(), Cell::Swap]);
        s.circuit.set(1, 0, Cell::Swap);
        let bad = invalid_columns(&s.circuit);
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0].0, 1);
    }

    #[test]
    fn measurements_do_not_touch_the_circuit() {
        let mut s = session(vec![h()]);
        s.circuit.set(0, 0, h());
        let before = s.circuit.clone();
        let mut rng = rand::rng();
        measure_once(&mut s, &mut rng);
        assert!(s.last_measurement.is_some());
        measure_many(&mut s, &mut rng);
        let shots = s.shots.clone().expect("shots recorded");
        assert_eq!(shots.iter().sum::<usize>(), SHOTS);
        assert_eq!(s.circuit, before);
    }

    #[test]
    fn descriptions_and_shortcuts_cover_every_piece() {
        for gate in Gate::ALL {
            assert_eq!(shortcut(Cell::Gate(gate)), gate.label());
            assert!(!description(Cell::Gate(gate)).is_empty());
        }
        assert_eq!(shortcut(Cell::Control), "C");
        assert_eq!(shortcut(Cell::Swap), "W");
        assert!(!description(Cell::Control).is_empty());
        assert!(!description(Cell::Swap).is_empty());
    }

    #[test]
    fn board_slots_fit_the_centre_column_and_clamp() {
        let fit = BoardFit::WIDE;
        // Sandbox: 8 editable columns, no prep. Grover: 2 prep columns and 5 editable.
        for (prep, editable) in [(0, 8), (2, 5), (0, 3), (1, 7), (0, 1)] {
            let slot = fit_slot_size(BOARD_WIRE_W, prep, editable, fit);
            assert!(
                (SLOT_MIN..=SLOT_MAX).contains(&slot),
                "{prep}+{editable}: {slot}"
            );
            let scale = BoardScale::for_columns(BOARD_WIRE_W, prep, editable, fit);
            assert_eq!(scale.slot, slot);
            if slot > SLOT_MIN && slot < SLOT_MAX {
                let width = wire_row_width(scale, prep, editable);
                assert!(
                    width <= BOARD_WIRE_W + 1e-3,
                    "{prep}+{editable}: row {width}"
                );
                assert!(
                    width > BOARD_WIRE_W - 1.0,
                    "{prep}+{editable}: row {width} is not filling"
                );
            }
        }
        // Few columns use the largest slot; the font and gap follow the slot.
        assert_eq!(fit_slot_size(BOARD_WIRE_W, 0, 2, fit), SLOT_MAX);
        let big = BoardScale::for_columns(BOARD_WIRE_W, 0, 2, fit);
        assert!((big.font() - 28.0).abs() < 1e-4 && (big.gap - 10.0).abs() < 1e-4);
        // Many columns stop at the minimum rather than going below it.
        assert_eq!(fit_slot_size(BOARD_WIRE_W, 0, 40, fit), SLOT_MIN);
    }

    #[test]
    fn phone_boards_fit_a_portrait_phone_with_tap_sized_slots() {
        use crate::game::{LayoutMode, UiMetrics};
        // A 390 wide phone is 400 design units across; its wire is what the metrics leave.
        let metrics = UiMetrics::new(LayoutMode::PhonePortrait, Vec2::new(390.0, 844.0), 0.975);
        let fit = metrics.board_fit();
        let wire = metrics.board_wire_w();
        // Every real board, the sandbox's eight columns included, keeps slots of at least 40 and fits.
        let levels =
            crate::quantum::LevelSet::from_ron_str(include_str!("../../assets/levels/levels.ron"))
                .expect("levels parse");
        let mut shapes: Vec<(usize, usize)> = vec![(0, 8)];
        shapes.extend(levels.levels.iter().map(|l| (l.prep.len(), l.columns)));
        for (prep, editable) in shapes {
            let slot = fit_slot_size(wire, prep, editable, fit);
            assert!(slot >= 40.0 - 1e-3, "{prep}+{editable}: {slot}");
            let scale = BoardScale::for_columns(wire, prep, editable, fit);
            assert_eq!(scale.gap, 3.0);
            let row = wire_row_width(scale, prep, editable);
            assert!(
                row <= wire + 1e-3,
                "{prep}+{editable}: row {row} > wire {wire}"
            );
        }
    }

    #[test]
    fn palette_tiles_shrink_to_one_row() {
        // Eight tiles of 44 with 4-unit gaps need 380 units; a narrower row shrinks them to 40 at least.
        assert_eq!(palette_tile_size(380.0, 8), 44.0);
        assert_eq!(palette_tile_size(372.0, 8), 43.0);
        assert_eq!(palette_tile_size(10.0, 8), 40.0);
        assert_eq!(palette_tile_size(400.0, 1), 44.0);
    }

    #[test]
    fn cursor_change_clears_measurements() {
        let mut s = session(vec![h()]);
        s.cursor = 2;
        s.shots = Some(vec![1, 2, 3, 4]);
        s.last_measurement = Some(1);
        assert!(set_cursor(&mut s, 1));
        assert!(s.shots.is_none());
        assert!(s.last_measurement.is_none());

        s.shots = Some(vec![1, 2, 3, 4]);
        s.last_measurement = Some(1);
        assert!(step_cursor(&mut s, true));
        assert!(s.shots.is_none() && s.last_measurement.is_none());

        // A cursor move that changes nothing keeps the readouts.
        s.shots = Some(vec![1, 2, 3, 4]);
        let here = s.cursor;
        assert!(!set_cursor(&mut s, here));
        assert!(s.shots.is_some());
    }

    #[test]
    fn measurements_sample_the_state_at_the_cursor() {
        // H on wire 0 in column 0. At cursor 0 nothing has been applied, so every shot is |00>.
        let mut s = session(vec![h()]);
        s.circuit.set(0, 0, h());
        s.cursor = 0;
        let mut rng = rand::rng();
        measure_many(&mut s, &mut rng);
        assert_eq!(s.shots.as_ref().expect("shots")[0], SHOTS);
        measure_once(&mut s, &mut rng);
        assert_eq!(s.last_measurement, Some(0));
    }
}
