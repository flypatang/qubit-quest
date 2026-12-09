//! The visualisation column on the Play screen: Bloch spheres and measurement probability bars.
//!
//! Both views are driven by [`Session`] (read only). The displayed quantum state is
//! `session.current_state()`, the goal is `session.target_state()`. Targets are recomputed only
//! when the session changes; the Bloch arrows and bar heights then animate towards them each frame.
//!
//! The Bloch spheres are rendered by a second, orthographic `Camera3d` into an off-screen texture
//! that an `ImageNode` shows in the panel. The texture is exactly twice the displayed size, and the
//! spheres are placed on the screen grid of [`BlochLayout`], so each qubit label (a grid of UI cells
//! over the image) sits directly under its sphere. Everything 3D lives on [`VIZ_LAYER`].
//!
//! Bloch coordinate mapping (see [`bloch_to_bevy`]): Bloch +z (`|0>`, north pole) is Bevy +Y (up),
//! Bloch +x (`|+>`) is Bevy +Z (towards the camera), Bloch +y (`|+i>`) is Bevy +X (to the right).

use super::theme::{ACCENT, GOLD, GREEN, MAGENTA, PANEL, TEXT, TEXT_DIM, WIRE, text};
use super::{Fonts, Screen, Session, UiMetrics, VizRoot, drag_scroll, max_scroll_y, scroll_by};
use crate::quantum::{Complex, StateVector, basis_label};
use bevy::{
    camera::{
        Camera, OrthographicProjection, Projection, RenderTarget, ScalingMode,
        visibility::RenderLayers,
    },
    core_pipeline::tonemapping::Tonemapping,
    input::mouse::{MouseScrollUnit, MouseWheel},
    picking::hover::Hovered,
    prelude::*,
    render::render_resource::TextureFormat,
    ui::{ScrollPosition, widget::ImageNode},
    ui_widgets::observe,
};
use std::f32::consts::PI;

/// Render layer of the Bloch scene. Only the spheres' camera draws it.
const VIZ_LAYER: usize = 1;
/// Inner width in logical pixels of the 380 px visualisation column (16 px padding on each side).
pub const COLUMN_INNER_W: f32 = 348.0;
/// Gap above each sphere inside its cell.
const SPHERE_TOP: f32 = 6.0;
/// Room below each sphere inside its cell, for the `q0` label. Phones use 14 px labels, which need more.
const LABEL_ROOM: f32 = 24.0;
const PHONE_LABEL_ROOM: f32 = 22.0;
/// Bar fraction used for the dim stub of an (almost) zero probability (2 px of the desktop's 120 px bars).
const BASELINE_FRAC: f32 = 2.0 / 120.0;
/// Arrows shorter than this are replaced by a glowing dot at the centre.
const ARROW_MIN: f32 = 0.02;
/// Length of an arrow head in world units (sphere radius is 1).
const HEAD_LEN: f32 = 0.22;
/// The head takes at most this fraction of a vector's length, so the shaft always has some length.
const HEAD_FRACTION: f32 = 0.6;
/// How quickly animated values approach their targets, per second (about 0.25 s to settle).
const ANIM_RATE: f32 = 12.0;
/// How long the outline of a measured column stays bright, seconds.
const FLASH_SECS: f32 = 1.5;
/// Gold arrow: a thick shaft with a broad cone head.
const SHAFT_R: f32 = 0.045;
const HEAD_R: f32 = 0.11;
/// Green target arrow: clearly thinner than the gold one.
const GHOST_SHAFT_R: f32 = 0.02;
const GHOST_HEAD_R: f32 = 0.06;
/// Equator ring, meridians and axis lines, as tube radii in world units.
const EQUATOR_R: f32 = 0.012;
const MERIDIAN_R: f32 = 0.008;
const AXIS_R: f32 = 0.005;
/// The translucent shell is slightly inside the rings so that the rings are never z-fought.
const SHELL_R: f32 = 0.98;
const POLE_R: f32 = 0.1;
/// The dot shown for a maximally entangled (zero-length) Bloch vector.
const DOT_R: f32 = 0.09;
/// Viewing direction: 20 degrees above the grid and 25 degrees to the side.
const VIEW_ELEVATION: f32 = 20.0 * PI / 180.0;
const VIEW_AZIMUTH: f32 = 25.0 * PI / 180.0;
/// Distance of the orthographic camera from the origin. Any value works; it only sets clipping.
const CAMERA_DIST: f32 = 10.0;
/// Phase legend: the squares that carry a label, and the label itself.
const PHASE_LABELS: [(usize, &str); 4] = [(0, "0"), (2, "π/2"), (4, "π"), (6, "3π/2")];
/// Number of squares in the phase legend (phases 0, π/4, ..., 7π/4).
const PHASE_SQUARES: usize = 8;

// ---------------------------------------------------------------------------------------------
// Pure maths and formatting (unit tested below)
// ---------------------------------------------------------------------------------------------

/// The arrangement of `n` spheres as `(columns, rows)`: one row up to three qubits, 2x2 for four.
pub fn grid_shape(n: usize) -> (usize, usize) {
    match n {
        0 | 1 => (1, 1),
        2 => (2, 1),
        3 => (3, 1),
        _ => (2, 2),
    }
}

/// How the Bloch spheres of an `n`-qubit register are laid out in the column, in logical pixels.
///
/// The block is a grid of equal cells. Each cell holds one sphere, centred horizontally, with the
/// qubit label in the strip below it. The sphere centres are the cell centres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlochLayout {
    /// Number of columns of cells.
    pub cols: usize,
    /// Number of rows of cells.
    pub rows: usize,
    /// Diameter of each sphere.
    pub sphere_px: f32,
    /// Width of the whole block.
    pub width: f32,
    /// Room below each sphere inside its cell, for the qubit label.
    pub label_room: f32,
}

impl BlochLayout {
    /// The desktop layout for `n` qubits. Spheres shrink as the register grows, to fit the column.
    pub fn for_qubits(n: usize) -> Self {
        let (cols, rows) = grid_shape(n);
        let sphere_px = match n {
            0 | 1 => 210.0,
            2 => 160.0,
            3 => 108.0,
            _ => 150.0,
        };
        BlochLayout {
            cols,
            rows,
            sphere_px,
            width: COLUMN_INNER_W,
            label_room: LABEL_ROOM,
        }
    }

    /// The phone layout for `n` qubits in a column `width` wide. Upright phones put every sphere in
    /// one row, at most 110 across. Sideways phones use one row of at most 100 across, or a 2x2 grid
    /// of at most 90 for four qubits.
    pub fn for_phone(n: usize, width: f32, landscape: bool) -> Self {
        let (cols, rows) = if landscape && n >= 4 {
            (2, 2)
        } else {
            (n.max(1), 1)
        };
        let max_sphere = match (landscape, rows) {
            (true, 2) => 90.0,
            (true, _) => 100.0,
            (false, _) => 110.0,
        };
        let cell_w = width / cols as f32;
        BlochLayout {
            cols,
            rows,
            sphere_px: (cell_w - 8.0).min(max_sphere).max(40.0),
            width,
            label_room: PHONE_LABEL_ROOM,
        }
    }

    /// The layout for `n` qubits in the layout in use.
    pub fn for_metrics(n: usize, metrics: &UiMetrics) -> Self {
        if metrics.is_phone() {
            Self::for_phone(n, metrics.viz_inner_w(), metrics.is_landscape())
        } else {
            Self::for_qubits(n)
        }
    }

