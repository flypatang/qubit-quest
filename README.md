# Qubit Quest

A PC game for learning quantum computing by seeing it. Build circuits by placing gates on wires and watch the quantum state respond live on Bloch spheres and probability bars. Written in Rust with [Bevy](https://bevy.org) 0.20.

![Building a Bell state](docs/screenshots/bell.png)

## What you learn

The campaign has 20 short levels. Each one introduces a single idea, explains it in a few sentences, and asks you to build a circuit that reaches a target state.

| Chapter | Levels | Ideas |
| --- | --- | --- |
| One qubit | 1–8 | Qubits and the Bloch sphere, X, superposition and H, phase and Z, interference, changing basis (HZH = X), S and T, global phase |
| Two qubits | 9–16 | Registers, uniform superposition, CNOT, entanglement and Bell states, reversibility, SWAP, controlled-Z |
| Going further | 17–20 | Toffoli, GHZ states, phase oracles, Grover's search |

A sandbox mode gives you three qubits and every gate with nothing to solve.

| Grover's search | Level select | Sandbox |
| --- | --- | --- |
| ![Grover's search level](docs/screenshots/grover.png) | ![Level select](docs/screenshots/levels.png) | ![Sandbox](docs/screenshots/sandbox.png) |

## How to read the screen

- **Circuit board (centre).** Each horizontal wire is a qubit; time runs left to right. Greyed tiles are gates the level has already applied for you.
- **Bloch spheres (right).** One per qubit. The gold arrow is the qubit's state: up is |0⟩, down is |1⟩, the equator is an equal superposition. A green ghost arrow shows the target. When a qubit becomes entangled its arrow shrinks, because it no longer has a state of its own.
- **Probability bars (right).** One bar per measurement outcome. Height is probability; colour is phase, relative to the first bar. Green markers show the target.
- **Step controls.** Walk through the circuit one column at a time to see what each gate does.
- **Measure.** Sample an outcome, or 100 of them, from the current state.

## Controls

| Action | Mouse | Keyboard |
| --- | --- | --- |
| Pick up a piece | Click it in the palette | `H` `X` `Y` `Z` `S` `T`, `C` (control), `W` (swap) |
| Place or remove | Click a slot | |
| Remove | Right-click a slot | |
| Put the piece down | | `Esc` |
| Step through the circuit | Step buttons | `←` `→` |
| Clear the circuit | Clear | `Backspace` / `Delete` |
| Measure | Measure | `M` |
| Back | Back | `Esc` |

A control dot (●) makes every gate in its column conditional on that qubit being 1. Two × marks in a column swap those wires.

## Running

You need a recent stable Rust toolchain and, on Linux, the [usual Bevy system dependencies](https://github.com/bevyengine/bevy/blob/main/docs/linux_dependencies.md).

```sh
cargo run --release
```

The first build compiles Bevy and takes several minutes.

Progress is saved to `$XDG_DATA_HOME/qubit-quest/progress.ron` (`~/.local/share/qubit-quest/` by default, `%APPDATA%\qubit-quest\` on Windows). Set `QUBIT_QUEST_DATA_DIR` to use another directory.

## Development

```sh
cargo test                        # simulator unit tests and headless game tests
cargo clippy --all-targets
cargo run --example screenshots   # render every screen off-screen to target/screenshots/
```

Layout:

- `src/quantum/` — a small state-vector simulator with no Bevy dependency: gates, circuits, measurement, Bloch vectors, level validation.
- `src/game/` — the Bevy app: menus, the play screen, the circuit editor (`editor.rs`) and the state visualisation (`viz.rs`).
- `assets/levels/levels.ron` — the campaign. Levels are data; each has a lesson, a palette, optional preparation columns and a reference solution. Tests check that every level is solvable and that its par matches the solution.
- `examples/screenshots.rs` — renders the real UI to PNG files without opening a window, for checking visual changes.

Qubit 0 is the top wire and the leftmost digit of a ket, so |10⟩ means the top qubit is 1.

## Credits

Fonts are [DejaVu](https://dejavu-fonts.github.io/) (licence in `assets/fonts/`). Artwork and sound effects were made for this project.
