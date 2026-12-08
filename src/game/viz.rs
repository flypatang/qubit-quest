//! The visualisation column on the Play screen: Bloch spheres and measurement probability bars.
//!
//! Both views are driven by [`Session`] (read only). The displayed quantum state is
//! `session.current_state()`, the goal is `session.target_state()`. Targets are recomputed only
//! when the session changes; the Bloch arrows and bar heights then animate towards them each frame.
//!
//! The Bloch spheres are rendered by a second `Camera3d` into an off-screen texture that an
//! `ImageNode` shows in the panel. Everything 3D lives on [`VIZ_LAYER`] so the main 2D camera never
//! draws it.
//!
//! Bloch coordinate mapping (see [`bloch_to_bevy`]): Bloch +z (`|0>`, north pole) is Bevy +Y (up),
//! Bloch +x (`|+>`) is Bevy +Z (towards the camera), Bloch +y (`|+i>`) is Bevy +X (to the right).

use super::theme::{ACCENT, GOLD, GREEN, MAGENTA, PANEL, TEXT, TEXT_DIM, WIRE, text};
use super::{Fonts, Screen, Session, VizRoot};
use crate::quantum::{Complex, StateVector, basis_label};
use bevy::{
    camera::{Camera, PerspectiveProjection, Projection, RenderTarget, visibility::RenderLayers},
    input::mouse::{MouseScrollUnit, MouseWheel},
    picking::hover::Hovered,
    prelude::*,
    render::render_resource::TextureFormat,
    ui::{ScrollPosition, widget::ImageNode},
};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Render layer of the Bloch scene. Only the spheres' camera and lights draw it.
const VIZ_LAYER: usize = 1;
/// World distance between neighbouring sphere centres.
const SPACING: f32 = 2.7;
/// Radius of a Bloch sphere in world units.
const SPHERE_R: f32 = 1.0;
/// Extra room around the sphere grid when framing the camera.
const MARGIN: f32 = 1.15;
/// Vertical field of view of the Bloch camera, radians.
const FOV_Y: f32 = 0.6;
/// Height in logical pixels of the bar chart.
const BAR_H: f32 = 150.0;
/// Bar fraction used for the dim stub of an (almost) zero probability.
const BASELINE_FRAC: f32 = 2.0 / BAR_H;
/// Arrows shorter than this are replaced by a glowing dot at the centre.
const ARROW_MIN: f32 = 0.02;
/// Length of an arrow head in world units.
const HEAD_LEN: f32 = 0.2;
/// How quickly animated values approach their targets, per second (about 0.25 s to settle).
const ANIM_RATE: f32 = 12.0;
/// How long the outline of a measured column stays bright, seconds.
const FLASH_SECS: f32 = 1.5;
const SHAFT_R: f32 = 0.035;
const HEAD_R: f32 = 0.09;
const GHOST_SHAFT_R: f32 = 0.012;
const GHOST_HEAD_R: f32 = 0.05;
const RING_R: f32 = 0.008;
const AXIS_R: f32 = 0.006;
const POLE_R: f32 = 0.08;
const DOT_R: f32 = 0.07;
/// Labels under the phase legend swatches: phases 0, π/2, π, 3π/2.
const PHASE_LABELS: [&str; 4] = ["0", "π/2", "π", "3π/2"];
/// Width in logical pixels of the bar chart, also the Bloch texture width.
const TEX_W: u32 = 320;

// ---------------------------------------------------------------------------------------------
// Pure maths (unit tested below)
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

/// The world-space centre of sphere `i` out of `n`, with the grid centred on the origin.
/// Qubit 0 is top-left; the grid lies in the z = 0 plane.
pub fn sphere_centre(i: usize, n: usize) -> Vec3 {
    let (cols, rows) = grid_shape(n);
    let (col, row) = (i % cols, i / cols);
    let x = (col as f32 - (cols as f32 - 1.0) / 2.0) * SPACING;
    let y = ((rows as f32 - 1.0) / 2.0 - row as f32) * SPACING;
    Vec3::new(x, y, 0.0)
}

/// Pixel size of the off-screen texture for `n` qubits.
pub fn texture_size(n: usize) -> (u32, u32) {
    if grid_shape(n).1 == 1 {
        (TEX_W, 150)
    } else {
        (TEX_W, 240)
    }
}