    /// Width of one cell.
    pub fn cell_w(&self) -> f32 {
        self.width / self.cols as f32
    }

    /// Height of one cell: the sphere, its margins, and the label strip.
    pub fn cell_h(&self) -> f32 {
        SPHERE_TOP + self.sphere_px + self.label_room
    }

    /// The displayed size of the whole block in logical pixels.
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.width, self.cell_h() * self.rows as f32)
    }

    /// The pixel size of the render texture: twice the displayed size, for crisp lines.
    pub fn texture_size(&self) -> (u32, u32) {
        let s = self.size() * 2.0;
        (s.x.round() as u32, s.y.round() as u32)
    }

    /// Logical pixels per world unit. The sphere has radius 1 in world units.
    pub fn px_per_unit(&self) -> f32 {
        self.sphere_px / 2.0
    }

    /// The centre of sphere `i` in logical pixels, with the origin at the top-left of the block.
    pub fn centre_px(&self, i: usize) -> Vec2 {
        let (col, row) = (i % self.cols, i / self.cols);
        Vec2::new(
            (col as f32 + 0.5) * self.cell_w(),
            row as f32 * self.cell_h() + SPHERE_TOP + self.sphere_px / 2.0,
        )
    }

    /// The world-space centre of sphere `i`. The spheres lie in the plane through the origin that
    /// is perpendicular to the view direction, so an orthographic camera shows them exactly on the
    /// grid above, all at the same size.
    pub fn centre_world(&self, i: usize, view: Quat) -> Vec3 {
        let size = self.size();
        let p = self.centre_px(i);
        let rel = Vec2::new(p.x - size.x / 2.0, size.y / 2.0 - p.y) / self.px_per_unit();
        view * Vec3::new(rel.x, rel.y, 0.0)
    }
}

/// The Bloch camera: looks at the origin from 20 degrees above and 25 degrees to the side.
pub fn camera_transform() -> Transform {
    let dir = Vec3::new(
        VIEW_AZIMUTH.sin() * VIEW_ELEVATION.cos(),
        VIEW_ELEVATION.sin(),
        VIEW_AZIMUTH.cos() * VIEW_ELEVATION.cos(),
    );
    Transform::from_translation(dir * CAMERA_DIST).looking_at(Vec3::ZERO, Vec3::Y)
}

/// The orthographic projection that frames the whole block of `layout`, one texel per 1/2 pixel.
pub fn bloch_projection(layout: &BlochLayout) -> OrthographicProjection {
    let size = layout.size() / layout.px_per_unit();
    OrthographicProjection {
        scaling_mode: ScalingMode::Fixed {
            width: size.x,
            height: size.y,
        },
        near: 0.1,
        far: 100.0,
        ..OrthographicProjection::default_3d()
    }
}

/// Maps a Bloch vector `(x, y, z)` to Bevy coordinates.
///
/// Bloch `z` (|0>) becomes Bevy `+Y` (up), Bloch `x` (|+>) becomes Bevy `+Z` (towards the camera)
/// and Bloch `y` (|+i>) becomes Bevy `+X` (right). This is a cyclic permutation, so handedness is kept.
pub fn bloch_to_bevy(b: [f64; 3]) -> Vec3 {
    Vec3::new(b[1] as f32, b[2] as f32, b[0] as f32)
}

/// Where the parts of an arrow go for a given vector, relative to the sphere centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrowPose {
    /// Shaft transform for the unit-height cylinder mesh.
    pub shaft: Transform,
    /// Head transform for the cone mesh, whose height is [`HEAD_LEN`] before scaling.
    pub head: Transform,
    /// True when the vector is too short to draw: show only the centre dot.
    pub short: bool,
}

/// The pose of an arrow from the centre to `v`, so that the tip of the head is exactly at `v`.
///
/// Long vectors get a full-size head. A short vector gets a proportionally smaller head (the whole
/// cone is scaled), so that the shaft never has zero length and every scale stays finite and positive.
pub fn arrow_pose(v: Vec3) -> ArrowPose {
    let len = v.length();
    if len < ARROW_MIN {
        return ArrowPose {
            shaft: Transform::IDENTITY,
            head: Transform::IDENTITY,
            short: true,
        };
    }
    let dir = v / len;
    let rotation = Quat::from_rotation_arc(Vec3::Y, dir);
    let head_len = (len * HEAD_FRACTION).min(HEAD_LEN);
    let head_scale = head_len / HEAD_LEN;
    let shaft_len = len - head_len;
    ArrowPose {
        shaft: Transform {
            translation: dir * shaft_len / 2.0,
            rotation,
            scale: Vec3::new(1.0, shaft_len, 1.0),
        },
        head: Transform {
            translation: dir * (shaft_len + head_len / 2.0),
            rotation,
            scale: Vec3::splat(head_scale),
        },
        short: false,
    }
}

/// Moves `current` a fraction `t` of the way to `target`: the direction turns along the great
/// circle (spherical interpolation) and the length is interpolated linearly.
pub fn blend_towards(current: Vec3, target: Vec3, t: f32) -> Vec3 {
    let (lc, lt) = (current.length(), target.length());
    if lc < 1e-4 || lt < 1e-4 {
        return current.lerp(target, t);
    }
    let (from, to) = (current / lc, target / lt);
    let turn = Quat::IDENTITY.slerp(Quat::from_rotation_arc(from, to), t);
    (turn * from) * (lc + (lt - lc) * t)
}

/// One animation step of length `dt` seconds towards `target`.
pub fn step_towards(current: Vec3, target: Vec3, dt: f32) -> Vec3 {
    blend_towards(current, target, 1.0 - (-ANIM_RATE * dt).exp())
}

/// The hue, in degrees, of an amplitude phase: phase 0 is the neutral accent hue 200.
pub fn phase_hue(arg: f64) -> f32 {
    (200.0 + arg.to_degrees() as f32).rem_euclid(360.0)
}

/// The phase of amplitude `index` relative to the reference state: the first basis state whose
/// probability is at least 0.001 (the same convention as [`format_state`]). A global phase therefore
/// never changes the colours, and the reference bar itself is always phase 0 (the neutral hue).
pub fn relative_arg(amps: &[Complex], index: usize) -> f64 {
    match amps.iter().find(|a| a.norm_sqr() >= 0.001) {
        Some(reference) => (amps[index] * reference.conj()).arg(),
        None => amps[index].arg(),
    }
}

/// The colour of a bar for an amplitude phase `arg` (radians).
pub fn phase_color(arg: f64) -> Color {
    Color::hsl(phase_hue(arg), 0.85, 0.6)
}

/// The fraction of the chart height a bar of probability `p` fills. Tiny probabilities get a stub.
pub fn bar_fraction(p: f64) -> f32 {
    if p < 0.001 {
        BASELINE_FRAC
    } else {
        p.clamp(0.0, 1.0) as f32
    }
}

/// The per-qubit line without its tag, e.g. `q0   P(1) = 50%`.
pub fn qubit_summary(q: usize, p_one: f64) -> String {
    format!("q{q}   P(1) = {:.0}%", p_one * 100.0)
}

/// Whether a single qubit's purity says it is entangled with the rest of the register.
pub fn is_entangled(purity: f64) -> bool {
    purity < 0.99
}

