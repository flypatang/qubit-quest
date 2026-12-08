use super::circuit::{Cell, Circuit, ColumnStatus, validate_column};
use super::state::StateVector;
use serde::Deserialize;
use std::collections::HashSet;

/// Fidelity above which a circuit counts as having produced the target state.
const SOLVED_FIDELITY: f64 = 0.999;

/// One puzzle. Loaded from RON; see [`LevelSet::from_ron_str`].
#[derive(Clone, Debug, Deserialize)]
pub struct Level {
    pub id: String,
    pub title: String,
    /// Short tag such as "Superposition".
    pub concept: String,
    /// A few paragraphs of teaching text.
    pub lesson: String,
    /// One-line objective.
    pub goal: String,
    pub hint: String,
    /// Number of wires, 1 to 4.
    pub qubits: usize,
    /// Number of editable columns available to the player.
    pub columns: usize,
    /// The pieces the player may use.
    pub palette: Vec<Cell>,
    /// Fixed columns applied before the player's circuit.
    #[serde(default)]
    pub prep: Vec<Vec<Cell>>,
    /// Reference solution. The target state is `prep` followed by `solution`.
    pub solution: Vec<Vec<Cell>>,
    /// Gate count of the best known solution.
    #[serde(default)]
    pub par: Option<usize>,
}

/// The contents of a levels file: `(levels: [ ... ])`.
#[derive(Clone, Debug, Deserialize)]
pub struct LevelSet {
    pub levels: Vec<Level>,
}

impl LevelSet {
    /// Parses and validates a levels file.
    ///
    /// Every error message names the offending level id.
    pub fn from_ron_str(s: &str) -> Result<Self, String> {
        let set: LevelSet = ron::from_str(s).map_err(|e| format!("could not parse levels: {e}"))?;
        let mut seen = HashSet::new();
        for level in &set.levels {
            if !seen.insert(level.id.as_str()) {
                return Err(format!("level '{}': duplicate level id", level.id));
            }
            level.validate()?;
        }
        Ok(set)
    }
}

impl Level {
    fn validate(&self) -> Result<(), String> {
        let fail = |msg: String| Err(format!("level '{}': {msg}", self.id));

        if !(1..=4).contains(&self.qubits) {
            return fail(format!(
                "qubits must be between 1 and 4, found {}",
                self.qubits
            ));
        }
        if self.palette.is_empty() {
            return fail("palette is empty".into());
        }
        if self.palette.contains(&Cell::Empty) {
            return fail("palette must not contain Empty".into());
        }
        if let Err(msg) = check_columns(&self.prep, self.qubits, "prep") {
            return fail(msg);
        }
        if let Err(msg) = check_columns(&self.solution, self.qubits, "solution") {
            return fail(msg);
        }
        if self.solution.len() > self.columns {
            return fail(format!(
                "solution needs {} columns but the level only offers {}",
                self.solution.len(),
                self.columns
            ));
        }
        for column in &self.solution {
            for cell in column {
                if *cell != Cell::Empty && !self.palette.contains(cell) {
                    return fail(format!(
                        "solution uses {cell:?}, which is not in the palette"
                    ));
                }
            }
        }
        Ok(())
    }

    /// `|0...0>` after the fixed `prep` columns.
    pub fn start_state(&self) -> StateVector {
        let prep = Circuit::from_columns(self.qubits, self.prep.clone());
        StateVector::run(&prep)
    }

    /// The state the player must reach: `start_state` followed by the reference solution.
    pub fn target_state(&self) -> StateVector {
        let solution = Circuit::from_columns(self.qubits, self.solution.clone());
        StateVector::run_from(&self.start_state(), &solution)
    }

    /// A blank player circuit with `qubits` wires and `columns` time steps.
    pub fn empty_circuit(&self) -> Circuit {
        Circuit::new(self.qubits, self.columns)
    }

    /// Whether `circuit`, applied after `prep`, reaches the target state.
    ///
    /// Returns `false` if the circuit's qubit count does not match the level.
    pub fn is_solved_by(&self, circuit: &Circuit) -> bool {
        if circuit.n_qubits() != self.qubits {
            return false;
        }
        let state = StateVector::run_from(&self.start_state(), circuit);
        state.fidelity(&self.target_state()) > SOLVED_FIDELITY
    }
}

