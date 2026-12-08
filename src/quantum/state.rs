use super::circuit::{Cell, Circuit, ColumnStatus, validate_column};
use super::complex::Complex;
use super::gate::Gate;
use rand::Rng;

/// Divisor turning 53 random bits into a float in `[0, 1)`.
const TWO_POW_53: f64 = 9_007_199_254_740_992.0;

/// Draws a uniform `f64` in `[0, 1)` from any `rand::Rng`.
fn uniform(rng: &mut impl Rng) -> f64 {
    (rng.next_u64() >> 11) as f64 / TWO_POW_53
}

/// Picks a basis index from a cumulative probability table using a uniform draw `u`.
/// Indices with zero probability are never returned.
fn pick_index(cumulative: &[f64], probabilities: &[f64], u: f64) -> usize {
    let idx = cumulative.partition_point(|&c| c <= u);
    if idx < cumulative.len() {
        idx
    } else {
        // Floating point rounding left the total a hair under 1 and `u` fell past it.
        probabilities.iter().rposition(|&p| p > 0.0).unwrap_or(0)
    }
}

/// The state of an `n`-qubit register as `2^n` complex amplitudes.
///
/// Bit order: qubit 0 is the top wire and the most significant bit of a basis index
/// (see the module docs). `amps[i]` is the amplitude of the basis state labelled by
/// [`basis_label(i, n)`](basis_label).
#[derive(Clone, Debug, PartialEq)]
pub struct StateVector {
    n_qubits: usize,
    amps: Vec<Complex>,
}

/// The ket label of a basis index, with qubit 0 first. `basis_label(0b10, 2) == "10"`.
pub fn basis_label(index: usize, n_qubits: usize) -> String {
    (0..n_qubits)
        .map(|q| {
            if (index >> (n_qubits - 1 - q)) & 1 == 1 {
                '1'
            } else {
                '0'
            }
        })
        .collect()
}

impl StateVector {
    /// The state `|00...0>` on `n_qubits` qubits.
    pub fn zero(n_qubits: usize) -> Self {
        let mut amps = vec![Complex::ZERO; 1 << n_qubits];
        amps[0] = Complex::ONE;
        StateVector { n_qubits, amps }
    }

    pub fn n_qubits(&self) -> usize {
        self.n_qubits
    }

    pub fn amplitudes(&self) -> &[Complex] {
        &self.amps
    }

    /// The bit mask of a qubit within a basis index.
    fn mask(&self, qubit: usize) -> usize {
        assert!(
            qubit < self.n_qubits,
            "qubit {qubit} out of range for {} qubits",
            self.n_qubits
        );
        1 << (self.n_qubits - 1 - qubit)
    }

    /// The combined bit mask of a set of control qubits.
    fn control_mask(&self, controls: &[usize], excluded: &[usize]) -> usize {
        controls.iter().fold(0, |acc, &c| {
            assert!(
                !excluded.contains(&c),
                "qubit {c} cannot be both a control and a target"
            );
            acc | self.mask(c)
        })
    }

    /// Applies a single-qubit `gate` to `target`, conditioned on every qubit in `controls` being `|1>`.
    ///
    /// # Panics
    /// Panics if a qubit index is out of range or a control is also the target.
    pub fn apply_gate(&mut self, gate: Gate, target: usize, controls: &[usize]) {
        let tmask = self.mask(target);
        let cmask = self.control_mask(controls, &[target]);
        let m = gate.matrix();
        for i in 0..self.amps.len() {
            if i & tmask != 0 || i & cmask != cmask {
                continue;
            }
            let j = i | tmask;
            let (a, b) = (self.amps[i], self.amps[j]);
            self.amps[i] = m[0][0] * a + m[0][1] * b;
            self.amps[j] = m[1][0] * a + m[1][1] * b;
        }
    }

    /// Swaps qubits `a` and `b`, conditioned on every qubit in `controls` being `|1>`.
    ///
    /// Swapping a qubit with itself does nothing.
    ///
    /// # Panics
    /// Panics if a qubit index is out of range or a control is one of the swapped qubits.
    pub fn apply_swap(&mut self, a: usize, b: usize, controls: &[usize]) {
        let amask = self.mask(a);
        let bmask = self.mask(b);
        if a == b {
            return;
        }
        let cmask = self.control_mask(controls, &[a, b]);
        for i in 0..self.amps.len() {
            // Visit each pair once: take the index with a=1, b=0 and swap it with a=0, b=1.
            if i & amask == 0 || i & bmask != 0 || i & cmask != cmask {
                continue;
            }
            let j = i ^ amask ^ bmask;
            self.amps.swap(i, j);
        }
    }