/// The tag at the end of a qubit's line: `entangled` or `pure`.
pub fn qubit_tag(purity: f64) -> &'static str {
    if is_entangled(purity) {
        "entangled"
    } else {
        "pure"
    }
}

/// Whether the circuit's final state matches the goal closely enough to count as solved visually.
pub fn is_matched(fidelity: f64) -> bool {
    fidelity > 0.999
}

/// The goal-match line, e.g. `match with goal: 87%`.
pub fn match_text(fidelity: f64) -> String {
    format!("match with goal: {:.0}%", fidelity * 100.0)
}

/// Rounds to two decimals, and maps `-0.00` to `0.0`.
fn round2(x: f64) -> f64 {
    let r = (x * 100.0).round() / 100.0;
    if r == 0.0 { 0.0 } else { r }
}

/// One term of a state in ket notation, e.g. `0.71|0⟩`, `− 0.71i|1⟩` or `+ (0.50+0.50i)|1⟩`.
///
/// `first` drops the leading `+`. Real and imaginary parts are rounded to two decimals; a part that
/// rounds to zero is left out. `c` must not be negligible, so at least one part is non-zero.
fn format_term(c: Complex, index: usize, n: usize, first: bool) -> String {
    let (re, im) = (round2(c.re), round2(c.im));
    let ket = format!("|{}⟩", basis_label(index, n));
    let (negative, body) = match (re == 0.0, im == 0.0) {
        (false, true) => (re < 0.0, format!("{:.2}", re.abs())),
        (true, false) => (im < 0.0, format!("{:.2}i", im.abs())),
        _ => {
            let re_sign = if re < 0.0 { "−" } else { "" };
            let im_sign = if im < 0.0 { "−" } else { "+" };
            let body = format!("({re_sign}{:.2}{im_sign}{:.2}i)", re.abs(), im.abs());
            (false, body)
        }
    };
    let prefix = match (first, negative) {
        (true, false) => String::new(),
        (true, true) => "−".to_owned(),
        (false, false) => " + ".to_owned(),
        (false, true) => " − ".to_owned(),
    };
    format!("{prefix}{body}{ket}")
}

/// The state in ket notation, e.g. `0.71|00⟩ + 0.71|11⟩` or `0.71|0⟩ − 0.71|1⟩`.
///
/// The global phase is removed by rotating the state so that its first non-zero amplitude is real
/// and positive. Terms with probability below 0.001 are left out. Amplitudes are shown to two
/// decimals. More than eight terms show the first eight followed by ` + …`.
pub fn format_state(state: &StateVector) -> String {
    const MAX_TERMS: usize = 8;
    let n = state.n_qubits();
    let amps = state.amplitudes();
    let phase = amps
        .iter()
        .find(|a| a.norm_sqr() > 1e-12)
        .map_or(Complex::ONE, |a| {
            let r = a.norm();
            Complex::new(a.re / r, -a.im / r)
        });
    let shown: Vec<(usize, Complex)> = amps
        .iter()
        .enumerate()
        .filter(|(_, a)| a.norm_sqr() >= 0.001)
        .map(|(i, a)| (i, *a * phase))
        .collect();
    if shown.is_empty() {
        return "0".to_owned();
    }
    let mut out = String::new();
    for (k, (index, c)) in shown.iter().take(MAX_TERMS).enumerate() {
        out.push_str(&format_term(*c, *index, n, k == 0));
    }
    if shown.len() > MAX_TERMS {
        out.push_str(" + …");
    }
    out
}

/// The font size of the bar labels for `n` qubits, so that the columns fit the chart width. Phones
/// use 14 px up to three qubits; the 16 columns of four qubits stay small.
fn label_size(n: usize, phone: bool) -> f32 {
    match (phone, n) {
        (true, 0..=3) => 14.0,
        (true, _) => 10.0,
        (false, 0..=1) => 13.0,
        (false, 2) => 12.0,
        (false, 3) => 10.0,
        (false, _) => 8.0,
    }
}

/// The gap between bar columns: tighter for 16 columns.
fn bar_gap(n: usize) -> f32 {
    if n >= 4 { 1.0 } else { 3.0 }
}

/// The ket label of a bar. Up to four states use `|00⟩`; eight and sixteen use plain digits.
fn ket_label(index: usize, n: usize) -> String {
    if n <= 2 {
        format!("|{}⟩", basis_label(index, n))
    } else {
        basis_label(index, n)
    }
}

/// The percentage under a bar. Sixteen columns have no room for the `%` sign.
fn percent_label(p: f64, n: usize) -> String {
    if n >= 4 {
        format!("{:.0}", p * 100.0)
    } else {
        format!("{:.0}%", p * 100.0)
    }
}

// ---------------------------------------------------------------------------------------------
// Components and resources
// ---------------------------------------------------------------------------------------------

/// One probability bar. `index` is the basis state it shows.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    /// The basis index of the state this bar shows.
    pub index: usize,
}

/// The column of a basis state (holds the bar, the labels and the measurement outline).
#[derive(Component)]
struct BarColumn {
    index: usize,
}

/// The container of the sections that change with the session. Rebuilt on each session change.
#[derive(Component)]
struct VizDynamic;

/// The scrollable content of the panel.
#[derive(Component)]
struct VizScroll;

/// Which part of a Bloch sphere an entity is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrowPart {
    Shaft,
    Head,
    Dot,
    GhostShaft,
    GhostHead,
}

/// A piece of an arrow. `centre` is the world position of the sphere it belongs to.
#[derive(Component)]
struct BlochArrow {
    qubit: usize,
    part: ArrowPart,
    centre: Vec3,
}

/// Animated display values. Targets are refreshed on session changes; the `*_now` values follow them.
#[derive(Resource)]
struct VizState {
    /// The layout this state was built for. Phone text and chart sizes come from it.
    metrics: UiMetrics,
    /// The off-screen texture the Bloch camera draws into. Removed from the assets on leaving Play.
    target: Handle<Image>,
    bloch_now: Vec<Vec3>,
    bloch_target: Vec<Vec3>,
    ghost: Option<Vec<Vec3>>,
    bar_now: Vec<f32>,
    bar_target: Vec<f32>,
    measured: Option<usize>,
    flash: f32,
}

/// The values derived from a session, all in display units.
struct Snapshot {
    bloch: Vec<Vec3>,
    ghost: Option<Vec<Vec3>>,
    bars: Vec<f32>,
}

impl Snapshot {
    fn of(session: &Session) -> Self {
        let cur = session.current_state();
        let n = cur.n_qubits();
        Snapshot {
            bloch: (0..n).map(|q| bloch_to_bevy(cur.bloch_vector(q))).collect(),
            ghost: session
                .target_state()
                .map(|t| (0..n).map(|q| bloch_to_bevy(t.bloch_vector(q))).collect()),
            bars: cur
                .probabilities()
                .iter()
                .map(|&p| bar_fraction(p))
                .collect(),
        }
    }
}

impl VizState {
    fn new(session: &Session, target: Handle<Image>, metrics: UiMetrics) -> Self {
        let snap = Snapshot::of(session);
        VizState {
            metrics,
            target,
            bloch_now: snap.bloch.clone(),
            bloch_target: snap.bloch,
            ghost: snap.ghost,
            bar_now: vec![0.0; snap.bars.len()],
            bar_target: snap.bars,
            measured: session.last_measurement,
            flash: if session.last_measurement.is_some() {
                1.0
            } else {
                0.0
            },
        }
    }