/// The Bloch camera: looks at the origin from slightly above and to the side, far enough that
/// the whole grid fits the texture of the given aspect ratio.
pub fn camera_transform(n: usize, aspect: f32) -> Transform {
    let (cols, rows) = grid_shape(n);
    let half_w = (cols as f32 - 1.0) * SPACING / 2.0 + SPHERE_R * MARGIN;
    let half_h = (rows as f32 - 1.0) * SPACING / 2.0 + SPHERE_R * MARGIN;
    let t = (FOV_Y / 2.0).tan();
    let dist = (half_h / t).max(half_w / (aspect * t));
    let eye = Vec3::new(0.35, 0.3, 1.0).normalize() * dist;
    Transform::from_translation(eye).looking_at(Vec3::ZERO, Vec3::Y)
}

/// Projects a world point through the Bloch camera to normalised texture coordinates in `0..=1`
/// (origin top-left), used to place the qubit labels over the spheres.
pub fn project_uv(point: Vec3, camera: &Transform, aspect: f32) -> Vec2 {
    let local = camera.to_matrix().inverse().transform_point3(point);
    let depth = -local.z;
    let t = (FOV_Y / 2.0).tan();
    let ndc = Vec2::new(local.x / depth / (t * aspect), local.y / depth / t);
    Vec2::new((ndc.x + 1.0) / 2.0, (1.0 - ndc.y) / 2.0)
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
    /// Head transform for the cone mesh, whose height is [`HEAD_LEN`].
    pub head: Transform,
    /// True when the vector is too short to draw: show only the centre dot.
    pub short: bool,
}

