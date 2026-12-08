use super::gate::Gate;
use serde::{Deserialize, Serialize};

/// One cell of the circuit grid: what sits on one wire in one time step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Cell {
    #[default]
    Empty,
    Gate(Gate),
    /// A control dot: the operation in this column only happens if this wire is `|1>`.
    Control,
    /// One end of a swap. A column needs exactly two of these to be valid.
    Swap,
}

/// Whether a column can be applied to a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnStatus {
    /// The column does something.
    Ok,
    /// The column contains nothing.
    Empty,
    /// The column cannot be applied. The string is a human readable reason.
    Invalid(&'static str),
}

/// Checks a single column against the Quirk-style rules. `cells` may be shorter
/// than `n_qubits` (missing wires are treated as `Empty`).
pub(crate) fn validate_column(cells: &[Cell], n_qubits: usize) -> ColumnStatus {
    if cells.len() > n_qubits {
        return ColumnStatus::Invalid("column has more cells than the circuit has qubits");
    }
    let mut controls = 0usize;
    let mut swaps = 0usize;
    let mut targets = 0usize;
    for cell in cells {
        match cell {
            Cell::Empty => {}
            Cell::Gate(_) => targets += 1,
            Cell::Control => controls += 1,
            Cell::Swap => swaps += 1,
        }
    }
    if swaps == 1 {
        return ColumnStatus::Invalid("a swap needs a second swap partner in the same column");
    }
    if swaps >= 3 {
        return ColumnStatus::Invalid("a column can hold at most two swaps");
    }
    if controls > 0 && targets + swaps == 0 {
        return ColumnStatus::Invalid("a control needs a gate to control");
    }
    if controls + targets + swaps == 0 {
        return ColumnStatus::Empty;
    }
    ColumnStatus::Ok
}

/// A circuit is a grid of columns (time steps, left to right) by qubits (wires, top to bottom).
///
/// Every column has exactly `n_qubits` cells. Out-of-range accessors are forgiving so the
/// editor can hit-test freely: [`Circuit::get`] returns `Cell::Empty`, [`Circuit::set`]
/// ignores the write and [`Circuit::column`] returns an empty slice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "CircuitData")]
pub struct Circuit {
    n_qubits: usize,
    columns: Vec<Vec<Cell>>,
}

/// On-disk form of a [`Circuit`]. Columns may be shorter than `n_qubits`.
#[derive(Deserialize)]
struct CircuitData {
    n_qubits: usize,
    columns: Vec<Vec<Cell>>,
}

impl TryFrom<CircuitData> for Circuit {
    type Error = String;

    fn try_from(data: CircuitData) -> Result<Self, Self::Error> {
        Circuit::try_from_columns(data.n_qubits, data.columns)
    }
}

impl Circuit {
    /// An empty circuit with `n_qubits` wires and `n_columns` time steps.
    pub fn new(n_qubits: usize, n_columns: usize) -> Self {
        Circuit {
            n_qubits,
            columns: vec![vec![Cell::Empty; n_qubits]; n_columns],
        }
    }

    /// Builds a circuit from columns. Short columns are padded with `Empty`.
    ///
    /// # Panics
    /// Panics if any column has more cells than `n_qubits`.
    pub fn from_columns(n_qubits: usize, columns: Vec<Vec<Cell>>) -> Self {
        match Circuit::try_from_columns(n_qubits, columns) {
            Ok(circuit) => circuit,
            Err(msg) => panic!("{msg}"),
        }
    }

    fn try_from_columns(n_qubits: usize, mut columns: Vec<Vec<Cell>>) -> Result<Self, String> {
        for (i, column) in columns.iter_mut().enumerate() {
            if column.len() > n_qubits {
                return Err(format!(
                    "column {i} has {} cells but the circuit has only {n_qubits} qubits",
                    column.len()
                ));
            }
            column.resize(n_qubits, Cell::Empty);
        }
        Ok(Circuit { n_qubits, columns })
    }

    pub fn n_qubits(&self) -> usize {
        self.n_qubits
    }

    pub fn n_columns(&self) -> usize {
        self.columns.len()
    }

    /// The cell at `(col, qubit)`, or `Cell::Empty` if out of range.
    pub fn get(&self, col: usize, qubit: usize) -> Cell {
        self.columns
            .get(col)
            .and_then(|c| c.get(qubit))
            .copied()
            .unwrap_or(Cell::Empty)
    }

    /// Writes the cell at `(col, qubit)`. Out-of-range writes are ignored.
    pub fn set(&mut self, col: usize, qubit: usize, cell: Cell) {
        if let Some(slot) = self.columns.get_mut(col).and_then(|c| c.get_mut(qubit)) {
            *slot = cell;
        }
    }

    /// Removes every piece, keeping the circuit's dimensions.
    pub fn clear(&mut self) {
        for column in &mut self.columns {
            column.fill(Cell::Empty);
        }
    }

