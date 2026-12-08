use super::complex::Complex;
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4};

/// The single-qubit gates the player can place on a wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Gate {
    H,
    X,
    Y,
    Z,
    S,
    T,
}

impl Gate {
    /// Every gate, in palette order.
    pub const ALL: [Gate; 6] = [Gate::H, Gate::X, Gate::Y, Gate::Z, Gate::S, Gate::T];

    /// The 2x2 unitary matrix, indexed as `m[row][col]` in the computational basis.
    pub fn matrix(self) -> [[Complex; 2]; 2] {
        let s = Complex::new(FRAC_1_SQRT_2, 0.0);
        let zero = Complex::ZERO;
        let one = Complex::ONE;
        match self {
            Gate::H => [[s, s], [s, -s]],
            Gate::X => [[zero, one], [one, zero]],
            Gate::Y => [[zero, -Complex::I], [Complex::I, zero]],
            Gate::Z => [[one, zero], [zero, -one]],
            Gate::S => [[one, zero], [zero, Complex::I]],
            Gate::T => [[one, zero], [zero, Complex::from_polar(1.0, FRAC_PI_4)]],
        }
    }

    /// Short symbol drawn on the gate in the circuit editor.
    pub fn label(self) -> &'static str {
        match self {
            Gate::H => "H",
            Gate::X => "X",
            Gate::Y => "Y",
            Gate::Z => "Z",
            Gate::S => "S",
            Gate::T => "T",
        }
    }

    /// Full human-readable name.
    pub fn name(self) -> &'static str {
        match self {
            Gate::H => "Hadamard",
            Gate::X => "Pauli-X (NOT)",
            Gate::Y => "Pauli-Y",
            Gate::Z => "Pauli-Z (phase flip)",
            Gate::S => "S (quarter turn)",
            Gate::T => "T (eighth turn)",
        }
    }

    /// One friendly sentence describing what the gate does.
    pub fn description(self) -> &'static str {
        match self {
            Gate::H => "Turns a definite 0 or 1 into an even mix of both: a superposition.",
            Gate::X => "Flips 0 and 1, like a classical NOT.",
            Gate::Y => "Flips 0 and 1 and also turns the phase by a quarter turn.",
            Gate::Z => "Leaves 0 alone and flips the sign of 1: a pure phase flip.",
            Gate::S => "Adds a quarter turn of phase to the 1 branch.",
            Gate::T => "Adds an eighth turn of phase to the 1 branch.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quantum::testutil::{assert_c_close, c_close};

    fn mat_mul(a: [[Complex; 2]; 2], b: [[Complex; 2]; 2]) -> [[Complex; 2]; 2] {
        let mut out = [[Complex::ZERO; 2]; 2];
        for (r, row) in out.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = a[r][0] * b[0][c] + a[r][1] * b[1][c];
            }
        }
        out
    }

    fn dagger(m: [[Complex; 2]; 2]) -> [[Complex; 2]; 2] {
        [
            [m[0][0].conj(), m[1][0].conj()],
            [m[0][1].conj(), m[1][1].conj()],
        ]
    }

    fn identity() -> [[Complex; 2]; 2] {
        [[Complex::ONE, Complex::ZERO], [Complex::ZERO, Complex::ONE]]
    }

    fn assert_mat_close(a: [[Complex; 2]; 2], b: [[Complex; 2]; 2]) {
        for r in 0..2 {
            for c in 0..2 {
                assert!(
                    c_close(a[r][c], b[r][c]),
                    "entry ({r},{c}): {:?} vs {:?}",
                    a[r][c],
                    b[r][c]
                );
            }
        }
    }

    #[test]
    fn every_gate_is_unitary() {
        for g in Gate::ALL {
            let m = g.matrix();
            assert_mat_close(mat_mul(dagger(m), m), identity());
            assert_mat_close(mat_mul(m, dagger(m)), identity());
        }
    }

    #[test]
    fn matrices_have_expected_entries() {
        let s = FRAC_1_SQRT_2;
        assert_mat_close(
            Gate::H.matrix(),
            [
                [Complex::new(s, 0.0), Complex::new(s, 0.0)],
                [Complex::new(s, 0.0), Complex::new(-s, 0.0)],
            ],
        );
        assert_mat_close(
            Gate::Y.matrix(),
            [[Complex::ZERO, -Complex::I], [Complex::I, Complex::ZERO]],
        );
        assert_c_close(Gate::S.matrix()[1][1], Complex::I);
        assert_c_close(Gate::T.matrix()[1][1], Complex::new(s, s));
    }

    #[test]
    fn hadamard_squared_is_identity() {
        let h = Gate::H.matrix();
        assert_mat_close(mat_mul(h, h), identity());
    }

    #[test]
    fn s_squared_is_z_and_t_squared_is_s() {
        assert_mat_close(
            mat_mul(Gate::S.matrix(), Gate::S.matrix()),
            Gate::Z.matrix(),
        );
        assert_mat_close(
            mat_mul(Gate::T.matrix(), Gate::T.matrix()),
            Gate::S.matrix(),
        );
    }

    #[test]
    fn x_squared_is_identity_and_xyz_relations() {
        let x = Gate::X.matrix();
        assert_mat_close(mat_mul(x, x), identity());
        // Y = iXZ
        let xz = mat_mul(Gate::X.matrix(), Gate::Z.matrix());
        let i_xz = [
            [xz[0][0] * Complex::I, xz[0][1] * Complex::I],
            [xz[1][0] * Complex::I, xz[1][1] * Complex::I],
        ];
        assert_mat_close(Gate::Y.matrix(), i_xz);
    }

    #[test]
    fn labels_names_and_descriptions() {
        let labels: Vec<_> = Gate::ALL.iter().map(|g| g.label()).collect();
        assert_eq!(labels, ["H", "X", "Y", "Z", "S", "T"]);
        assert_eq!(Gate::H.name(), "Hadamard");
        for g in Gate::ALL {
            assert!(!g.name().is_empty());
            assert!(!g.description().is_empty());
        }
    }
}