/// Checks that every column fits `qubits` wires and is a valid column.
fn check_columns(columns: &[Vec<Cell>], qubits: usize, what: &str) -> Result<(), String> {
    for (i, column) in columns.iter().enumerate() {
        if column.len() > qubits {
            return Err(format!(
                "{what} column {i} has {} cells but the level has {qubits} qubits",
                column.len()
            ));
        }
        if let ColumnStatus::Invalid(reason) = validate_column(column, qubits) {
            return Err(format!("{what} column {i} is invalid: {reason}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quantum::Gate;
    use crate::quantum::testutil::close;

    const TWO_LEVELS: &str = r#"(
        levels: [
            (
                id: "flip",
                title: "Flip it",
                concept: "Bit flip",
                lesson: "X is the quantum NOT.",
                goal: "Turn 0 into 1.",
                hint: "Use X.",
                qubits: 1,
                columns: 4,
                palette: [Gate(X), Gate(H)],
                solution: [[Gate(X)]],
                par: Some(1),
            ),
            (
                id: "bell",
                title: "Bell pair",
                concept: "Entanglement",
                lesson: "Two qubits can share a state.",
                goal: "Make a Bell pair.",
                hint: "H then a controlled X.",
                qubits: 2,
                columns: 3,
                palette: [Gate(H), Control, Gate(X)],
                prep: [[Gate(X)]],
                solution: [[Gate(H)], [Control, Gate(X)]],
            ),
        ],
    )"#;

    fn level_from(body: &str) -> Result<LevelSet, String> {
        LevelSet::from_ron_str(&format!(
            r#"(levels: [(id: "t", title: "t", concept: "c", lesson: "l", goal: "g", hint: "h",
                qubits: 2, columns: 3, palette: [Gate(H), Gate(X), Control, Swap],
                {body})])"#
        ))
    }

    #[test]
    fn parses_two_level_file_with_short_columns_and_prep() {
        let set = LevelSet::from_ron_str(TWO_LEVELS).unwrap();
        assert_eq!(set.levels.len(), 2);

        let flip = &set.levels[0];
        assert_eq!(flip.par, Some(1));
        assert!(flip.prep.is_empty());
        assert_eq!(flip.palette, vec![Cell::Gate(Gate::X), Cell::Gate(Gate::H)]);

        let bell = &set.levels[1];
        assert_eq!(bell.par, None);
        assert_eq!(bell.prep, vec![vec![Cell::Gate(Gate::X)]]);
        // The first solution column is short (one cell for two qubits) and is padded later.
        assert_eq!(bell.solution[0], vec![Cell::Gate(Gate::H)]);
    }

    #[test]
    fn start_state_applies_prep_and_target_applies_solution() {
        let set = LevelSet::from_ron_str(TWO_LEVELS).unwrap();
        let bell = &set.levels[1];
        // prep X on qubit 0 -> |10>
        let start = bell.start_state();
        assert!(close(start.prob_one(0), 1.0));
        assert!(close(start.prob_one(1), 0.0));
        // Solution H on q0 then CNOT(q0 -> q1): |10> -> (|00> - |11>)/sqrt2 after H on |1>.
        let target = bell.target_state();
        assert!(close(target.probabilities()[0b10], 0.0));
        assert!(close(
            target.probabilities()[0b00] + target.probabilities()[0b11],
            1.0
        ));
    }

    #[test]
    fn short_columns_are_accepted_in_level_data() {
        let set = level_from("prep: [], solution: [[Gate(X)]]").unwrap();
        let level = &set.levels[0];
        assert_eq!(level.solution[0], vec![Cell::Gate(Gate::X)]);
        let circuit = Circuit::from_columns(level.qubits, level.solution.clone());
        assert_eq!(circuit.column(0).len(), 2);
    }

    #[test]
    fn is_solved_by_accepts_reference_and_equivalent_circuits() {
        let set = LevelSet::from_ron_str(TWO_LEVELS).unwrap();
        let flip = &set.levels[0];
        let solved = Circuit::from_columns(1, vec![vec![Cell::Gate(Gate::X)]]);
        assert!(flip.is_solved_by(&solved));
        // Global phase does not matter: Y|0> = i|1>.
        let phase = Circuit::from_columns(1, vec![vec![Cell::Gate(Gate::Y)]]);
        assert!(flip.is_solved_by(&phase));
        assert!(!flip.is_solved_by(&flip.empty_circuit()));
        // Wrong qubit count never solves.
        assert!(!flip.is_solved_by(&Circuit::new(2, 1)));
    }

    #[test]
    fn empty_circuit_has_level_dimensions() {
        let set = LevelSet::from_ron_str(TWO_LEVELS).unwrap();
        let c = set.levels[1].empty_circuit();
        assert_eq!((c.n_qubits(), c.n_columns(), c.gate_count()), (2, 3, 0));
    }

    #[test]
    fn validation_errors_name_the_level() {
        let err = |body: &str| level_from(body).unwrap_err();

        let e = err("prep: [], solution: [[Gate(Z)]]");
        assert!(
            e.contains("level 't'") && e.contains("not in the palette"),
            "{e}"
        );

        let e = err("prep: [], solution: [[Gate(H)], [Gate(H)], [Gate(H)], [Gate(H)]]");
        assert!(e.contains("needs 4 columns"), "{e}");

        let e = err("prep: [], solution: [[Gate(H), Gate(H), Gate(H)]]");
        assert!(e.contains("solution column 0 has 3 cells"), "{e}");

        let e = err("prep: [[Control]], solution: [[Gate(H)]]");
        assert!(e.contains("prep column 0 is invalid"), "{e}");

        let e = err("prep: [], solution: [[Swap]]");
        assert!(e.contains("solution column 0 is invalid"), "{e}");

        let e = err("prep: [[Gate(H)], [Swap, Empty]], solution: []");
        assert!(e.contains("prep column 1 is invalid"), "{e}");

        let e = LevelSet::from_ron_str(
            r#"(levels: [(id: "p", title: "t", concept: "c", lesson: "l", goal: "g", hint: "h",
                qubits: 1, columns: 1, palette: [], solution: [])])"#,
        )
        .unwrap_err();
        assert!(e.contains("palette is empty"), "{e}");

        let e = LevelSet::from_ron_str(
            r#"(levels: [(id: "m", title: "t", concept: "c", lesson: "l", goal: "g", hint: "h",
                qubits: 1, columns: 1, solution: [])])"#,
        )
        .unwrap_err();
        assert!(e.contains("could not parse"), "{e}");
    }

    #[test]
    fn rejects_bad_qubit_counts_duplicates_and_garbage() {
        let bad = |qubits: &str| {
            LevelSet::from_ron_str(&format!(
                r#"(levels: [(id: "q", title: "t", concept: "c", lesson: "l", goal: "g", hint: "h",
                    qubits: {qubits}, columns: 1, palette: [Gate(H)], solution: [])])"#
            ))
        };
        assert!(bad("0").unwrap_err().contains("between 1 and 4"));
        assert!(bad("5").unwrap_err().contains("between 1 and 4"));
        assert!(bad("1").is_ok());

        let dup = format!(
            "(levels: [{0}, {0}])",
            r#"(id: "d", title: "t", concept: "c", lesson: "l", goal: "g", hint: "h", qubits: 1, columns: 1, palette: [Gate(H)], solution: [])"#
        );
        assert!(
            LevelSet::from_ron_str(&dup)
                .unwrap_err()
                .contains("duplicate")
        );

        assert!(LevelSet::from_ron_str("not ron at all (").is_err());
    }

    #[test]
    fn shipped_levels_are_solvable_and_consistent() {
        let set = LevelSet::from_ron_str(include_str!("../../assets/levels/levels.ron"))
            .expect("assets/levels/levels.ron must parse");
        assert_eq!(set.levels.len(), 20);
        for level in &set.levels {
            // The reference solution, padded to the level's number of columns.
            let mut columns = level.solution.clone();
            columns.resize(level.columns, Vec::new());
            let circuit = Circuit::from_columns(level.qubits, columns);
            assert!(
                level.is_solved_by(&circuit),
                "level '{}': reference solution does not solve the level",
                level.id
            );
            assert!(
                !level.is_solved_by(&level.empty_circuit()),
                "level '{}': the empty circuit already solves the level",
                level.id
            );
            let gates = level
                .solution
                .iter()
                .flatten()
                .filter(|cell| **cell != Cell::Empty)
                .count();
            assert_eq!(
                level.par,
                Some(gates),
                "level '{}': par should equal the number of non-Empty cells in the solution",
                level.id
            );
        }
    }
}