    fn update_targets(&mut self, session: &Session) {
        let snap = Snapshot::of(session);
        self.bloch_target = snap.bloch;
        self.ghost = snap.ghost;
        self.bar_target = snap.bars;
        // Flash only when a measurement result appears or changes, not on every session edit.
        if session.last_measurement.is_some() && session.last_measurement != self.measured {
            self.flash = 1.0;
        }
        self.measured = session.last_measurement;
    }
}

/// One kind of Bloch-scene piece: a mesh with its material.
#[derive(Clone)]
struct Part {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

/// The meshes and materials of the Bloch scene. Created once at startup and shared by every visit.
#[derive(Resource)]
struct BlochAssets {
    shell: Part,
    equator: Part,
    meridian: Part,
    axis: Part,
    north: Part,
    south: Part,
    shaft: Part,
    head: Part,
    dot: Part,
    ghost_shaft: Part,
    ghost_head: Part,
}

// ---------------------------------------------------------------------------------------------
// Plugin and systems
// ---------------------------------------------------------------------------------------------

/// Plugin for the state visualisations. Fills [`VizRoot`] when the play screen opens.
pub struct VizPlugin;

impl Plugin for VizPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, init_bloch_assets)
            .add_systems(
                Update,
                (spawn_viz, refresh_viz, animate_viz)
                    .chain()
                    .run_if(in_state(Screen::Play))
                    .run_if(resource_exists::<Session>),
            )
            .add_systems(
                OnExit(Screen::Play),
                |mut commands: Commands,
                 state: Option<Res<VizState>>,
                 mut images: ResMut<Assets<Image>>| {
                    // The render target is made once per visit; free it when the visit ends.
                    if let Some(state) = state {
                        images.remove(state.target.id());
                    }
                    commands.remove_resource::<VizState>();
                },
            )
            .add_systems(Update, wheel_scroll);
    }
}

/// A mesh and material pair, with the material as a plain unlit colour.
fn part(
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    mesh: impl Into<Mesh>,
    material: StandardMaterial,
) -> Part {
    Part {
        mesh: meshes.add(mesh),
        material: materials.add(material),
    }
}

/// An unlit, opaque colour: the Bloch scene ignores lighting so every part reads the same.
fn unlit(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        unlit: true,
        ..default()
    }
}

/// An unlit, see-through colour that is visible from both sides.
fn translucent(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        ..default()
    }
}

/// Creates the Bloch meshes and materials once.
fn init_bloch_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let (m, mat) = (&mut meshes, &mut materials);
    let assets = BlochAssets {
        shell: part(
            m,
            mat,
            Sphere::new(SHELL_R).mesh().uv(32, 18),
            // Additive, so the shell brightens what is behind it instead of tinting the arrow.
            StandardMaterial {
                base_color: Color::srgba(0.10, 0.22, 0.50, 0.2),
                alpha_mode: AlphaMode::Add,
                unlit: true,
                cull_mode: None,
                ..default()
            },
        ),
        equator: part(
            m,
            mat,
            Torus::new(1.0 - EQUATOR_R, 1.0 + EQUATOR_R),
            unlit(ACCENT),
        ),
        meridian: part(
            m,
            mat,
            Torus::new(1.0 - MERIDIAN_R, 1.0 + MERIDIAN_R),
            unlit(WIRE),
        ),
        axis: part(m, mat, Cylinder::new(AXIS_R, 2.2), unlit(WIRE)),
        north: part(m, mat, Sphere::new(POLE_R).mesh().uv(12, 8), unlit(TEXT)),
        south: part(
            m,
            mat,
            Sphere::new(POLE_R).mesh().uv(12, 8),
            unlit(Color::srgb(0.45, 0.47, 0.55)),
        ),
        shaft: part(m, mat, Cylinder::new(SHAFT_R, 1.0), unlit(GOLD)),
        head: part(
            m,
            mat,
            Cone {
                radius: HEAD_R,
                height: HEAD_LEN,
            },
            unlit(GOLD),
        ),
        dot: part(m, mat, Sphere::new(DOT_R).mesh().uv(16, 10), unlit(MAGENTA)),
        ghost_shaft: part(
            m,
            mat,
            Cylinder::new(GHOST_SHAFT_R, 1.0),
            translucent(Color::srgba(0.02, 0.84, 0.63, 0.5)),
        ),
        ghost_head: part(
            m,
            mat,
            Cone {
                radius: GHOST_HEAD_R,
                height: HEAD_LEN,
            },
            translucent(Color::srgba(0.02, 0.84, 0.63, 0.5)),
        ),
    };
    commands.insert_resource(assets);
}

/// Frees the visualisation's render target and state, if they exist. Called before the play screen
/// is rebuilt for a new layout; the 3D scene is despawned with the rest of the screen.
pub fn release_render_target(world: &mut World) {
    if let Some(state) = world.remove_resource::<VizState>() {
        world
            .resource_mut::<Assets<Image>>()
            .remove(state.target.id());
    }
}