    /// Applies one column of the circuit editor.
    ///
    /// Every `Control` in the column conditions all of its gates and its swap. An invalid
    /// column (see [`ColumnStatus::Invalid`]) and an empty column are both no-ops.
    pub fn apply_column(&mut self, column: &[Cell]) {
        if !matches!(validate_column(column, self.n_qubits), ColumnStatus::Ok) {
            return;
        }
        let controls: Vec<usize> = positions(column, |c| *c == Cell::Control);
        let swaps: Vec<usize> = positions(column, |c| *c == Cell::Swap);
        for (qubit, cell) in column.iter().enumerate() {
            if let Cell::Gate(gate) = cell {
                self.apply_gate(*gate, qubit, &controls);
            }
        }
        if let [a, b] = swaps[..] {
            self.apply_swap(a, b, &controls);
        }
    }

    /// Runs the whole circuit from `|0...0>`.
    pub fn run(circuit: &Circuit) -> Self {
        StateVector::run_from(&StateVector::zero(circuit.n_qubits()), circuit)
    }

    /// Runs the whole circuit starting from `start`.
    ///
    /// # Panics
    /// Panics if `start` and `circuit` have different numbers of qubits.
    pub fn run_from(start: &StateVector, circuit: &Circuit) -> Self {
        StateVector::run_steps(start, circuit, circuit.n_columns())
    }

    /// Runs only the first `n_columns` columns of the circuit, starting from `start`.
    ///
    /// # Panics
    /// Panics if `start` and `circuit` have different numbers of qubits.
    pub fn run_steps(start: &StateVector, circuit: &Circuit, n_columns: usize) -> Self {
        assert_eq!(
            start.n_qubits,
            circuit.n_qubits(),
            "state has {} qubits but circuit has {}",
            start.n_qubits,
            circuit.n_qubits()
        );
        let mut state = start.clone();
        for col in 0..n_columns.min(circuit.n_columns()) {
            state.apply_column(circuit.column(col));
        }
        state
    }

    /// The probability of each basis index, `|amp|^2`.
    pub fn probabilities(&self) -> Vec<f64> {
        self.amps.iter().map(|a| a.norm_sqr()).collect()
    }

    /// The probability that measuring `qubit` gives `1`.
    pub fn prob_one(&self, qubit: usize) -> f64 {
        let mask = self.mask(qubit);
        self.amps
            .iter()
            .enumerate()
            .filter(|(i, _)| i & mask != 0)
            .map(|(_, a)| a.norm_sqr())
            .sum()
    }

    /// The reduced single-qubit density matrix of `qubit` as `[rho00, rho01, rho11]`.
    fn reduced_density(&self, qubit: usize) -> (f64, Complex, f64) {
        let mask = self.mask(qubit);
        let (mut p0, mut p1, mut coherence) = (0.0, 0.0, Complex::ZERO);
        for (i, a0) in self.amps.iter().enumerate() {
            if i & mask != 0 {
                continue;
            }
            // Pair the amplitude with the qubit at 0 and at 1, all other qubits fixed.
            let a1 = self.amps[i | mask];
            p0 += a0.norm_sqr();
            p1 += a1.norm_sqr();
            coherence = coherence + *a0 * a1.conj();
        }
        (p0, coherence, p1)
    }

    /// The Bloch vector `(x, y, z)` of the reduced state of `qubit`.
    ///
    /// `|0>` is `(0,0,1)`, `|1>` is `(0,0,-1)`, `|+>` is `(1,0,0)` and `|+i>` is `(0,1,0)`.
    /// The length is 1 for a pure single-qubit state and less than 1 when the qubit is
    /// entangled with the rest of the register.
    pub fn bloch_vector(&self, qubit: usize) -> [f64; 3] {
        let (p0, coherence, p1) = self.reduced_density(qubit);
        [2.0 * coherence.re, -2.0 * coherence.im, p0 - p1]
    }

    /// The purity `Tr(rho^2)` of the reduced state of `qubit`: `1.0` if pure, `0.5` if maximally mixed.
    pub fn purity(&self, qubit: usize) -> f64 {
        let (p0, coherence, p1) = self.reduced_density(qubit);
        p0 * p0 + p1 * p1 + 2.0 * coherence.norm_sqr()
    }