/// The pose of an arrow from the centre to `v`, so that the tip of the head is exactly at `v`.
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
    let shaft_len = (len - HEAD_LEN).max(0.0);
    ArrowPose {
        shaft: Transform {
            translation: dir * shaft_len / 2.0,
            rotation,
            scale: Vec3::new(1.0, shaft_len, 1.0),
        },
        head: Transform {
            translation: dir * (shaft_len + HEAD_LEN / 2.0),
            rotation,
            scale: Vec3::ONE,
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

/// The colour of a bar for an amplitude phase `arg` (radians).
pub fn phase_color(arg: f64) -> Color {
    Color::hsl(phase_hue(arg), 0.85, 0.6)
}

/// The fraction of [`BAR_H`] a bar of probability `p` fills. Tiny probabilities get a stub.
pub fn bar_fraction(p: f64) -> f32 {
    if p < 0.001 {
        BASELINE_FRAC
    } else {
        p.clamp(0.0, 1.0) as f32
    }
}

/// The per-qubit summary line, e.g. `q0  P(1) = 50%   purity 1.00`.
pub fn qubit_summary(q: usize, p_one: f64, purity: f64) -> String {
    format!("q{q}  P(1) = {:.0}%   purity {purity:.2}", p_one * 100.0)
}

/// Whether a single qubit's purity says it is entangled with the rest of the register.
pub fn is_entangled(purity: f64) -> bool {
    purity < 0.99
}

/// Whether the circuit's final state matches the goal closely enough to count as solved visually.
pub fn is_matched(fidelity: f64) -> bool {
    fidelity > 0.999
}

/// The goal-match line, e.g. `match with goal: 87%`.
pub fn match_text(fidelity: f64) -> String {
    format!("match with goal: {:.0}%", fidelity * 100.0)
}

/// Replaces the alpha of a colour.
fn fade(c: Color, alpha: f32) -> Color {
    let c = c.to_srgba();
    Color::srgba(c.red, c.green, c.blue, alpha)
}

/// The font size of the bar labels for `n` qubits, so that the columns fit the chart width.
fn label_size(n: usize) -> f32 {
    match n {
        0..=1 => 13.0,
        2 => 12.0,
        3 => 10.0,
        _ => 8.0,
    }
}

/// The ket label of a bar. With 16 columns there is no room for brackets.
fn ket_label(index: usize, n: usize) -> String {
    if n >= 4 {
        basis_label(index, n)
    } else {
        format!("|{}⟩", basis_label(index, n))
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
    fn new(session: &Session) -> Self {
        let snap = Snapshot::of(session);
        VizState {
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
        self.measured = session.last_measurement;
        if self.measured.is_some() {
            self.flash = 1.0;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Plugin and systems
// ---------------------------------------------------------------------------------------------

/// Plugin for the state visualisations. Fills [`VizRoot`] when the play screen opens.
pub struct VizPlugin;

impl Plugin for VizPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (spawn_viz, refresh_viz, animate_viz)
                .chain()
                .run_if(in_state(Screen::Play))
                .run_if(resource_exists::<Session>),
        )
        .add_systems(OnExit(Screen::Play), |mut commands: Commands| {
            commands.remove_resource::<VizState>();
        })
        .add_systems(Update, wheel_scroll);
    }
}

/// Builds the 3D scene and the UI of a freshly added [`VizRoot`].
fn spawn_viz(
    mut commands: Commands,
    roots: Query<Entity, Added<VizRoot>>,
    session: Option<Res<Session>>,
    fonts: Option<Res<Fonts>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let (Some(session), Some(fonts)) = (session, fonts) else {
        return;
    };
    for root in &roots {
        let n = session.current_state().n_qubits();
        let (tw, th) = texture_size(n);
        let aspect = tw as f32 / th as f32;
        let target = images.add(Image::new_target_texture(
            tw,
            th,
            TextureFormat::Rgba8Unorm,
            Some(TextureFormat::Rgba8UnormSrgb),
        ));
        let camera = camera_transform(n, aspect);
        spawn_scene(
            &mut commands,
            &mut meshes,
            &mut materials,
            (&target, &camera, aspect),
            n,
        );

        let labels: Vec<Vec2> = (0..n)
            .map(|q| project_uv(sphere_centre(q, n), &camera, aspect))
            .collect();
        // Pixels per world unit at the sphere plane, to hang each label just below its sphere.
        let px_per_unit = (th as f32 / 2.0) / (camera.translation.length() * (FOV_Y / 2.0).tan());
        let label_dy = px_per_unit * SPHERE_R + 3.0;

        let state = VizState::new(&session);
        let mut dynamic = Entity::PLACEHOLDER;
        let fonts_ref = &fonts;
        commands.entity(root).with_children(|p| {
            p.spawn((
                VizScroll,
                Hovered::default(),
                ScrollPosition::default(),
                Node {
                    width: percent(100),
                    flex_grow: 1.0,
                    min_height: px(0),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(10),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ))
            .with_children(|c| {
                c.spawn(text("QUBITS", &fonts_ref.bold, 13.0, ACCENT));
                c.spawn(Node {
                    width: percent(100),
                    height: px(th as f32),
                    flex_shrink: 0.0,
                    ..default()
                })
                .with_children(|b| {
                    b.spawn((
                        ImageNode::new(target.clone()),
                        Node {
                            width: percent(100),
                            height: percent(100),
                            ..default()
                        },
                    ));
                    for (q, uv) in labels.iter().enumerate() {
                        b.spawn(qubit_label(q, *uv, label_dy, &fonts_ref.bold));
                    }
                });
                dynamic = c
                    .spawn((
                        VizDynamic,
                        Node {
                            width: percent(100),
                            flex_direction: FlexDirection::Column,
                            row_gap: px(8),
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
        let height = px(state.bar_now[bar.index] * BAR_H);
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
        let max = ((computed.content_size() - computed.size()) * computed.inverse_scale_factor())
            .y
            .max(0.0);
        position.y = (position.y - dy).clamp(0.0, max);
    }
}

// ---------------------------------------------------------------------------------------------
// 3D scene
// ---------------------------------------------------------------------------------------------

/// A 3D mesh entity placed at `centre` plus its local transform, on the Bloch layer.
fn scene_part(
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
    local: Transform,
    centre: Vec3,
) -> impl Bundle + use<> {
    (
        Mesh3d(mesh),
        MeshMaterial3d(material),
        Transform {
            translation: local.translation + centre,
            ..local
        },
        RenderLayers::layer(VIZ_LAYER),
        DespawnOnExit(Screen::Play),
    )
}

/// Spawns the Bloch camera, its light, and every sphere part for `n` qubits.
fn spawn_scene(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    (target, camera, aspect): (&Handle<Image>, &Transform, f32),
    n: usize,
) {
    commands.spawn((
        Camera3d::default(),
        Camera {
            order: -1,
            clear_color: PANEL.into(),
            ..default()
        },
        RenderTarget::Image(target.clone().into()),
        Projection::Perspective(PerspectiveProjection {
            fov: FOV_Y,
            aspect_ratio: aspect,
            ..default()
        }),
        *camera,
        RenderLayers::layer(VIZ_LAYER),
        DespawnOnExit(Screen::Play),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 2500.0,
            ..default()
        },
        Transform::from_xyz(2.0, 4.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
        RenderLayers::layer(VIZ_LAYER),
        DespawnOnExit(Screen::Play),
    ));

    let shell = meshes.add(Sphere::new(SPHERE_R).mesh().uv(32, 18));
    let ring = meshes.add(Torus::new(SPHERE_R - RING_R, SPHERE_R + RING_R));
    let axis = meshes.add(Cylinder::new(AXIS_R, 2.2));
    let pole = meshes.add(Sphere::new(POLE_R).mesh().uv(12, 8));
    let shaft = meshes.add(Cylinder::new(SHAFT_R, 1.0));
    let head = meshes.add(Cone {
        radius: HEAD_R,
        height: HEAD_LEN,
    });
    let dot = meshes.add(Sphere::new(DOT_R).mesh().uv(12, 8));
    let ghost_shaft = meshes.add(Cylinder::new(GHOST_SHAFT_R, 1.0));
    let ghost_head = meshes.add(Cone {
        radius: GHOST_HEAD_R,
        height: HEAD_LEN,
    });

    let shell_mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.10, 0.20, 0.45, 0.22),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        ..default()
    });
    let line_mat = materials.add(StandardMaterial {
        base_color: TEXT_DIM,
        unlit: true,
        ..default()
    });
    let white_mat = materials.add(StandardMaterial {
        base_color: TEXT,
        unlit: true,
        ..default()
    });
    let grey_mat = materials.add(StandardMaterial {
        base_color: WIRE,
        unlit: true,
        ..default()
    });
    let arrow_mat = materials.add(StandardMaterial {
        base_color: GOLD,
        emissive: LinearRgba::new(1.0, 0.8, 0.3, 1.0),
        ..default()
    });
    let ghost_mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.02, 0.84, 0.63, 0.5),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });

    let at = Transform::IDENTITY;
    for q in 0..n {
        let c = sphere_centre(q, n);
        commands.spawn(scene_part(shell.clone(), shell_mat.clone(), at, c));
        commands.spawn(scene_part(ring.clone(), line_mat.clone(), at, c));
        let meridian_a = Transform::from_rotation(Quat::from_rotation_x(FRAC_PI_2));
        let meridian_b = Transform::from_rotation(Quat::from_rotation_z(FRAC_PI_2));
        commands.spawn(scene_part(ring.clone(), line_mat.clone(), meridian_a, c));
        commands.spawn(scene_part(ring.clone(), line_mat.clone(), meridian_b, c));
        // Axis lines: Y is the pole axis, X and Z are the other two Bloch axes.
        commands.spawn(scene_part(axis.clone(), line_mat.clone(), at, c));
        let x_axis = Transform::from_rotation(Quat::from_rotation_z(FRAC_PI_2));
        let z_axis = Transform::from_rotation(Quat::from_rotation_x(FRAC_PI_2));
        commands.spawn(scene_part(axis.clone(), line_mat.clone(), x_axis, c));
        commands.spawn(scene_part(axis.clone(), line_mat.clone(), z_axis, c));
        // Poles: |0> north (white), |1> south (grey).
        let north = Transform::from_xyz(0.0, SPHERE_R, 0.0);
        let south = Transform::from_xyz(0.0, -SPHERE_R, 0.0);
        commands.spawn(scene_part(pole.clone(), white_mat.clone(), north, c));
        commands.spawn(scene_part(pole.clone(), grey_mat.clone(), south, c));

        let arrow = |part: ArrowPart, mesh: &Handle<Mesh>, mat: &Handle<StandardMaterial>| {
            (
                scene_part(mesh.clone(), mat.clone(), at, c),
                BlochArrow {
                    qubit: q,
                    part,
                    centre: c,
                },
            )
        };
        commands.spawn(arrow(ArrowPart::Shaft, &shaft, &arrow_mat));
        commands.spawn(arrow(ArrowPart::Head, &head, &arrow_mat));
        commands.spawn(arrow(ArrowPart::Dot, &dot, &arrow_mat));
        commands.spawn(arrow(ArrowPart::GhostShaft, &ghost_shaft, &ghost_mat));
        commands.spawn(arrow(ArrowPart::GhostHead, &ghost_head, &ghost_mat));
    }
}

// ---------------------------------------------------------------------------------------------
// UI builders
// ---------------------------------------------------------------------------------------------

/// The `q0` label placed over the sphere at normalised texture position `uv`, hung just below it.
fn qubit_label(q: usize, uv: Vec2, dy: f32, font: &Handle<Font>) -> impl Bundle + use<> {
    (
        Node {
            position_type: PositionType::Absolute,
            left: percent(uv.x * 100.0),
            top: percent(uv.y * 100.0),
            width: px(32),
            margin: UiRect {
                left: px(-16),
                top: px(dy),
                ..default()
            },
            justify_content: JustifyContent::Center,
            ..default()
        },
        children![text(format!("q{q}"), font, 12.0, TEXT)],
    )
}

/// One line of per-qubit statistics; `entangled` is shown in magenta beside it.
fn qubit_line(q: usize, p_one: f64, purity: f64, mono: &Handle<Font>) -> impl Bundle + use<> {
    let tag = if is_entangled(purity) {
        "entangled"
    } else {
        ""
    };
    (
        Node {
            column_gap: px(8),
            ..default()
        },
        children![
            text(qubit_summary(q, p_one, purity), mono, 12.0, TEXT),
            text(tag, mono, 12.0, MAGENTA),
        ],
    )
}

/// What one probability column shows.
struct BarSpec {
    index: usize,
    n: usize,
    prob: f64,
    arg: f64,
    target: Option<f64>,
    height: f32,
    count: Option<usize>,
    outline: Color,
}

/// One column of the chart: optional shot count, the bar with its goal marker, ket and percentage.
fn bar_column(spec: BarSpec, mono: Handle<Font>) -> impl Bundle + use<> {
    let size = label_size(spec.n);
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
            text(count, &mono, size, GOLD),
            (
                Node {
                    width: percent(100),
                    height: px(BAR_H),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::End,
                    ..default()
                },
                children![
                    (
                        Bar { index: spec.index },
                        Node {
                            width: percent(100),
                            height: px(spec.height * BAR_H),
                            ..default()
                        },
                        BackgroundColor(color),
                    ),
                    (
                        Node {
                            position_type: PositionType::Absolute,
                            bottom: px(target_frac * BAR_H),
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
            text(ket_label(spec.index, spec.n), &mono, size, TEXT),
            text(format!("{:.0}%", spec.prob * 100.0), &mono, size, TEXT_DIM),
        ],
    )
}

/// One of the four legend groups: two swatches, the second one sits at the group label's phase.
fn phase_group(k: usize, mono: &Handle<Font>) -> impl Bundle + use<> {
    let swatch = |i: usize| {
        (
            Node {
                width: px(12),
                height: px(12),
                ..default()
            },
            BackgroundColor(phase_color(i as f64 * TAU as f64 / 8.0)),
        )
    };
    (
        Node {
            flex_grow: 1.0,
            flex_direction: FlexDirection::Column,
            row_gap: px(2),
            ..default()
        },
        children![
            (
                Node {
                    column_gap: px(2),
                    ..default()
                },
                children![swatch(2 * k), swatch(2 * k + 1)],
            ),
            text(PHASE_LABELS[k], mono, 10.0, TEXT_DIM),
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

    commands
        .entity(container)
        .despawn_children()
        .with_children(|p| {
            for q in 0..n {
                p.spawn(qubit_line(q, cur.prob_one(q), cur.purity(q), &fonts.mono));
            }

            p.spawn(text("MEASUREMENT PROBABILITIES", &fonts.bold, 13.0, ACCENT));
            p.spawn(Node {
                width: percent(100),
                column_gap: px(3),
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
                        prob: probs[i],
                        arg: amps[i].arg(),
                        target: target_probs.as_ref().map(|t| t[i]),
                        height: state.bar_now.get(i).copied().unwrap_or(0.0),
                        count: shots.and_then(|s| s.get(i).copied()),
                        outline: fade(GOLD, outline_alpha),
                    };
                    row.spawn(bar_column(spec, fonts.mono.clone()));
                }
            });

            p.spawn(Node {
                width: percent(100),
                flex_direction: FlexDirection::Row,
                ..default()
            })
            .with_children(|row| {
                for k in 0..PHASE_LABELS.len() {
                    row.spawn(phase_group(k, &fonts.mono));
                }
            });
            p.spawn(text("bar colour = phase", &fonts.regular, 11.0, TEXT_DIM));

            if let Some(counts) = shots {
                let total: usize = counts.iter().sum();
                p.spawn(text(format!("{total} shots"), &fonts.mono, 12.0, TEXT_DIM));
            }
            if let Some(i) = measured {
                p.spawn(text(
                    format!("Measured: |{}⟩", basis_label(i, n)),
                    &fonts.bold,
                    13.0,
                    GOLD,
                ));
            }
            if let Some(f) = fidelity {
                let color = if is_matched(f) { GREEN } else { TEXT };
                p.spawn(text(match_text(f), &fonts.bold, 13.0, color));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn bloch_axes_map_to_bevy_axes() {
        assert_eq!(bloch_to_bevy([0.0, 0.0, 1.0]), Vec3::Y);
        assert_eq!(bloch_to_bevy([1.0, 0.0, 0.0]), Vec3::Z);
        assert_eq!(bloch_to_bevy([0.0, 1.0, 0.0]), Vec3::X);
        assert_eq!(bloch_to_bevy([0.0, 0.0, -1.0]), -Vec3::Y);
    }

    #[test]
    fn grid_shapes_and_centres_are_symmetric() {
        assert_eq!(grid_shape(1), (1, 1));
        assert_eq!(grid_shape(2), (2, 1));
        assert_eq!(grid_shape(3), (3, 1));
        assert_eq!(grid_shape(4), (2, 2));
        assert_eq!(sphere_centre(0, 1), Vec3::ZERO);
        // Two spheres sit symmetrically left and right, qubit 0 on the left.
        assert!(close(sphere_centre(0, 2).x, -SPACING / 2.0));
        assert!(close(sphere_centre(1, 2).x, SPACING / 2.0));
        // Four spheres: qubit 0 top-left, qubit 3 bottom-right.
        assert!(close(sphere_centre(0, 4).y, SPACING / 2.0));
        assert!(close(sphere_centre(3, 4).y, -SPACING / 2.0));
        assert!(close(sphere_centre(3, 4).x, SPACING / 2.0));
        let total: f32 = (0..4).map(|q| sphere_centre(q, 4).x).sum();
        assert!(close(total, 0.0));
    }

    #[test]
    fn arrow_tip_lands_on_vector() {
        for v in [Vec3::Y, Vec3::new(0.6, 0.0, 0.8), Vec3::new(-0.3, 0.4, 0.2)] {
            let pose = arrow_pose(v);
            assert!(!pose.short);
            let dir = v.normalize();
            let tip = pose.head.translation + dir * HEAD_LEN / 2.0;
            assert!((tip - v).length() < 1e-4, "tip {tip:?} vs {v:?}");
            // The shaft ends where the head begins.
            let shaft_end = pose.shaft.translation + dir * pose.shaft.scale.y / 2.0;
            let head_base = pose.head.translation - dir * HEAD_LEN / 2.0;
            assert!((shaft_end - head_base).length() < 1e-4);
        }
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
    fn qubit_summary_and_entanglement_flag() {
        assert_eq!(qubit_summary(0, 0.5, 1.0), "q0  P(1) = 50%   purity 1.00");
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
    fn camera_looks_at_origin_and_projects_centre_to_middle() {
        for n in 1..=4 {
            let (tw, th) = texture_size(n);
            let aspect = tw as f32 / th as f32;
            let camera = camera_transform(n, aspect);
            let forward = camera.forward();
            assert!(forward.dot(-camera.translation.normalize()) > 0.999);
            let mid = project_uv(Vec3::ZERO, &camera, aspect);
            assert!((mid - Vec2::splat(0.5)).length() < 1e-4);
            for q in 0..n {
                let uv = project_uv(sphere_centre(q, n), &camera, aspect);
                assert!((0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y));
            }
        }
    }

    #[test]
    fn label_sizes_fit_the_columns() {
        assert!(label_size(1) > label_size(2));
        assert!(label_size(2) > label_size(3));
        assert!(label_size(3) > label_size(4));
        assert_eq!(ket_label(1, 2), "|01⟩");
        assert_eq!(ket_label(5, 4), "0101");
    }
}