    /// The number of non-`Empty` cells.
    pub fn gate_count(&self) -> usize {
        self.columns
            .iter()
            .flatten()
            .filter(|cell| **cell != Cell::Empty)
            .count()
    }

    /// The cells of one column, or an empty slice if out of range.
    pub fn column(&self, col: usize) -> &[Cell] {
        self.columns.get(col).map_or(&[], Vec::as_slice)
    }

    /// Whether the column at `col` is valid, empty or invalid. Out-of-range columns are `Empty`.
    pub fn column_status(&self, col: usize) -> ColumnStatus {
        validate_column(self.column(col), self.n_qubits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_is_all_empty() {
        let c = Circuit::new(3, 4);
        assert_eq!(c.n_qubits(), 3);
        assert_eq!(c.n_columns(), 4);
        assert_eq!(c.gate_count(), 0);
        assert_eq!(c.column(2), &[Cell::Empty, Cell::Empty, Cell::Empty]);
    }

    #[test]
    fn get_set_and_out_of_range() {
        let mut c = Circuit::new(2, 2);
        c.set(1, 0, Cell::Gate(Gate::H));
        assert_eq!(c.get(1, 0), Cell::Gate(Gate::H));
        assert_eq!(c.get(0, 0), Cell::Empty);
        assert_eq!(c.gate_count(), 1);
        // Out of range: reads are Empty, writes are ignored, nothing panics.
        assert_eq!(c.get(5, 0), Cell::Empty);
        assert_eq!(c.get(0, 5), Cell::Empty);
        c.set(9, 9, Cell::Control);
        assert_eq!(c.gate_count(), 1);
        assert_eq!(c.column(9), &[] as &[Cell]);
        assert_eq!(c.column_status(9), ColumnStatus::Empty);
    }

    #[test]
    fn from_columns_pads_short_columns() {
        let c = Circuit::from_columns(3, vec![vec![Cell::Gate(Gate::X)], vec![]]);
        assert_eq!(c.n_columns(), 2);
        assert_eq!(
            c.column(0),
            &[Cell::Gate(Gate::X), Cell::Empty, Cell::Empty]
        );
        assert_eq!(c.column(1), &[Cell::Empty, Cell::Empty, Cell::Empty]);
    }

    #[test]
    #[should_panic(expected = "column 0 has 3 cells")]
    fn from_columns_panics_on_long_column() {
        let _ = Circuit::from_columns(2, vec![vec![Cell::Empty; 3]]);
    }

    #[test]
    fn clear_keeps_dimensions() {
        let mut c = Circuit::new(2, 3);
        c.set(0, 0, Cell::Swap);
        c.set(2, 1, Cell::Control);
        c.clear();
        assert_eq!(c.gate_count(), 0);
        assert_eq!(c.n_columns(), 3);
        assert_eq!(c.n_qubits(), 2);
    }

    #[test]
    fn column_status_rules() {
        use Cell::{Control, Empty, Swap};
        let g = |gate| Cell::Gate(gate);
        let status = |cells: Vec<Cell>| Circuit::from_columns(3, vec![cells]).column_status(0);

        assert_eq!(status(vec![]), ColumnStatus::Empty);
        assert_eq!(status(vec![Empty, Empty, Empty]), ColumnStatus::Empty);
        assert_eq!(status(vec![g(Gate::H), Empty, Empty]), ColumnStatus::Ok);
        assert_eq!(
            status(vec![g(Gate::H), g(Gate::X), Empty]),
            ColumnStatus::Ok
        );
        assert_eq!(status(vec![Control, g(Gate::X), Empty]), ColumnStatus::Ok);
        assert_eq!(status(vec![Control, Control, g(Gate::Z)]), ColumnStatus::Ok);
        assert_eq!(status(vec![Control, Swap, Swap]), ColumnStatus::Ok);
        assert_eq!(status(vec![Swap, Empty, Swap]), ColumnStatus::Ok);
        assert_eq!(
            status(vec![Control, Empty, Empty]),
            ColumnStatus::Invalid("a control needs a gate to control")
        );
        assert!(matches!(
            status(vec![Swap, Empty, Empty]),
            ColumnStatus::Invalid(_)
        ));
        assert!(matches!(
            status(vec![Swap, Swap, Swap]),
            ColumnStatus::Invalid(_)
        ));
    }

    #[test]
    fn serde_round_trip_and_short_column_padding() {
        let c = Circuit::from_columns(2, vec![vec![Cell::Gate(Gate::H), Cell::Control]]);
        let text = ron::to_string(&c).unwrap();
        let back: Circuit = ron::from_str(&text).unwrap();
        assert_eq!(c, back);

        let padded: Circuit = ron::from_str("(n_qubits: 2, columns: [[Gate(H)]])").unwrap();
        assert_eq!(padded.column(0), &[Cell::Gate(Gate::H), Cell::Empty]);

        let too_long: Result<Circuit, _> =
            ron::from_str("(n_qubits: 1, columns: [[Empty, Empty]])");
        assert!(too_long.is_err());
    }
}
