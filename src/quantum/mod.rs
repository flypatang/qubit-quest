//! Pure-Rust quantum circuit simulation core for Qubit Quest.
//!
//! Nothing in this module depends on Bevy, so everything here can be unit tested
//! directly.  All maths uses `f64`.
//!
//! # Bit order convention
//!
//! Qubit 0 is the **top** wire of a circuit and is the **most significant** bit of
//! a basis index. The leftmost character of a ket label is qubit 0, so for two
//! qubits the index `0b10` is `|10>`, meaning qubit 0 is `1` and qubit 1 is `0`.
//! [`basis_label`] produces labels in this order.

mod circuit;
mod complex;
mod gate;
mod level;
mod state;

pub use circuit::{Cell, Circuit, ColumnStatus};
pub use complex::Complex;
pub use gate::Gate;
pub use level::{Level, LevelSet};
pub use state::{StateVector, basis_label};

/// Shared helpers for the unit tests in the submodules.
#[cfg(test)]
pub(crate) mod testutil {
    use super::Complex;

    /// Tolerance used by the approximate comparisons in the tests.
    pub const EPS: f64 = 1e-9;

    pub fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < EPS
    }

    pub fn c_close(a: Complex, b: Complex) -> bool {
        close(a.re, b.re) && close(a.im, b.im)
    }

    pub fn assert_c_close(a: Complex, b: Complex) {
        assert!(c_close(a, b), "expected {b:?}, got {a:?}");
    }
}
