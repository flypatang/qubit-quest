//! Checks on the shipped campaign levels.
//!
//! A level whose reference solution uses a Control must not be solvable without one. The search
//! below starts from each level's start state and applies the palette's pieces as uncontrolled
//! operations (a single-qubit gate on one wire, or a swap of two wires), up to [`MAX_MOVES`] moves.
//! If it reaches the target, the level has a bypass, and the test reports the move sequence.

use qubit_quest::quantum::{Cell, Complex, Gate, Level, LevelSet, StateVector};
use std::collections::{HashSet, VecDeque};

/// The shipped levels, compiled in the same way as the game.
const LEVELS: &str = include_str!("../assets/levels/levels.ron");
/// Deepest sequence of uncontrolled moves the search explores.
const MAX_MOVES: usize = 8;
/// Upper bound on distinct states visited, to keep the search fast.
const MAX_VISITED: usize = 200_000;
/// Fidelity at which the search counts a state as the target (same threshold as the game).
const SOLVED_FIDELITY: f64 = 0.999;

/// One uncontrolled operation the search may apply.
#[derive(Clone, Copy, Debug)]
enum Move {
    Gate(Gate, usize),
    Swap(usize, usize),
}

/// A visited state, with the move that first reached it (for reporting a bypass).
struct Node {
    state: StateVector,
    parent: Option<usize>,
    via: Option<Move>,
    depth: usize,
}

/// Every uncontrolled move the level's palette allows. Control is never a move on its own.
fn moves(level: &Level) -> Vec<Move> {
    let n = level.qubits;
    let mut out = Vec::new();
    for piece in &level.palette {
        match piece {
            Cell::Gate(gate) => {
                for wire in 0..n {
                    out.push(Move::Gate(*gate, wire));
                }
            }
            Cell::Swap => {
                for a in 0..n {
                    for b in a + 1..n {
                        out.push(Move::Swap(a, b));
                    }
                }
            }
            Cell::Control | Cell::Empty => {}
        }
    }
    out
}

fn apply(state: &StateVector, mv: Move) -> StateVector {
    let mut next = state.clone();
    match mv {
        Move::Gate(gate, wire) => next.apply_gate(gate, wire, &[]),
        Move::Swap(a, b) => next.apply_swap(a, b, &[]),
    }
    next
}

fn round6(x: f64) -> i64 {
    (x * 1e6).round() as i64
}

/// A hashable key for a state, with the global phase removed (the first non-negligible amplitude
/// is made real and positive) and amplitudes rounded to six decimals.
fn key(state: &StateVector) -> Vec<(i64, i64)> {
    let amps = state.amplitudes();
    let phase = amps
        .iter()
        .find(|a| a.norm_sqr() > 1e-12)
        .map_or(Complex::ONE, |a| {
            let r = a.norm();
            Complex::new(a.re / r, -a.im / r)
        });
    amps.iter()
        .map(|a| {
            let b = *a * phase;
            (round6(b.re), round6(b.im))
        })
        .collect()
}

/// Breadth-first search from the start state. Returns the move sequence to the first state that
/// matches the target, if one is reachable within the limits.
fn find_bypass(level: &Level) -> Option<Vec<Move>> {
    let target = level.target_state();
    let candidates = moves(level);
    let mut nodes = vec![Node {
        state: level.start_state(),
        parent: None,
        via: None,
        depth: 0,
    }];
    let mut seen: HashSet<Vec<(i64, i64)>> = HashSet::new();
    seen.insert(key(&nodes[0].state));
    let mut queue = VecDeque::from([0usize]);

    while let Some(current) = queue.pop_front() {
        if nodes[current].state.fidelity(&target) > SOLVED_FIDELITY {
            return Some(path_to(&nodes, current));
        }
        let depth = nodes[current].depth;
        if depth >= MAX_MOVES {
            continue;
        }
        for &mv in &candidates {
            if nodes.len() >= MAX_VISITED {
                return None;
            }
            let next = apply(&nodes[current].state, mv);
            if !seen.insert(key(&next)) {
                continue;
            }
            nodes.push(Node {
                state: next,
                parent: Some(current),
                via: Some(mv),
                depth: depth + 1,
            });
            queue.push_back(nodes.len() - 1);
        }
    }
    None
}

/// The moves that lead from the start state to node `index`, in order.
fn path_to(nodes: &[Node], index: usize) -> Vec<Move> {
    let mut path = Vec::new();
    let mut at = index;
    while let Some(parent) = nodes[at].parent {
        path.push(nodes[at].via.expect("every non-root node has a move"));
        at = parent;
    }
    path.reverse();
    path
}

#[test]
fn levels_that_use_control_cannot_be_solved_without_one() {
    let set = LevelSet::from_ron_str(LEVELS).expect("shipped levels parse");
    let mut checked = 0;
    let mut bypasses = Vec::new();
    for level in &set.levels {
        let uses_control = level
            .solution
            .iter()
            .flatten()
            .any(|cell| *cell == Cell::Control);
        if !uses_control {
            continue;
        }
        checked += 1;
        if let Some(path) = find_bypass(level) {
            bypasses.push(format!("level '{}': {:?}", level.id, path));
        }
    }
    assert!(checked > 0, "expected some levels that use Control");
    assert!(
        bypasses.is_empty(),
        "levels solvable without Control:\n{}",
        bypasses.join("\n")
    );
}

/// The search itself must work: a level whose target needs no Control is solved by a bypass.
#[test]
fn search_finds_a_bypass_when_one_exists() {
    let level = Level {
        id: "search-check".into(),
        title: String::new(),
        concept: String::new(),
        lesson: String::new(),
        goal: String::new(),
        hint: String::new(),
        qubits: 2,
        columns: 2,
        palette: vec![Cell::Gate(Gate::H), Cell::Gate(Gate::Z), Cell::Control],
        prep: Vec::new(),
        solution: vec![vec![Cell::Gate(Gate::H), Cell::Gate(Gate::H)]],
        par: None,
    };
    let path = find_bypass(&level).expect("H on both wires is an uncontrolled bypass");
    assert_eq!(path.len(), 2);
}