    /// The fidelity `|<self|other>|^2`. Insensitive to global phase.
    ///
    /// # Panics
    /// Panics if the two states have different numbers of qubits.
    pub fn fidelity(&self, other: &StateVector) -> f64 {
        assert_eq!(
            self.n_qubits, other.n_qubits,
            "fidelity needs states of equal size"
        );
        let overlap = self
            .amps
            .iter()
            .zip(&other.amps)
            .fold(Complex::ZERO, |acc, (a, b)| acc + a.conj() * *b);
        overlap.norm_sqr()
    }

    /// Measures every qubit. Returns the sampled basis index and collapses the state onto it.
    pub fn measure_all(&mut self, rng: &mut impl Rng) -> usize {
        let probabilities = self.probabilities();
        let cumulative = cumulative_sums(&probabilities);
        let index = pick_index(&cumulative, &probabilities, uniform(rng));
        self.collapse_to(index);
        index
    }

    /// Measures one qubit in the computational basis. Returns the outcome and collapses
    /// and renormalises the state.
    pub fn measure_qubit(&mut self, qubit: usize, rng: &mut impl Rng) -> bool {
        let mask = self.mask(qubit);
        let p_one = self.prob_one(qubit);
        let outcome = uniform(rng) < p_one;
        let p_outcome = if outcome { p_one } else { 1.0 - p_one };
        let scale = if p_outcome > 0.0 {
            1.0 / p_outcome.sqrt()
        } else {
            0.0
        };
        for (i, a) in self.amps.iter_mut().enumerate() {
            if (i & mask != 0) == outcome {
                *a = *a * scale;
            } else {
                *a = Complex::ZERO;
            }
        }
        outcome
    }

    /// Draws `shots` samples of all qubits without collapsing the state.
    /// Returns a histogram: `counts[i]` is how many shots gave basis index `i`.
    pub fn sample(&self, shots: usize, rng: &mut impl Rng) -> Vec<usize> {
        let probabilities = self.probabilities();
        let cumulative = cumulative_sums(&probabilities);
        let mut counts = vec![0; self.amps.len()];
        for _ in 0..shots {
            let index = pick_index(&cumulative, &probabilities, uniform(rng));
            counts[index] += 1;
        }
        counts
    }

    /// Sets the state to the basis state `index`.
    fn collapse_to(&mut self, index: usize) {
        for (i, a) in self.amps.iter_mut().enumerate() {
            *a = if i == index {
                Complex::ONE
            } else {
                Complex::ZERO
            };
        }
    }
}

fn positions(column: &[Cell], pred: impl Fn(&Cell) -> bool) -> Vec<usize> {
    column
        .iter()
        .enumerate()
        .filter(|(_, c)| pred(c))
        .map(|(i, _)| i)
        .collect()
}