/// Builds the 3D scene and the UI of a freshly added [`VizRoot`].
fn spawn_viz(
    mut commands: Commands,
    roots: Query<Entity, Added<VizRoot>>,
    session: Option<Res<Session>>,
    fonts: Option<Res<Fonts>>,
    assets: Option<Res<BlochAssets>>,
    metrics: Res<UiMetrics>,
    mut images: ResMut<Assets<Image>>,
) {
    let (Some(session), Some(fonts), Some(assets)) = (session, fonts, assets) else {
        return;
    };
    let metrics = *metrics;
    for root in &roots {
        let n = session.current_state().n_qubits();
        let layout = BlochLayout::for_metrics(n, &metrics);
        let (tw, th) = layout.texture_size();
        let target = images.add(Image::new_target_texture(
            tw,
            th,
            // One sRGB format and no extra view format: WebGL 2 cannot create
            // textures that are viewed in a second format.
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        let camera = camera_transform();
        spawn_scene(&mut commands, &assets, &target, &layout, &camera, n);

        let state = VizState::new(&session, target.clone(), metrics);
        let mut dynamic = Entity::PLACEHOLDER;
        let fonts_ref = &fonts;
        let size = layout.size();
        commands.entity(root).with_children(|p| {
            p.spawn((
                VizScroll,
                Hovered::default(),
                ScrollPosition::default(),
                observe(drag_scroll),
                Node {
                    width: percent(100),
                    flex_grow: 1.0,
                    min_height: px(0),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(6),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ))
            .with_children(|c| {
                c.spawn(text(
                    "QUBITS",
                    &fonts_ref.bold,
                    metrics.pick(13.0, 14.0),
                    ACCENT,
                ));
                c.spawn(Node {
                    width: px(size.x),
                    height: px(size.y),
                    flex_shrink: 0.0,
                    ..default()
                })
                .with_children(|b| {
                    b.spawn((
                        ImageNode::new(target.clone()),
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(0),
                            top: px(0),
                            width: percent(100),
                            height: percent(100),
                            ..default()
                        },
                    ));
                    // One equal-width cell per sphere, in the same grid as the spheres, so each
                    // label is centred directly under its sphere.
                    b.spawn(Node {
                        position_type: PositionType::Absolute,
                        left: px(0),
                        top: px(0),
                        width: percent(100),
                        height: percent(100),
                        display: Display::Grid,
                        grid_template_columns: RepeatedGridTrack::flex(layout.cols as u16, 1.0),
                        grid_template_rows: RepeatedGridTrack::px(
                            layout.rows as u16,
                            layout.cell_h(),
                        ),
                        ..default()
                    })
                    .with_children(|g| {
                        for q in 0..n {
                            g.spawn((
                                Node {
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::End,
                                    padding: UiRect {
                                        bottom: px(2),
                                        ..default()
                                    },
                                    ..default()
                                },
                                children![text(
                                    format!("q{q}"),
                                    &fonts_ref.bold,
                                    metrics.pick(12.0, 14.0),
                                    TEXT
                                )],
                            ));
                        }
                    });
                });
                dynamic = c
                    .spawn((
                        VizDynamic,
                        Node {
                            width: percent(100),
                            flex_direction: FlexDirection::Column,
                            row_gap: px(6),
                            ..default()
                        },
                    ))
                    .id();
            });
        });
        build_dynamic(&mut commands, dynamic, &session, &state, &fonts);
        commands.insert_resource(state);
    }
}

/// Recomputes the targets and rebuilds the session-dependent UI when the session changes.
fn refresh_viz(
    mut commands: Commands,
    session: Option<Res<Session>>,
    state: Option<ResMut<VizState>>,
    fonts: Option<Res<Fonts>>,
    containers: Query<Entity, With<VizDynamic>>,
) {
    let (Some(session), Some(mut state), Some(fonts)) = (session, state, fonts) else {
        return;
    };
    if !session.is_changed() {
        return;
    }
    state.update_targets(&session);
    for container in &containers {
        build_dynamic(&mut commands, container, &session, &state, &fonts);
    }
}

/// Moves the Bloch arrows and bar heights towards their targets, and fades measurement outlines.
fn animate_viz(
    time: Res<Time>,
    state: Option<ResMut<VizState>>,
    mut arrows: Query<(&BlochArrow, &mut Transform, &mut Visibility)>,
    mut bars: Query<(&Bar, &mut Node)>,
    mut columns: Query<(&BarColumn, &mut Outline)>,
) {
    let Some(mut state) = state else {
        return;
    };
    let dt = time.delta_secs();
    state.flash = (state.flash - dt / FLASH_SECS).max(0.0);
    let k = 1.0 - (-ANIM_RATE * dt).exp();
    for i in 0..state.bloch_now.len() {
        state.bloch_now[i] = blend_towards(state.bloch_now[i], state.bloch_target[i], k);
    }
    for i in 0..state.bar_now.len() {
        state.bar_now[i] += (state.bar_target[i] - state.bar_now[i]) * k;
    }

    for (arrow, mut transform, mut visibility) in &mut arrows {
        let vector = match arrow.part {
            ArrowPart::GhostShaft | ArrowPart::GhostHead => state
                .ghost
                .as_ref()
                .and_then(|g| g.get(arrow.qubit))
                .copied(),
            _ => state.bloch_now.get(arrow.qubit).copied(),
        };
        let (visible, local) = match vector {
            None => (false, Transform::IDENTITY),
            Some(v) => {
                let pose = arrow_pose(v);
                match arrow.part {
                    ArrowPart::Shaft | ArrowPart::GhostShaft => (!pose.short, pose.shaft),
                    ArrowPart::Head | ArrowPart::GhostHead => (!pose.short, pose.head),
                    ArrowPart::Dot => (pose.short, Transform::IDENTITY),
                }
            }
        };
        let wanted = Transform {
            translation: arrow.centre + local.translation,
            ..local
        };
        if *transform != wanted {
            *transform = wanted;
        }
        let wanted_vis = if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted_vis {
            *visibility = wanted_vis;
        }
    }

    for (bar, mut node) in &mut bars {
        let height = px(state.bar_now[bar.index] * state.metrics.chart_h());
        if node.height != height {
            node.height = height;
        }
    }

    for (column, mut outline) in &mut columns {
        let alpha = if state.measured == Some(column.index) {
            state.flash
        } else {
            0.0
        };
        let color = fade(GOLD, alpha);
        if outline.color != color {
            outline.color = color;
        }
    }
}

/// Keeps the scroll panel responding to the mouse wheel while the pointer is over it.
fn wheel_scroll(
    mut wheel: MessageReader<MouseWheel>,
    mut panels: Query<(&Hovered, &mut ScrollPosition, &ComputedNode), With<VizScroll>>,
) {
    let mut dy = 0.0;
    for event in wheel.read() {
        dy += match event.unit {
            MouseScrollUnit::Line => event.y * 21.0,
            MouseScrollUnit::Pixel => event.y,
        };
    }
    if dy == 0.0 {
        return;
    }
    for (hovered, mut position, computed) in &mut panels {
        if !hovered.get() {
            continue;
        }
        position.y = scroll_by(position.y, -dy, max_scroll_y(computed));
    }
}

// ---------------------------------------------------------------------------------------------
// 3D scene
// ---------------------------------------------------------------------------------------------

/// A 3D mesh entity placed at `centre` plus its local transform, on the Bloch layer.
fn scene_part(part: &Part, local: Transform, centre: Vec3) -> impl Bundle + use<> {
    (
        Mesh3d(part.mesh.clone()),
        MeshMaterial3d(part.material.clone()),
        Transform {
            translation: local.translation + centre,
            ..local
        },
        RenderLayers::layer(VIZ_LAYER),
        DespawnOnExit(Screen::Play),
    )
}

/// Spawns the Bloch camera and every sphere part for `n` qubits.
fn spawn_scene(
    commands: &mut Commands,
    assets: &BlochAssets,
    target: &Handle<Image>,
    layout: &BlochLayout,
    camera: &Transform,
    n: usize,
) {
    commands.spawn((
        Camera3d::default(),
        Camera {
            order: -1,
            clear_color: PANEL.into(),
            ..default()
        },
        // No tone mapping: it would desaturate the gold arrow towards beige.
        Tonemapping::None,
        bevy::render::view::DebandDither::Disabled,
        RenderTarget::Image(target.clone().into()),
        Projection::Orthographic(bloch_projection(layout)),
        *camera,
        RenderLayers::layer(VIZ_LAYER),
        DespawnOnExit(Screen::Play),
    ));

    let at = Transform::IDENTITY;
    let meridian_a = Transform::from_rotation(Quat::from_rotation_x(PI / 2.0));
    let meridian_b = Transform::from_rotation(Quat::from_rotation_z(PI / 2.0));
    // Axis lines: Y is the pole axis, X and Z are the other two Bloch axes.
    let x_axis = Transform::from_rotation(Quat::from_rotation_z(PI / 2.0));
    let z_axis = Transform::from_rotation(Quat::from_rotation_x(PI / 2.0));
    let north = Transform::from_xyz(0.0, 1.0, 0.0);
    let south = Transform::from_xyz(0.0, -1.0, 0.0);

    for q in 0..n {
        let c = layout.centre_world(q, camera.rotation);
        commands.spawn(scene_part(&assets.shell, at, c));
        commands.spawn(scene_part(&assets.equator, at, c));
        commands.spawn(scene_part(&assets.meridian, meridian_a, c));
        commands.spawn(scene_part(&assets.meridian, meridian_b, c));
        commands.spawn(scene_part(&assets.axis, at, c));
        commands.spawn(scene_part(&assets.axis, x_axis, c));
        commands.spawn(scene_part(&assets.axis, z_axis, c));
        commands.spawn(scene_part(&assets.north, north, c));
        commands.spawn(scene_part(&assets.south, south, c));

        let arrow = |part: ArrowPart, piece: &Part| {
            (
                scene_part(piece, at, c),
                BlochArrow {
                    qubit: q,
                    part,
                    centre: c,
                },
            )
        };
        commands.spawn(arrow(ArrowPart::Shaft, &assets.shaft));
        commands.spawn(arrow(ArrowPart::Head, &assets.head));
        commands.spawn(arrow(ArrowPart::Dot, &assets.dot));
        commands.spawn(arrow(ArrowPart::GhostShaft, &assets.ghost_shaft));
        commands.spawn(arrow(ArrowPart::GhostHead, &assets.ghost_head));
    }
}

// ---------------------------------------------------------------------------------------------
// UI builders
// ---------------------------------------------------------------------------------------------

/// Replaces the alpha of a colour.
fn fade(c: Color, alpha: f32) -> Color {
    let c = c.to_srgba();
    Color::srgba(c.red, c.green, c.blue, alpha)
}

/// One line of per-qubit statistics. The tag is magenta when the qubit is entangled.
fn qubit_line(
    q: usize,
    p_one: f64,
    purity: f64,
    mono: &Handle<Font>,
    size: f32,
) -> impl Bundle + use<> {
    let (tag_color, tag_text) = if is_entangled(purity) {
        (MAGENTA, qubit_tag(purity))
    } else {
        (TEXT_DIM, qubit_tag(purity))
    };
    // Pad the summary to a fixed width so that the tags line up in a column.
    let summary = format!("{:<18}", qubit_summary(q, p_one));
    (
        Node {
            column_gap: px(0),
            ..default()
        },
        children![
            (text(summary, mono, size, TEXT), TextLayout::no_wrap()),
            (text(tag_text, mono, size, tag_color), TextLayout::no_wrap()),
        ],
    )
}

/// What one probability column shows.
struct BarSpec {
    index: usize,
    n: usize,
    /// Height of the bar area, and whether the labels are phone-sized.
    chart_h: f32,
    phone: bool,
    prob: f64,
    arg: f64,
    target: Option<f64>,
    height: f32,
    count: Option<usize>,
    outline: Color,
}

/// One column of the chart: optional shot count, the bar with its goal marker, ket and percentage.
fn bar_column(spec: BarSpec, mono: Handle<Font>) -> impl Bundle + use<> {
    let size = label_size(spec.n, spec.phone);
    let color = if spec.prob < 0.001 {
        WIRE
    } else {
        phase_color(spec.arg)
    };
    let count = spec.count.map_or_else(String::new, |c| format!("×{c}"));
    let (target_frac, target_vis) = match spec.target {
        Some(t) => (bar_fraction(t), Visibility::Inherited),
        None => (0.0, Visibility::Hidden),
    };
    (
        BarColumn { index: spec.index },
        Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            min_width: px(0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(3),
            ..default()
        },
        Outline {
            width: px(2),
            offset: px(1),
            color: spec.outline,
        },
        children![
            (text(count, &mono, size, GOLD), TextLayout::no_wrap()),
            (
                Node {
                    width: percent(100),
                    height: px(spec.chart_h),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::End,
                    ..default()
                },
                children![
                    (
                        Bar { index: spec.index },
                        Node {
                            width: percent(100),
                            height: px(spec.height * spec.chart_h),
                            ..default()
                        },
                        BackgroundColor(color),
                    ),
                    (
                        Node {
                            position_type: PositionType::Absolute,
                            bottom: px(target_frac * spec.chart_h),
                            left: px(0),
                            width: percent(100),
                            height: px(2),
                            ..default()
                        },
                        BackgroundColor(GREEN),
                        target_vis,
                    ),
                ],
            ),
            (
                text(ket_label(spec.index, spec.n), &mono, size, TEXT),
                TextLayout::no_wrap()
            ),
            (
                text(percent_label(spec.prob, spec.n), &mono, size, TEXT_DIM),
                TextLayout::no_wrap()
            ),
        ],
    )
}

/// Rebuilds every session-dependent section inside `container`.
fn build_dynamic(
    commands: &mut Commands,
    container: Entity,
    session: &Session,
    state: &VizState,
    fonts: &Fonts,
) {
    let cur = session.current_state();
    let n = cur.n_qubits();
    let probs = cur.probabilities();
    let amps: Vec<Complex> = cur.amplitudes().to_vec();
    let target = session.target_state();
    let target_probs: Option<Vec<f64>> = target.as_ref().map(StateVector::probabilities);
    let fidelity = target.as_ref().map(|t| session.final_state().fidelity(t));
    let shots = session.shots.as_ref();
    let measured = session.last_measurement;
    let metrics = state.metrics;
    let phone = metrics.is_phone();
    // Body text: 13 on the desktop, 14 (the phone minimum) on phones.
    let small = metrics.pick(13.0, 14.0);
    let body = metrics.pick(12.0, 14.0);
    let square = metrics.pick(12.0, 16.0);
    let legend_label = metrics.pick(10.0, 14.0);

    commands
        .entity(container)
        .despawn_children()
        .with_children(|p| {
            for q in 0..n {
                p.spawn(qubit_line(
                    q,
                    cur.prob_one(q),
                    cur.purity(q),
                    &fonts.mono,
                    body,
                ));
            }

            p.spawn(text(
                "MEASUREMENT PROBABILITIES",
                &fonts.bold,
                small,
                ACCENT,
            ));
            p.spawn(Node {
                width: percent(100),
                column_gap: px(bar_gap(n)),
                ..default()
            })
            .with_children(|row| {
                for i in 0..probs.len() {
                    let outline_alpha = if measured == Some(i) {
                        state.flash
                    } else {
                        0.0
                    };
                    let spec = BarSpec {
                        index: i,
                        n,
                        chart_h: metrics.chart_h(),
                        phone,
                        prob: probs[i],
                        arg: relative_arg(&amps, i),
                        target: target_probs.as_ref().map(|t| t[i]),
                        height: state.bar_now.get(i).copied().unwrap_or(0.0),
                        count: shots.and_then(|s| s.get(i).copied()),
                        outline: fade(GOLD, outline_alpha),
                    };
                    row.spawn(bar_column(spec, fonts.mono.clone()));
                }
            });

            // Phase legend: one continuous strip of squares, labels under squares 1, 3, 5 and 7.
            p.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(10),
                ..default()
            })
            .with_children(|row| {
                row.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2),
                    ..default()
                })
                .with_children(|strip| {
                    strip
                        .spawn(Node {
                            flex_direction: FlexDirection::Row,
                            ..default()
                        })
                        .with_children(|squares| {
                            for k in 0..PHASE_SQUARES {
                                let arg = k as f64 * std::f64::consts::FRAC_PI_4;
                                squares.spawn((
                                    Node {
                                        width: px(square),
                                        height: px(square),
                                        flex_shrink: 0.0,
                                        ..default()
                                    },
                                    BackgroundColor(phase_color(arg)),
                                ));
                            }
                        });
                    strip
                        .spawn(Node {
                            flex_direction: FlexDirection::Row,
                            ..default()
                        })
                        .with_children(|labels| {
                            for k in 0..PHASE_SQUARES {
                                let label =
                                    PHASE_LABELS.iter().find(|(i, _)| *i == k).map(|(_, s)| *s);
                                labels
                                    .spawn(Node {
                                        width: px(square),
                                        flex_shrink: 0.0,
                                        justify_content: JustifyContent::Center,
                                        ..default()
                                    })
                                    .with_children(|cell| {
                                        if let Some(s) = label {
                                            cell.spawn((
                                                text(s, &fonts.mono, legend_label, TEXT_DIM),
                                                TextLayout::no_wrap(),
                                            ));
                                        }
                                    });
                            }
                        });
                });
                row.spawn(text(
                    "bar colour = phase",
                    &fonts.regular,
                    metrics.pick(11.0, 14.0),
                    TEXT_DIM,
                ));
            });

            p.spawn(text("STATE", &fonts.bold, small, ACCENT));
            p.spawn(text(format_state(&cur), &fonts.mono, body, TEXT));

            if let Some(counts) = shots {
                let total: usize = counts.iter().sum();
                p.spawn(text(format!("{total} shots"), &fonts.mono, body, TEXT_DIM));
            }
            if let Some(i) = measured {
                p.spawn(text(
                    format!("Measured: |{}⟩", basis_label(i, n)),
                    &fonts.bold,
                    small,
                    GOLD,
                ));
            }
            if let Some(f) = fidelity {
                let color = if is_matched(f) { GREEN } else { TEXT };
                p.spawn(text(match_text(f), &fonts.bold, small, color));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quantum::Gate;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// The state reached from |0> by the given gates, applied in order: `(gate, target, controls)`.
    fn state_of(n: usize, steps: &[(Gate, usize, &[usize])]) -> StateVector {
        let mut s = StateVector::zero(n);
        for &(gate, target, controls) in steps {
            s.apply_gate(gate, target, controls);
        }
        s
    }

    #[test]
    fn bloch_axes_map_to_bevy_axes() {
        assert_eq!(bloch_to_bevy([0.0, 0.0, 1.0]), Vec3::Y);
        assert_eq!(bloch_to_bevy([1.0, 0.0, 0.0]), Vec3::Z);
        assert_eq!(bloch_to_bevy([0.0, 1.0, 0.0]), Vec3::X);
        assert_eq!(bloch_to_bevy([0.0, 0.0, -1.0]), -Vec3::Y);
    }

    #[test]
    fn grid_shapes() {
        assert_eq!(grid_shape(1), (1, 1));
        assert_eq!(grid_shape(2), (2, 1));
        assert_eq!(grid_shape(3), (3, 1));
        assert_eq!(grid_shape(4), (2, 2));
    }

    #[test]
    fn layout_spheres_sit_in_their_cells_and_fit_the_column() {
        for n in 1..=4 {
            let layout = BlochLayout::for_qubits(n);
            let size = layout.size();
            assert!(size.x <= COLUMN_INNER_W + 1e-3);
            for i in 0..n {
                let c = layout.centre_px(i);
                let r = layout.sphere_px / 2.0;
                // The sphere is inside the block, above the label strip, and inside its own cell.
                assert!(c.x - r >= 0.0 && c.x + r <= size.x, "n={n} i={i}");
                assert!(c.y - r >= 0.0, "n={n} i={i}");
                assert!(c.y + r <= size.y - LABEL_ROOM + 1e-3, "n={n} i={i}");
                let cell_x = (i % layout.cols) as f32 * layout.cell_w();
                assert!(c.x > cell_x && c.x < cell_x + layout.cell_w());
            }
        }
    }

    #[test]
    fn phone_layouts_fit_their_column() {
        for (width, landscape) in [(380.0, false), (370.0, true)] {
            for n in 1..=4 {
                let layout = BlochLayout::for_phone(n, width, landscape);
                let size = layout.size();
                assert!(size.x <= width + 1e-3, "n={n} landscape={landscape}");
                assert!(layout.sphere_px >= 40.0 && layout.sphere_px <= 110.0);
                // Upright phones put every sphere in one row, as the spec asks.
                if !landscape {
                    assert_eq!((layout.cols, layout.rows), (n, 1));
                }
                // Each sphere sits in its own cell, with its label room below it.
                for i in 0..n {
                    let c = layout.centre_px(i);
                    assert!(c.x - layout.sphere_px / 2.0 >= -1e-3);
                    assert!(c.x + layout.sphere_px / 2.0 <= size.x + 1e-3);
                }
                let (tw, th) = layout.texture_size();
                assert_eq!(tw as f32, 2.0 * size.x);
                assert_eq!(th as f32, 2.0 * size.y);
            }
        }
        // Sideways, four qubits form a 2x2 grid.
        let four = BlochLayout::for_phone(4, 370.0, true);
        assert_eq!((four.cols, four.rows), (2, 2));
    }

    #[test]
    fn four_qubit_layout_is_a_two_by_two_grid() {
        let layout = BlochLayout::for_qubits(4);
        assert_eq!((layout.cols, layout.rows), (2, 2));
        let centres: Vec<Vec2> = (0..4).map(|i| layout.centre_px(i)).collect();
        // Qubit 0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right, all distinct.
        assert!(centres[0].x < centres[1].x && centres[0].y == centres[1].y);
        assert!(centres[0].x == centres[2].x && centres[0].y < centres[2].y);
        assert!(centres[3].x > centres[2].x && centres[3].y > centres[1].y);
        // Its texture is exactly twice the displayed size, so the aspect ratios match.
        let (tw, th) = layout.texture_size();
        let size = layout.size();
        assert_eq!(tw as f32, 2.0 * size.x);
        assert_eq!(th as f32, 2.0 * size.y);
    }

    #[test]
    fn spheres_project_to_their_layout_positions() {
        for n in 1..=4 {
            let layout = BlochLayout::for_qubits(n);
            let camera = camera_transform();
            let view = camera.rotation;
            let size = layout.size();
            for i in 0..n {
                let w = layout.centre_world(i, view);
                // In camera space the sphere centre lies on the view plane, at the layout position.
                let local = view.inverse() * w;
                assert!(local.z.abs() < 1e-4);
                let px = Vec2::new(
                    local.x * layout.px_per_unit() + size.x / 2.0,
                    size.y / 2.0 - local.y * layout.px_per_unit(),
                );
                assert!((px - layout.centre_px(i)).length() < 1e-2, "n={n} i={i}");
            }
        }
    }

    #[test]
    fn arrow_tip_lands_on_vector() {
        for v in [Vec3::Y, Vec3::new(0.6, 0.0, 0.8), Vec3::new(-0.3, 0.4, 0.2)] {
            let pose = arrow_pose(v);
            assert!(!pose.short);
            let dir = v.normalize();
            let head_half = pose.head.scale.y * HEAD_LEN / 2.0;
            let tip = pose.head.translation + dir * head_half;
            assert!((tip - v).length() < 1e-4, "tip {tip:?} vs {v:?}");
            // The shaft ends where the head begins.
            let shaft_end = pose.shaft.translation + dir * pose.shaft.scale.y / 2.0;
            let head_base = pose.head.translation - dir * head_half;
            assert!((shaft_end - head_base).length() < 1e-4);
        }
    }

    #[test]
    fn short_arrows_keep_a_positive_shaft_and_tip_on_the_vector() {
        for len in [0.05_f32, 0.1, 0.2, 0.5, 1.0] {
            let v = Vec3::new(0.6, 0.0, 0.8) * len;
            let pose = arrow_pose(v);
            assert!(!pose.short, "len {len}");
            let dir = v.normalize();
            let head_half = pose.head.scale.y * HEAD_LEN / 2.0;
            let tip = pose.head.translation + dir * head_half;
            assert!((tip - v).length() < 1e-5, "len {len}: tip {tip:?} vs {v:?}");
            let scales = [
                pose.shaft.scale.x,
                pose.shaft.scale.y,
                pose.shaft.scale.z,
                pose.head.scale.x,
                pose.head.scale.y,
                pose.head.scale.z,
            ];
            for s in scales {
                assert!(s.is_finite() && s > 0.0, "len {len}: scales {scales:?}");
            }
        }
    }

    #[test]
    fn relative_phase_ignores_global_phase() {
        // Y|0> = i|1> and X|0> = |1> differ only by a global factor i.
        let x = [Complex::ZERO, Complex::ONE];
        let y = [Complex::ZERO, Complex::I];
        assert!(close(relative_arg(&x, 1) as f32, 0.0));
        assert!(close(relative_arg(&y, 1) as f32, 0.0));
        assert!(close(
            phase_hue(relative_arg(&x, 1)),
            phase_hue(relative_arg(&y, 1))
        ));
    }

    #[test]
    fn relative_phase_of_minus_state_is_pi_on_one() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        // |-> = (|0> - |1>) / sqrt(2).
        let minus = [Complex::new(h, 0.0), Complex::new(-h, 0.0)];
        assert!(close(relative_arg(&minus, 0) as f32, 0.0));
        assert!(close(relative_arg(&minus, 1).abs() as f32, PI));
    }

    #[test]
    fn zero_length_arrow_is_a_dot() {
        assert!(arrow_pose(Vec3::ZERO).short);
        assert!(arrow_pose(Vec3::new(0.001, 0.0, 0.0)).short);
        assert!(!arrow_pose(Vec3::new(0.5, 0.0, 0.0)).short);
    }

    #[test]
    fn blend_hits_both_ends_and_keeps_length_between() {
        let a = Vec3::X;
        let b = Vec3::Y * 0.5;
        assert!((blend_towards(a, b, 0.0) - a).length() < 1e-5);
        assert!((blend_towards(a, b, 1.0) - b).length() < 1e-5);
        let mid = blend_towards(a, b, 0.5);
        assert!(close(mid.length(), 0.75));
        assert!(close(
            mid.normalize().dot(Vec3::new(1.0, 1.0, 0.0).normalize()),
            1.0
        ));
    }

    #[test]
    fn step_moves_most_of_the_way_in_a_quarter_second() {
        let start = Vec3::X;
        let target = Vec3::Y;
        let after = step_towards(start, target, 0.25);
        // After 0.25 s, the arrow is within a few percent of its target.
        assert!(after.angle_between(target) < 0.1);
        assert_eq!(step_towards(start, target, 0.0), start);
    }

    #[test]
    fn phase_zero_is_accent_hue() {
        assert!(close(phase_hue(0.0), 200.0));
        assert!(close(phase_hue(std::f64::consts::FRAC_PI_2), 290.0));
        assert!(close(phase_hue(-std::f64::consts::FRAC_PI_2), 110.0));
        assert!(close(phase_hue(std::f64::consts::PI), 20.0));
    }

    #[test]
    fn tiny_probabilities_are_baseline_stubs() {
        assert!(close(bar_fraction(0.0), BASELINE_FRAC));
        assert!(close(bar_fraction(0.0005), BASELINE_FRAC));
        assert!(close(bar_fraction(0.5), 0.5));
        assert!(close(bar_fraction(1.0), 1.0));
    }

    #[test]
    fn qubit_line_text_and_tag() {
        assert_eq!(qubit_summary(0, 0.5), "q0   P(1) = 50%");
        assert_eq!(qubit_summary(1, 1.0), "q1   P(1) = 100%");
        assert_eq!(qubit_tag(1.0), "pure");
        assert_eq!(qubit_tag(0.5), "entangled");
        assert!(is_entangled(0.5));
        assert!(!is_entangled(0.99));
        assert!(!is_entangled(1.0));
    }

    #[test]
    fn match_text_and_threshold() {
        assert_eq!(match_text(0.87), "match with goal: 87%");
        assert!(is_matched(0.9995));
        assert!(!is_matched(0.999));
    }

    #[test]
    fn basis_state_is_printed_with_coefficient_one() {
        assert_eq!(format_state(&StateVector::zero(1)), "1.00|0⟩");
        assert_eq!(format_state(&StateVector::zero(2)), "1.00|00⟩");
    }

    #[test]
    fn plus_and_minus_states() {
        let plus = state_of(1, &[(Gate::H, 0, &[])]);
        assert_eq!(format_state(&plus), "0.71|0⟩ + 0.71|1⟩");
        let minus = state_of(1, &[(Gate::H, 0, &[]), (Gate::Z, 0, &[])]);
        assert_eq!(format_state(&minus), "0.71|0⟩ − 0.71|1⟩");
    }

    #[test]
    fn plus_i_state_has_an_imaginary_coefficient() {
        let plus_i = state_of(1, &[(Gate::H, 0, &[]), (Gate::S, 0, &[])]);
        assert_eq!(format_state(&plus_i), "0.71|0⟩ + 0.71i|1⟩");
    }

    #[test]
    fn bell_state() {
        let bell = state_of(2, &[(Gate::H, 0, &[]), (Gate::X, 1, &[0])]);
        assert_eq!(format_state(&bell), "0.71|00⟩ + 0.71|11⟩");
    }

    #[test]
    fn global_phase_is_removed() {
        // Y|0> = i|1>: the global factor i is removed, leaving 1.00|1>.
        let y = state_of(1, &[(Gate::Y, 0, &[])]);
        assert_eq!(format_state(&y), "1.00|1⟩");
    }

    #[test]
    fn complex_coefficients_and_signs() {
        assert_eq!(
            format_term(Complex::new(0.5, 0.5), 1, 1, true),
            "(0.50+0.50i)|1⟩"
        );
        assert_eq!(
            format_term(Complex::new(0.5, -0.5), 1, 1, false),
            " + (0.50−0.50i)|1⟩"
        );
        assert_eq!(
            format_term(Complex::new(-0.5, 0.0), 0, 1, false),
            " − 0.50|0⟩"
        );
        assert_eq!(
            format_term(Complex::new(0.0, -0.71), 1, 1, false),
            " − 0.71i|1⟩"
        );
    }

    #[test]
    fn ket_and_percent_labels_by_register_size() {
        assert_eq!(ket_label(1, 2), "|01⟩");
        assert_eq!(ket_label(5, 3), "101");
        assert_eq!(ket_label(5, 4), "0101");
        assert_eq!(percent_label(0.5, 2), "50%");
        assert_eq!(percent_label(0.5, 4), "50");
        assert!(label_size(1, false) > label_size(2, false));
        assert!(label_size(2, false) > label_size(3, false));
        assert!(label_size(3, false) > label_size(4, false));
        // Phones keep 14 px labels up to three qubits: the eight states of three qubits included.
        assert_eq!(label_size(3, true), 14.0);
        assert!(label_size(4, true) < 14.0);
    }
}