fn cumulative_sums(values: &[f64]) -> Vec<f64> {
    values
        .iter()
        .scan(0.0, |acc, &v| {
            *acc += v;
            Some(*acc)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quantum::testutil::{assert_c_close, c_close, close};
    use rand::SeedableRng;
    use rand::rngs::StdRng;
    use std::f64::consts::FRAC_1_SQRT_2;

    fn rng() -> StdRng {
        StdRng::seed_from_u64(0xC0FFEE)
    }

    fn assert_bloch(state: &StateVector, qubit: usize, expected: [f64; 3]) {
        let b = state.bloch_vector(qubit);
        for k in 0..3 {
            assert!(close(b[k], expected[k]), "bloch {b:?} vs {expected:?}");
        }
    }

    /// `|+>` on one qubit.
    fn plus() -> StateVector {
        StateVector::run(&Circuit::from_columns(1, vec![vec![Cell::Gate(Gate::H)]]))
    }

    fn circuit(n: usize, cols: Vec<Vec<Cell>>) -> Circuit {
        Circuit::from_columns(n, cols)
    }

    #[test]
    fn basis_labels_put_qubit_zero_first() {
        assert_eq!(basis_label(0b10, 2), "10");
        assert_eq!(basis_label(0b01, 2), "01");
        assert_eq!(basis_label(5, 3), "101");
        assert_eq!(basis_label(0, 1), "0");
    }

    #[test]
    fn zero_state_and_accessors() {
        let s = StateVector::zero(3);
        assert_eq!(s.n_qubits(), 3);
        assert_eq!(s.amplitudes().len(), 8);
        assert_c_close(s.amplitudes()[0], Complex::ONE);
        assert!(s.amplitudes()[1..].iter().all(|a| *a == Complex::ZERO));
    }

    #[test]
    fn x_flips_and_bit_order_is_top_wire_most_significant() {
        let mut s = StateVector::zero(2);
        s.apply_gate(Gate::X, 0, &[]);
        assert_c_close(s.amplitudes()[0b10], Complex::ONE);
        let mut s = StateVector::zero(2);
        s.apply_gate(Gate::X, 1, &[]);
        assert_c_close(s.amplitudes()[0b01], Complex::ONE);
    }

    #[test]
    fn hadamard_makes_plus() {
        let s = plus();
        assert_c_close(s.amplitudes()[0], Complex::new(FRAC_1_SQRT_2, 0.0));
        assert_c_close(s.amplitudes()[1], Complex::new(FRAC_1_SQRT_2, 0.0));
        assert_bloch(&s, 0, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn hh_is_identity() {
        let c = circuit(
            1,
            vec![vec![Cell::Gate(Gate::H)], vec![Cell::Gate(Gate::H)]],
        );
        let s = StateVector::run(&c);
        assert_c_close(s.amplitudes()[0], Complex::ONE);
        assert_c_close(s.amplitudes()[1], Complex::ZERO);
    }

    #[test]
    fn y_action_on_zero_is_i_one() {
        let mut s = StateVector::zero(1);
        s.apply_gate(Gate::Y, 0, &[]);
        assert_c_close(s.amplitudes()[1], Complex::I);
        assert_c_close(s.amplitudes()[0], Complex::ZERO);
    }

    #[test]
    fn z_s_t_phases() {
        // Z on |1> gives -1.
        let mut s = StateVector::zero(1);
        s.apply_gate(Gate::X, 0, &[]);
        s.apply_gate(Gate::Z, 0, &[]);
        assert_c_close(s.amplitudes()[1], Complex::new(-1.0, 0.0));
        // S on |+> gives |+i>.
        let mut s = plus();
        s.apply_gate(Gate::S, 0, &[]);
        assert_bloch(&s, 0, [0.0, 1.0, 0.0]);
        // T on |1> gives e^{i pi/4}.
        let mut s = StateVector::zero(1);
        s.apply_gate(Gate::X, 0, &[]);
        s.apply_gate(Gate::T, 0, &[]);
        assert_c_close(
            s.amplitudes()[1],
            Complex::from_polar(1.0, std::f64::consts::FRAC_PI_4),
        );
    }

    #[test]
    fn cnot_truth_table() {
        // Control = qubit 0 (top), target = qubit 1.
        for (input, output) in [(0b00, 0b00), (0b01, 0b01), (0b10, 0b11), (0b11, 0b10)] {
            let mut s = StateVector::zero(2);
            // Prepare the basis state |input>.
            for q in 0..2 {
                if (input >> (1 - q)) & 1 == 1 {
                    s.apply_gate(Gate::X, q, &[]);
                }
            }
            s.apply_gate(Gate::X, 1, &[0]);
            assert_c_close(s.amplitudes()[output], Complex::ONE);
        }
    }

    #[test]
    fn bell_state() {
        let c = circuit(
            2,
            vec![
                vec![Cell::Gate(Gate::H), Cell::Empty],
                vec![Cell::Control, Cell::Gate(Gate::X)],
            ],
        );
        let s = StateVector::run(&c);
        let p = s.probabilities();
        assert!(close(p[0b00], 0.5) && close(p[0b11], 0.5));
        assert!(close(p[0b01], 0.0) && close(p[0b10], 0.0));
        assert_c_close(s.amplitudes()[0b00], Complex::new(FRAC_1_SQRT_2, 0.0));
        assert_c_close(s.amplitudes()[0b11], Complex::new(FRAC_1_SQRT_2, 0.0));
        for q in 0..2 {
            let b = s.bloch_vector(q);
            assert!(
                close(b[0], 0.0) && close(b[1], 0.0) && close(b[2], 0.0),
                "{b:?}"
            );
            assert!(close(s.purity(q), 0.5));
        }
        assert!(close(s.prob_one(0), 0.5));
    }

    #[test]
    fn ghz_state_on_three_qubits() {
        let c = circuit(
            3,
            vec![
                vec![Cell::Gate(Gate::H), Cell::Empty, Cell::Empty],
                vec![Cell::Control, Cell::Gate(Gate::X), Cell::Empty],
                vec![Cell::Control, Cell::Empty, Cell::Gate(Gate::X)],
            ],
        );
        let s = StateVector::run(&c);
        assert!(close(s.probabilities()[0b000], 0.5));
        assert!(close(s.probabilities()[0b111], 0.5));
        assert!(close(
            s.probabilities().iter().filter(|p| **p > 1e-12).count() as f64,
            2.0
        ));
        for q in 0..3 {
            assert!(close(s.purity(q), 0.5));
        }
    }

    #[test]
    fn swap_exchanges_qubits() {
        let mut s = StateVector::zero(3);
        s.apply_gate(Gate::X, 0, &[]); // |100>
        s.apply_swap(0, 2, &[]);
        assert_c_close(s.amplitudes()[0b001], Complex::ONE);
        s.apply_swap(1, 1, &[]); // no-op
        assert_c_close(s.amplitudes()[0b001], Complex::ONE);
    }

    #[test]
    fn controlled_swap_only_acts_when_control_is_one() {
        // Control q0, swap q1 and q2.
        let mut s = StateVector::zero(3);
        s.apply_gate(Gate::X, 1, &[]); // |010>, control is 0: no swap
        s.apply_swap(1, 2, &[0]);
        assert_c_close(s.amplitudes()[0b010], Complex::ONE);
        s.apply_gate(Gate::X, 0, &[]); // |110>, control is 1: swap
        s.apply_swap(1, 2, &[0]);
        assert_c_close(s.amplitudes()[0b101], Complex::ONE);
    }

    #[test]
    fn cz_is_symmetric() {
        let prep = |s: &mut StateVector| {
            s.apply_gate(Gate::H, 0, &[]);
            s.apply_gate(Gate::H, 1, &[]);
        };
        let mut a = StateVector::zero(2);
        prep(&mut a);
        a.apply_gate(Gate::Z, 1, &[0]);
        let mut b = StateVector::zero(2);
        prep(&mut b);
        b.apply_gate(Gate::Z, 0, &[1]);
        for (x, y) in a.amplitudes().iter().zip(b.amplitudes()) {
            assert!(c_close(*x, *y));
        }
        // |11> picks up a sign.
        assert!(c_close(a.amplitudes()[0b11], Complex::new(-0.5, 0.0)));
    }

    #[test]
    fn multi_controlled_gate_needs_all_controls() {
        let mut s = StateVector::zero(3);
        s.apply_gate(Gate::X, 0, &[]);
        s.apply_gate(Gate::X, 1, &[]); // |110>
        s.apply_gate(Gate::X, 2, &[0, 1]); // both controls are 1
        assert_c_close(s.amplitudes()[0b111], Complex::ONE);
        let mut s = StateVector::zero(3);
        s.apply_gate(Gate::X, 0, &[]); // |100>, only one control set
        s.apply_gate(Gate::X, 2, &[0, 1]);
        assert_c_close(s.amplitudes()[0b100], Complex::ONE);
    }

    #[test]
    fn bloch_vectors_of_basic_states() {
        assert_bloch(&StateVector::zero(1), 0, [0.0, 0.0, 1.0]);
        let mut one = StateVector::zero(1);
        one.apply_gate(Gate::X, 0, &[]);
        assert_bloch(&one, 0, [0.0, 0.0, -1.0]);
        assert_bloch(&plus(), 0, [1.0, 0.0, 0.0]);
        let mut minus = StateVector::zero(1);
        minus.apply_gate(Gate::X, 0, &[]);
        minus.apply_gate(Gate::H, 0, &[]);
        assert_bloch(&minus, 0, [-1.0, 0.0, 0.0]);
        let mut plus_i = plus();
        plus_i.apply_gate(Gate::S, 0, &[]);
        assert_bloch(&plus_i, 0, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn purity_of_pure_and_product_states() {
        let s = StateVector::run(&circuit(
            2,
            vec![vec![Cell::Gate(Gate::H), Cell::Gate(Gate::H)]],
        ));
        assert!(close(s.purity(0), 1.0));
        assert!(close(s.purity(1), 1.0));
    }

    #[test]
    fn fidelity_ignores_global_phase() {
        let a = plus();
        let mut b = plus();
        let phase = Complex::from_polar(1.0, 0.7);
        for amp in b.amps.iter_mut() {
            *amp = *amp * phase;
        }
        assert!(close(a.fidelity(&b), 1.0));
        let zero = StateVector::zero(1);
        assert!(close(a.fidelity(&zero), 0.5));
    }

    #[test]
    fn invalid_and_empty_columns_are_noops() {
        let start = plus();
        for column in [
            vec![Cell::Control, Cell::Empty], // control with nothing to control
            vec![Cell::Swap, Cell::Empty],    // lone swap
            vec![Cell::Swap, Cell::Swap, Cell::Swap], // three swaps
            vec![Cell::Empty, Cell::Empty],   // empty
        ] {
            let mut s = start.clone();
            s.apply_column(&column);
            assert_eq!(s, start, "column {column:?} should be a no-op");
        }
    }

    #[test]
    fn column_with_controlled_swap_and_gate() {
        // Control q0, swap q1/q2, H on q0 is impossible in one column (q0 is the control),
        // so test controlled swap through apply_column with the control set.
        let mut s = StateVector::zero(3);
        s.apply_gate(Gate::X, 0, &[]);
        s.apply_gate(Gate::X, 1, &[]); // |110>
        s.apply_column(&[Cell::Control, Cell::Swap, Cell::Swap]);
        assert_c_close(s.amplitudes()[0b101], Complex::ONE);
    }

    #[test]
    fn run_steps_stops_early_and_run_from_matches_run() {
        let c = circuit(
            2,
            vec![
                vec![Cell::Gate(Gate::H), Cell::Empty],
                vec![Cell::Control, Cell::Gate(Gate::X)],
            ],
        );
        let zero = StateVector::zero(2);
        assert_eq!(StateVector::run(&c), StateVector::run_from(&zero, &c));
        let half = StateVector::run_steps(&zero, &c, 1);
        assert_eq!(
            half,
            StateVector::run_from(&zero, &circuit(2, vec![c.column(0).to_vec()]))
        );
        assert_eq!(StateVector::run_steps(&zero, &c, 99), StateVector::run(&c));
    }

    #[test]
    fn measure_qubit_collapses_and_renormalises() {
        let mut r = rng();
        for _ in 0..20 {
            let mut s = plus();
            let outcome = s.measure_qubit(0, &mut r);
            let expected = if outcome { 0b1 } else { 0b0 };
            assert!(close(s.probabilities()[expected], 1.0));
            assert!(close(s.probabilities().iter().sum::<f64>(), 1.0));
        }
    }

    #[test]
    fn measuring_one_bell_qubit_correlates_the_other() {
        let c = circuit(
            2,
            vec![
                vec![Cell::Gate(Gate::H), Cell::Empty],
                vec![Cell::Control, Cell::Gate(Gate::X)],
            ],
        );
        let mut r = rng();
        for _ in 0..20 {
            let mut s = StateVector::run(&c);
            let a = s.measure_qubit(0, &mut r);
            let b = s.measure_qubit(1, &mut r);
            assert_eq!(a, b);
        }
    }

    #[test]
    fn measure_all_returns_index_and_collapses() {
        let mut r = rng();
        let mut s = StateVector::run(&circuit(2, vec![vec![Cell::Gate(Gate::X), Cell::Empty]]));
        let index = s.measure_all(&mut r);
        assert_eq!(index, 0b10);
        assert_c_close(s.amplitudes()[0b10], Complex::ONE);
    }

    #[test]
    fn sampling_statistics_are_plausible() {
        let s = plus();
        let shots = 20_000;
        let counts = s.sample(shots, &mut rng());
        assert_eq!(counts.iter().sum::<usize>(), shots);
        let frac = counts[1] as f64 / shots as f64;
        assert!((frac - 0.5).abs() < 0.02, "fraction {frac}");
        // Sampling does not collapse the state.
        assert_c_close(s.amplitudes()[0], Complex::new(FRAC_1_SQRT_2, 0.0));
    }

    #[test]
    fn measurement_statistics_follow_probabilities() {
        let mut r = rng();
        let mut ones = 0;
        let trials = 10_000;
        for _ in 0..trials {
            // H T H on |0> gives a non-trivial P(1); compare sampling against the exact value.
            let mut s = StateVector::zero(1);
            s.apply_gate(Gate::H, 0, &[]);
            s.apply_gate(Gate::T, 0, &[]);
            s.apply_gate(Gate::H, 0, &[]);
            if s.measure_qubit(0, &mut r) {
                ones += 1;
            }
        }
        let expected = s_prob_one();
        let frac = ones as f64 / trials as f64;
        assert!(
            (frac - expected).abs() < 0.02,
            "got {frac}, expected {expected}"
        );
    }

    /// Exact probability of 1 after H, T, H on |0>.
    fn s_prob_one() -> f64 {
        let s = StateVector::run(&circuit(
            1,
            vec![
                vec![Cell::Gate(Gate::H)],
                vec![Cell::Gate(Gate::T)],
                vec![Cell::Gate(Gate::H)],
            ],
        ));
        s.prob_one(0)
    }

    #[test]
    fn rng_draws_are_in_unit_interval() {
        let mut r = rng();
        for _ in 0..1000 {
            let u = uniform(&mut r);
            assert!((0.0..1.0).contains(&u));
        }
    }

    #[test]
    fn controlled_gate_with_control_below_target() {
        // Control on qubit 1 (bottom), X on qubit 0 (top). Only |01> and |11> have qubit 1 set.
        let mut s = StateVector::zero(2);
        s.apply_gate(Gate::X, 1, &[]);
        s.apply_gate(Gate::X, 0, &[1]);
        assert_c_close(s.amplitudes()[0b11], Complex::ONE);
        // With the control at |0> nothing happens.
        let mut t = StateVector::zero(2);
        t.apply_gate(Gate::X, 0, &[1]);
        assert_c_close(t.amplitudes()[0b00], Complex::ONE);
    }

    #[test]
    fn non_adjacent_control_in_three_qubits() {
        // Qubit 0 controls qubit 2, with qubit 1 untouched in between.
        let mut s = StateVector::zero(3);
        s.apply_gate(Gate::X, 0, &[]);
        s.apply_gate(Gate::X, 2, &[0]);
        assert_c_close(s.amplitudes()[0b101], Complex::ONE);
        let mut t = StateVector::zero(3);
        t.apply_gate(Gate::X, 2, &[0]);
        assert_c_close(t.amplitudes()[0b000], Complex::ONE);
    }

    #[test]
    fn non_adjacent_swap_moves_qubit_zero_to_qubit_two() {
        // |100> with a swap of qubits 0 and 2 gives |001>.
        let mut s = StateVector::zero(3);
        s.apply_gate(Gate::X, 0, &[]);
        s.apply_swap(0, 2, &[]);
        assert_c_close(s.amplitudes()[0b001], Complex::ONE);
    }

    #[test]
    fn bloch_and_purity_of_an_asymmetric_product_state() {
        // Qubit 0 = |1>, qubit 1 = |+i> = (|0> + i|1>)/sqrt(2). Qubit 1 is pure.
        let mut s = StateVector::zero(2);
        s.apply_gate(Gate::X, 0, &[]);
        s.apply_gate(Gate::H, 1, &[]);
        s.apply_gate(Gate::S, 1, &[]);
        let b = s.bloch_vector(1);
        assert!(
            close(b[0], 0.0) && close(b[1], 1.0) && close(b[2], 0.0),
            "{b:?}"
        );
        assert!(close(s.purity(1), 1.0));
        // Qubit 0 is |1>: Bloch (0, 0, -1), also pure.
        let a = s.bloch_vector(0);
        assert!(close(a[2], -1.0) && close(a[0], 0.0) && close(a[1], 0.0));
        assert!(close(s.purity(0), 1.0));
    }

    #[test]
    fn measuring_one_qubit_of_ghz_collapses_the_others() {
        let ghz = StateVector::run(&circuit(
            3,
            vec![
                vec![Cell::Gate(Gate::H)],
                vec![Cell::Control, Cell::Gate(Gate::X)],
                vec![Cell::Empty, Cell::Control, Cell::Gate(Gate::X)],
            ],
        ));
        for seed in 0..20u64 {
            let mut s = ghz.clone();
            let mut r = StdRng::seed_from_u64(seed);
            let outcome = s.measure_qubit(1, &mut r);
            let expected = if outcome { 0b111 } else { 0b000 };
            let probs = s.probabilities();
            assert!(close(probs[expected], 1.0), "seed {seed}: {probs:?}");
            assert!(close(s.prob_one(0), if outcome { 1.0 } else { 0.0 }));
            assert!(close(s.prob_one(2), if outcome { 1.0 } else { 0.0 }));
        }
    }
}
