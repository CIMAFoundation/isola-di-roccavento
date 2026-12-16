//! The session camera: a miniature seen from above, never lost; and the click
//! on the map that chooses a hex (`Session::click`).
//!
//! Drag to pan (Shift-drag or right-drag to turn), wheel or pinch to zoom,
//! Home for the starting view. On a touch screen: one finger pans, two pinch,
//! twist and pan, and two sliding up or down together tilt the view. A press and release that barely moved is a
//! click, not a drag. While the fire runs the camera follows it, until a hand
//! takes the map.

use bevy::ecs::system::SystemParam;
use bevy::input::gestures::{PinchGesture, RotationGesture};
use bevy::input::mouse::{MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use scenario::Pos;

use super::{Session, Phase, Subject};
use rocca::Game;
use crate::camera::OrbitCamera;
use crate::sim::Sim;

const MIN_PITCH: f32 = -1.30;
const MAX_PITCH: f32 = -0.55;
const MAX_YAW: f32 = 1.75;
/// The opening's shots look from low, almost level: the miniature seen as
/// from a helicopter (the player's own camera stops at `MAX_PITCH`).
const INTRO_MAX_PITCH: f32 = -0.14;
const INTRO_WIDE_PITCH: f32 = -0.42;
const MIN_DIST: f32 = 90.0;
const MAX_DIST: f32 = 12000.0;
const PAN_RADIUS_M: f32 = 2500.0;
const SCENIC_RADIUS_M: f32 = 6000.0;
/// The least the eye keeps above the relief, and above what lies between it
/// and what it looks at.
const EYE_CLEARANCE_M: f32 = 45.0;
/// A change of shot that moves the focus farther than this is a cut.
const CUT_M: f32 = 1500.0;
const CUT_OUT_S: f32 = 0.5;
const CUT_IN_S: f32 = 0.7;
/// A press that moved less than this (logical px) is a click.
const CLICK_PX: f32 = 6.0;
// A tiny offset from vertical keeps look_at's up vector well-defined.
const NADIR_PITCH: f32 = -std::f32::consts::FRAC_PI_2 + 0.001;

fn mobile_opening(camera: &Camera, sim: &Sim, home: Vec3, distance: f32) -> (Vec3, f32) {
    let Some((mid, span)) = fire_extent(sim) else { return (home, distance) };
    let aspect = camera.logical_viewport_size().map_or(1.0, |s| s.x / s.y.max(1.0));
    let focus = Vec3::new(mid.x, home.y, mid.y);
    (focus, (span * 2.8 / aspect.min(1.0)).clamp(distance * 0.65, MAX_DIST))
}

/// The places the frame has to hold: every home and where the fire started.
fn frame_points(game: &Game) -> Vec<Pos> {
    let mut pts: Vec<Pos> = game.scn.population.households.iter().map(|h| Pos::from(h.pos)).collect();
    pts.push(game.case.ignition());
    pts
}

/// What the camera looks at: the middle of the homes and the fire.
fn home_focus(sim: &Sim) -> Vec3 {
    if let Some((x, y)) = shot_focus() {
        let p = Pos { x, y };
        return crate::frame::to_bevy(p, sim.scn.terrain.height_at(p));
    }
    let pts = frame_points(sim);
    let (x0, x1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
    let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    let p = Pos { x: (x0 + x1) * 0.5, y: (y0 + y1) * 0.5 };
    crate::frame::to_bevy(p, sim.scn.terrain.height_at(p))
}

/// Where the camera stands for a focus, yaw, pitch and distance.
fn eye(focus: Vec3, yaw: f32, pitch: f32, distance: f32) -> Transform {
    let dir = Vec3::new(yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
    Transform::from_translation(focus + dir * distance).looking_at(focus, Vec3::Y)
}

/// The closest distance at which every home lands in the part of the screen
/// the interface leaves free: below the top band with room for a chip over
/// it, above the button and the panels. `None` until the camera has a size.
fn fit_distance(camera: &Camera, sim: &Sim, focus: Vec3, yaw: f32, pitch: f32) -> Option<f32> {
    let size = camera.logical_viewport_size()?;
    let pts: Vec<Vec3> = frame_points(sim).into_iter().map(|p| crate::frame::to_bevy(p, sim.scn.terrain.height_at(p))).collect();
    let fits = |d: f32| {
        let gt = GlobalTransform::from(eye(focus, yaw, pitch, d));
        pts.iter().all(|p| {
            camera.world_to_viewport(&gt, *p).is_ok_and(|s| {
                s.x >= 0.08 * size.x && s.x <= 0.92 * size.x && s.y >= 0.18 * size.y && s.y <= 0.80 * size.y
            })
        })
    };
    // Not projected yet (first frames): every test would fail; wait. The
    // probe stands well past the near plane (on the web up to 50 m,
    // `camera::web_near_plane`): 1 m ahead it never projected, and the
    // opening never began.
    camera.world_to_viewport(&GlobalTransform::default(), Vec3::NEG_Z * 1000.0).ok()?;
    let (mut lo, mut hi) = (MIN_DIST * 4.0, MAX_DIST);
    if !fits(hi) {
        return Some(hi);
    }
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if fits(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(hi)
}

/// The home view: the yaw (within ±50°) that brings the districts closest,
/// and that distance. The territory's places lie on a diagonal; turned, they
/// use the width of the screen.
fn fit_view(camera: &Camera, sim: &Sim, focus: Vec3, pitch: f32) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None;
    for k in -6..=6 {
        let yaw = k as f32 * 0.15;
        let d = fit_distance(camera, sim, focus, yaw, pitch)?;
        if best.is_none_or(|(_, b)| d < b * 0.97) {
            best = Some((yaw, d));
        }
    }
    best
}

#[derive(Default)]
pub struct Drag {
    left: bool,
    right: bool,
    middle: bool,
    /// How far the left press has moved, logical px.
    moved: f32,
    touch_id: Option<u64>,
    touch_map: bool,
    touch_moved: f32,
    multi: bool,
    pair: Option<(u64, u64, Vec2, Vec2)>,
    /// What a two-finger gesture does, decided once it has moved enough:
    /// `Some(true)` tilts (both fingers slide up or down together),
    /// `Some(false)` pinches, twists and pans.
    tilt: Option<bool>,
    /// How far the two fingers have moved since they came down, logical px.
    pair_moved: (Vec2, Vec2),
}

/// Two fingers moved by `da` and `db` (logical px), `sep` apart: a tilt when
/// both slide mostly vertically the same way, the fingers side by side.
fn two_finger_tilt(da: Vec2, db: Vec2, sep: Vec2) -> bool {
    let vertical = |d: Vec2| d.y.abs() > 2.0 * d.x.abs();
    vertical(da) && vertical(db) && da.y.signum() == db.y.signum() && sep.x.abs() > sep.y.abs()
}

/// Two-finger motion needed before deciding between tilt and pinch.
const TILT_DECIDE_PX: f32 = 12.0;

#[derive(SystemParam)]
pub struct ViewInput<'w, 's> {
    buttons: Res<'w, ButtonInput<MouseButton>>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    motion: MessageReader<'w, 's, MouseMotion>,
    wheel: MessageReader<'w, 's, MouseWheel>,
    pinch: MessageReader<'w, 's, PinchGesture>,
    rotation: MessageReader<'w, 's, RotationGesture>,
    touches: Res<'w, Touches>,
}

fn pan(orbit: &mut OrbitCamera, delta: Vec2, viewport_height: f32) {
    let scale = orbit.distance * 0.83 / viewport_height.max(1.0);
    let rot = Quat::from_rotation_y(orbit.yaw);
    let tilt = orbit.pitch.sin().abs().max(0.3);
    orbit.focus += rot * Vec3::new(-delta.x, 0.0, -delta.y / tilt) * scale;
}

#[derive(Default)]
pub struct PhotoCamera {
    flying: bool,
    floating_orbit: bool,
    yaw: f32,
    pitch: f32,
}

impl PhotoCamera {
    fn start_flight(&mut self, forward: Vec3) {
        self.flying = true;
        self.yaw = (-forward.x).atan2(-forward.z);
        self.pitch = forward.y.asin().clamp(NADIR_PITCH, -NADIR_PITCH);
    }

    fn rotation(&self) -> Quat {
        Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0)
    }

    fn orbit_from_eye(&mut self, orbit: &mut OrbitCamera, eye: Vec3) {
        self.flying = false;
        self.floating_orbit = true;
        orbit.yaw = self.yaw;
        orbit.pitch = self.pitch;
        orbit.focus = eye + self.rotation() * Vec3::NEG_Z * orbit.distance;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn camera(
    mut session: ResMut<Session>,
    sim: Res<Sim>,
    focus: Res<crate::ui::UiFocus>,
    padview: Res<crate::pad::PadView>,
    mut input: ViewInput,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut query: Query<(&mut OrbitCamera, &mut Transform, &mut Camera, &GlobalTransform, Option<&mut bevy::post_process::dof::DepthOfField>)>,
    time: Res<Time>,
    mut drag: Local<Drag>,
    mut settled: Local<Option<(String, u64)>>,
    mut home_view: Local<Option<(f32, f32)>>,
    mut refit: Local<(Option<UVec2>, u8)>,
    mut last_cursor: Local<Option<Vec2>>,
    mut tracked: Local<Option<(Vec2, f32)>>,
    mut smooth_h: Local<Option<(f32, f32)>>,
    (mut was_intro, mut photo_camera): (Local<bool>, Local<PhotoCamera>),
) {
    input.motion.clear();
    let cursor = windows.single().ok().and_then(|w| w.cursor_position());
    let delta = match (cursor, *last_cursor) {
        (Some(c), Some(l)) => c - l,
        _ => Vec2::ZERO,
    };
    *last_cursor = cursor;
    let shift = input.keys.pressed(KeyCode::ShiftLeft) || input.keys.pressed(KeyCode::ShiftRight);
    let mut scroll = 0.0;
    for event in input.wheel.read() {
        match event.unit {
            MouseScrollUnit::Line => scroll += event.y,
            MouseScrollUnit::Pixel => scroll += event.y / 50.0,
        }
    }
    let pinch: f32 = input.pinch.read().map(|e| e.0).sum();
    let rotation: f32 = input.rotation.read().map(|e| e.0).sum();
    let buttons = &input.buttons;
    let Ok((mut orbit, mut tf, mut camera, gt, mut dof)) = query.single_mut() else { return };
    // The map is drawn left of the side bar, framed in what can be seen.
    if let Ok(w) = windows.single() {
        // the bar is in egui points: the interface's size (`display`) is between them and the window's pixels
        let side = (session.side_w * super::display::zoom() * w.scale_factor()).round() as u32;
        let full = UVec2::new(w.physical_width(), w.physical_height());
        let size = UVec2::new(full.x.saturating_sub(side).max(1), full.y.max(1));
        if refit.0 != Some(size) {
            if let Some(old) = refit.0 {
                // Keep a comparable area visible after rotating a phone. A
                // portrait viewport otherwise crops the landscape framing.
                let old_aspect = old.x as f32 / old.y.max(1) as f32;
                let aspect = size.x as f32 / size.y.max(1) as f32;
                orbit.distance *= old_aspect.min(1.0) / aspect.min(1.0);
                *drag = Drag::default();
                if session.dragging.is_some() { session.clear_selection(); }
            }
            refit.0 = Some(size);
            refit.1 = 2;
            camera.viewport = (size != full).then(|| bevy::camera::Viewport { physical_position: UVec2::ZERO, physical_size: size, ..default() });
        }
    }
    let camera = &*camera;
    let photo = session.photo.is_some();
    let home = home_focus(&sim);
    let mobile_web = cfg!(target_arch = "wasm32") && windows.single().is_ok_and(|w| w.width() < 1000.0 || w.height() < 600.0);
    let scene_pitch = if mobile_web { NADIR_PITCH } else { -0.80 };

    let window = windows.single().ok();
    let touch_frame = input.touches.iter().next().is_some()
        || input.touches.iter_just_released().next().is_some()
        || input.touches.iter_just_canceled().next().is_some();
    let over_map = !touch_frame && window.is_some_and(|w| w.focused) && !focus.pointer && window.and_then(|w| crate::pick::cursor_position(camera, w)).is_some();
    if buttons.just_pressed(MouseButton::Left) {
        drag.left = over_map;
        drag.moved = 0.0;
    }
    if buttons.just_pressed(MouseButton::Right) {
        drag.right = over_map;
    }
    if buttons.just_pressed(MouseButton::Middle) {
        drag.middle = over_map;
    }
    if drag.left {
        drag.moved += delta.length();
    }
    // a click: pressed and released on the map, barely moved
    if buttons.just_released(MouseButton::Left) && drag.left && drag.moved < CLICK_PX && !shift {
        session.click = window.and_then(|w| crate::pick::cursor_ground(&sim.scn, camera, gt, w));
    }
    drag.left &= buttons.pressed(MouseButton::Left) && window.is_some_and(|w| w.focused);
    drag.right &= buttons.pressed(MouseButton::Right) && window.is_some_and(|w| w.focused);
    drag.middle &= buttons.pressed(MouseButton::Middle) && window.is_some_and(|w| w.focused);

    if session.photo.as_ref().is_some_and(|p| p.fly_camera) {
        let starting = !photo_camera.flying;
        if starting {
            photo_camera.start_flight(*tf.forward());
        }
        let previous_eye = tf.translation;
        let previous_aim = (photo_camera.yaw, photo_camera.pitch);
        let dt = time.delta_secs().min(0.1);
        let keyboard = !focus.keyboard && window.is_some_and(|w| w.focused);
        let axis = |positive, negative| {
            f32::from(keyboard && input.keys.pressed(positive))
                - f32::from(keyboard && input.keys.pressed(negative))
        };
        let direction = Vec3::new(
            padview.pan.x + axis(KeyCode::KeyD, KeyCode::KeyA),
            padview.zoom + axis(KeyCode::KeyE, KeyCode::KeyQ),
            -padview.pan.y + axis(KeyCode::KeyS, KeyCode::KeyW),
        ).clamp_length_max(1.0);
        let touch_delta = if focus.pointer {
            Vec2::ZERO
        } else {
            input.touches.iter().next().map_or(Vec2::ZERO, |touch| touch.delta())
        };
        let look = if drag.right || drag.left && drag.moved >= CLICK_PX {
            delta
        } else {
            touch_delta
        };
        let yaw = padview.look.x + axis(KeyCode::ArrowRight, KeyCode::ArrowLeft);
        let pitch = padview.look.y + axis(KeyCode::ArrowUp, KeyCode::ArrowDown);
        photo_camera.yaw -= yaw * 1.6 * dt + look.x * 0.005;
        photo_camera.pitch = (photo_camera.pitch + pitch * 0.9 * dt - look.y * 0.004)
            .clamp(NADIR_PITCH, -NADIR_PITCH);
        tf.rotation = photo_camera.rotation();

        // Move at a useful pace both near the ground and from high above it.
        let terrain = &sim.scn.terrain;
        let ground = |point| terrain.height_at(crate::frame::to_world(point));
        let height = tf.translation.y - ground(tf.translation);
        let speed = (height * 0.75).clamp(20.0, 2_500.0);
        tf.translation += Quat::from_rotation_y(photo_camera.yaw) * direction * (speed * dt);
        if over_map {
            let forward = *tf.forward();
            tf.translation += forward * (scroll.clamp(-6.0, 6.0) + pinch * 8.0) * speed * 0.1;
        }
        tf.translation.y = tf.translation.y.max(ground(tf.translation) + 4.0);
        let eye = tf.translation;
        let forward = *tf.forward();
        let moved = eye != previous_eye || (photo_camera.yaw, photo_camera.pitch) != previous_aim;
        if starting || moved {
            if let Some(point) = crate::pick::ray_ground(&sim.scn, eye, forward) {
                orbit.distance = eye.distance(crate::frame::to_bevy(point, terrain.height_at(point)))
                    .clamp(20.0, MAX_DIST);
            }
        }
        orbit.focus = eye + forward * orbit.distance;
        return;
    }
    if photo_camera.flying && photo {
        photo_camera.orbit_from_eye(&mut orbit, tf.translation);
        tf.rotation = photo_camera.rotation();
        return;
    }
    if !photo {
        *photo_camera = PhotoCamera::default();
    }

    let dragging = (drag.left && drag.moved >= CLICK_PX) || drag.right || drag.middle;
    let touched = input.touches.iter_just_pressed().next().is_some()
        || input.touches.iter().any(|t| t.delta() != Vec2::ZERO)
        || delta.length_squared() > 0.0 && dragging
        || padview.active()
        || over_map && (scroll != 0.0 || pinch != 0.0 || rotation != 0.0);
    if touched {
        session.follow = false;
        session.shot = None;
    }

    let height = camera.logical_viewport_size().map_or(1000.0, |s| s.y);
    if (drag.left && drag.moved >= CLICK_PX && !shift) || drag.middle {
        pan(&mut orbit, delta, height);
    }
    if padview.active() {
        let dt = time.delta_secs().min(0.1);
        pan(&mut orbit, Vec2::new(-padview.pan.x, padview.pan.y) * 700.0 * dt, height);
        orbit.distance *= (-padview.zoom * 1.2 * dt).exp();
        orbit.yaw += padview.look.x * 1.6 * dt;
        orbit.pitch += padview.look.y * 0.9 * dt;
    }
    if drag.right || (drag.left && shift) {
        orbit.yaw -= delta.x * 0.005;
        orbit.pitch -= delta.y * 0.004;
    }
    // Capture the owner at touch-down. Crossing a badge while panning must
    // not steal the gesture; starting on a cone must never pan the map.
    let active: Vec<_> = input.touches.iter().collect();
    if drag.touch_id.is_none() {
        if let Some(t) = input.touches.iter_just_pressed().next() {
            drag.touch_id = Some(t.id());
            drag.touch_map = !focus.pointer && crate::pick::window_to_viewport(camera, t.position()).is_some();
            drag.touch_moved = 0.0;
            drag.multi = false;
        }
    }
    if active.len() >= 2 { drag.multi = true; }
    // `focus` is the interface's word from the last frame: at touch-down a
    // finger has no pointer yet, so a press on a team's badge first looks like
    // the map's. Until the gesture has moved the map, the interface can take
    // it back (2026-11-03: dragging a badge used to pan the map with it).
    if drag.touch_map && focus.pointer && drag.touch_moved < CLICK_PX && drag.tilt.is_none() && !drag.multi {
        drag.touch_map = false;
    }
    let pressed_now = |id: u64| input.touches.just_pressed(id);
    if drag.touch_map {
        match active.as_slice() {
            [t] if !drag.multi => {
                drag.touch_moved = drag.touch_moved.max(t.distance().length());
                // not on the frame it comes down: the interface has not seen it yet
                if drag.touch_moved >= CLICK_PX && !pressed_now(t.id()) { pan(&mut orbit, t.delta(), height); }
                drag.pair = None;
            }
            [a, b] => {
                // Stable ordering avoids a 180-degree jump when the touch map reorders.
                let (a, b) = if a.id() < b.id() { (a, b) } else { (b, a) };
                if let Some((ia, ib, pa, pb)) = drag.pair {
                    if (ia, ib) == (a.id(), b.id()) {
                        let (da, db) = (a.position() - pa, b.position() - pb);
                        drag.pair_moved.0 += da;
                        drag.pair_moved.1 += db;
                        let (ma, mb) = drag.pair_moved;
                        if drag.tilt.is_none() && ma.length().max(mb.length()) >= TILT_DECIDE_PX {
                            drag.tilt = Some(two_finger_tilt(ma, mb, b.position() - a.position()));
                        }
                        let before = pb - pa;
                        let now = b.position() - a.position();
                        match drag.tilt {
                            // fingers up: the view tips towards the horizon, as the right drag does
                            Some(true) => orbit.pitch -= (da.y + db.y) * 0.5 * 0.006,
                            Some(false) if before.length() > 8.0 && now.length() > 8.0 => {
                                orbit.distance *= before.length() / now.length();
                                orbit.yaw -= before.perp_dot(now).atan2(before.dot(now));
                                pan(&mut orbit, (a.position() + b.position() - pa - pb) * 0.5, height);
                            }
                            _ => {}
                        }
                    } else {
                        drag.tilt = None;
                        drag.pair_moved = (Vec2::ZERO, Vec2::ZERO);
                    }
                } else {
                    drag.tilt = None;
                    drag.pair_moved = (Vec2::ZERO, Vec2::ZERO);
                }
                drag.pair = Some((a.id(), b.id(), a.position(), b.position()));
            }
            _ => { drag.pair = None; }
        }
        for t in input.touches.iter_just_released() {
            if Some(t.id()) == drag.touch_id && !drag.multi && drag.touch_moved.max(t.distance().length()) < CLICK_PX && !focus.pointer {
                session.click = crate::pick::window_to_viewport(camera, t.position())
                    .and_then(|p| camera.viewport_to_world(gt, p).ok())
                    .and_then(|ray| crate::pick::ray_ground(&sim.scn, ray.origin, *ray.direction));
            }
        }
    }
    if active.is_empty() {
        drag.touch_id = None;
        drag.touch_map = false;
        drag.pair = None;
        drag.tilt = None;
    }
    if session.zoom_steps != 0.0 {
        orbit.distance *= (-session.zoom_steps * 0.25).exp();
        session.zoom_steps = 0.0;
        session.follow = false;
        session.shot = None;
    }
    if over_map {
        orbit.yaw += rotation.to_radians();
        orbit.distance *= (-scroll.clamp(-6.0, 6.0) * 0.1 - pinch.clamp(-1.0, 1.0)).exp();
    }
    if session.dragging.is_some() && sim.paused() && session.drag_pan != Vec2::ZERO {
        session.follow = false;
        session.shot = None;
        // Opposite to finger-panning: approaching the right edge reveals
        // ground to the right. Use real time so holding still keeps moving.
        pan(&mut orbit, -session.drag_pan * 280.0 * time.delta_secs().min(0.1), height);
    }
    // a new game: settle on the home framing once
    let game_key = (sim.case.name.clone(), sim.generation.min(1));
    if settled.as_ref().map(|s| &s.0) != Some(&game_key.0) || sim.time_s() <= rocca::STEP_S && settled.as_ref().is_none_or(|s| s.1 == 0) {
        if let Some((yaw, d)) = fit_view(camera, &sim, home, scene_pitch) {
            *settled = Some(game_key);
            *tracked = None;
            *home_view = Some((yaw, d));
            orbit.focus = home;
            orbit.yaw = yaw;
            orbit.pitch = scene_pitch;
            orbit.distance = d * shot_zoom();
            if mobile_web {
                (orbit.focus, orbit.distance) = mobile_opening(camera, &sim, home, d);
                orbit.yaw = 0.0;
            }
        }
    }
    if refit.1 > 0 {
        refit.1 -= 1;
        if refit.1 == 0 {
            if let Some((yaw, d)) = fit_view(camera, &sim, home, scene_pitch) {
                *home_view = Some((yaw, d));
                if !photo && session.phase == Phase::Intro {
                    orbit.focus = home;
                    orbit.yaw = yaw;
                    orbit.pitch = scene_pitch;
                    orbit.distance = d * shot_zoom();
                }
            }
        }
    }
    // the tutorial's flight to what the step is about
    if let (Some(shot), Some((_, d))) = (session.shot, *home_view) {
        let dt = time.delta_secs().min(0.1);
        let goal = shot.at.map_or(home, |p| crate::frame::to_bevy(p, sim.scn.terrain.height_at(p)));
        let goal_d = (d * shot_zoom() * shot.zoom).clamp(MIN_DIST, MAX_DIST);
        let a = 1.0 - (-2.5 * dt).exp();
        orbit.focus = orbit.focus.lerp(goal, a);
        orbit.distance += (goal_d - orbit.distance) * a;
        if orbit.focus.distance(goal) < 8.0 && (orbit.distance / goal_d - 1.0).abs() < 0.02 {
            session.shot = None;
        }
    }
    // leaving the opening on a phone: back to the top-down framing, once; then
    // the player tilts and turns it as on a computer (2026-11-03)
    let left_intro = std::mem::replace(&mut *was_intro, session.phase == Phase::Intro) && session.phase != Phase::Intro;
    if mobile_web && left_intro {
        if let Some((_, d)) = *home_view {
            (orbit.focus, orbit.distance) = mobile_opening(camera, &sim, home, d);
            orbit.pitch = NADIR_PITCH;
            orbit.yaw = 0.0;
        }
    }
    // Behind the name screen: a director, not a follower. A shot lasts
    // `SHOT_S`; its subject is picked when it begins, from what the fire is
    // doing then, and the camera glides to it slowly.
    // The opening sequence (user, 2026-10-30): flying in from far out at sea,
    // low, facing the sunrise, fast and then slower, as a plane coming in, to
    // the island's wide shot; then the director.
    if let (false, Some(t), Some((_, d)), Phase::Intro) = (photo, session.opening, *home_view, session.phase) {
        let x = super::screens::opening_descent(t);
        orbit.focus = home;
        orbit.yaw = crate::sky::dawn_yaw() + 0.2 * (1.0 - x);
        // level for most of the way, so the rising sun is in the picture,
        // tipping down to the island only at the end
        let tip = ((x - 0.5) / 0.5).clamp(0.0, 1.0);
        orbit.pitch = -0.03 + (INTRO_WIDE_PITCH + 0.03) * tip * tip * (3.0 - 2.0 * tip);
        orbit.distance = d * (0.8 + 4.0 * (1.0 - x));
        *tracked = None;
        session.cut = None;
        session.after_opening = 0.0;
    }
    if !photo && session.phase == Phase::Intro && !session.frozen && !session.freecam && session.opening.is_none() {
        // just after the opening the director takes the camera over gently
        session.after_opening = (session.after_opening + time.delta_secs().min(0.1)).min(1e6);
        let soft = super::screens::handoff(session.after_opening);
        // and no cut to black while it does
        if soft < 1.0 {
            session.cut = None;
            session.fade = 0.0;
        }
        if let Some((yaw0, d)) = *home_view {
            let n = super::demo_shot(session.demo_t);
            let sites = scenic_sites(&sim);
            if session.demo_pick.0 != n {
                let pick = pick_shot(&sim, sites, n, session.demo_pick.1);
                session.demo_pick = (n, pick);
            }
            let on = |p: Pos| crate::frame::to_bevy(p, sim.scn.terrain.height_at(p));
            let front = fire_extent(&sim);
            let wide = |front: Option<(Vec2, f32)>| match front {
                Some((mid, span)) => (Vec3::new(mid.x, orbit.focus.y, mid.y), (span * 2.2).clamp(d * 0.4, d * 0.8), INTRO_WIDE_PITCH, 0.0),
                None => (home, d * 0.8, INTRO_WIDE_PITCH, 0.0),
            };
            let (goal, dist, pitch, sway) = match session.demo_pick.1 {
                Subject::Front => match front {
                    Some((mid, _)) => (Vec3::new(mid.x, orbit.focus.y, mid.y), d * 0.2, -0.30, 0.9),
                    None => wide(front),
                },
                Subject::District(i) if i < sim.districts.len() => (on(sim.districts[i].centre), d * 0.15, -0.24, -0.8),
                Subject::Crew(i) if i < sim.crews.units.len() => (on(sim.crews.units[i].pos), d * 0.1, -0.20, 1.0),
                Subject::Scenic(i) if i < sites.len() => {
                    let s = &sites[i];
                    let g = on(s.at);
                    (Vec3::new(g.x, g.y + s.lift, g.z), d * s.dist, s.pitch, s.sway)
                }
                _ => wide(front),
            };
            // the scenic places lie beyond the usual pan: out at sea, on the headlands
            let reach = if matches!(session.demo_pick.1, Subject::Scenic(_)) { SCENIC_RADIUS_M } else { PAN_RADIUS_M };
            let off = Vec2::new(goal.x - home.x, goal.z - home.z).clamp_length_max(reach);
            let goal = Vec3::new(home.x + off.x, goal.y, home.z + off.y);
            // the goal itself is smoothed (a crew moves in jumps), then the
            // camera eases to it: two slow stages, no sudden move
            let dt = time.delta_secs().min(0.1);
            let (g, gd) = tracked.get_or_insert((Vec2::new(goal.x, goal.z), dist));
            // a new subject far from where the camera is (or much nearer or
            // wider) is a cut, not a flight: fade out, jump, fade in
            if session.demo_pick.1 != session.cut_subject {
                session.cut_subject = session.demo_pick.1;
                let far = Vec2::new(goal.x - orbit.focus.x, goal.z - orbit.focus.z).length() > CUT_M || !(0.4..2.5).contains(&(dist / orbit.distance));
                if far && session.cut.is_none() && session.demo_t > 1.0 && soft >= 1.0 {
                    session.cut = Some((0.0, false));
                }
            }
            let mut hold = false;
            if let Some((t, jumped)) = session.cut {
                let t = t + dt;
                hold = t < CUT_OUT_S;
                let jump = !jumped && !hold;
                if jump {
                    *g = Vec2::new(goal.x, goal.z);
                    *gd = dist;
                    orbit.focus = Vec3::new(goal.x, goal.y, goal.z);
                    orbit.distance = dist;
                    orbit.yaw = yaw0 + sway * 0.5;
                    orbit.pitch = pitch;
                }
                session.fade = if hold { t / CUT_OUT_S } else { 1.0 - (t - CUT_OUT_S) / CUT_IN_S };
                session.cut = (t < CUT_OUT_S + CUT_IN_S).then_some((t, jumped || jump));
                if session.cut.is_none() {
                    session.fade = 0.0;
                }
            }
            let s = 1.0 - (-0.9 * dt).exp();
            let a = (1.0 - (-0.5 * dt).exp()) * soft;
            if !hold {
                *g += (Vec2::new(goal.x, goal.z) - *g) * s;
                *gd += (dist - *gd) * s;
                orbit.focus = orbit.focus.lerp(Vec3::new(g.x, goal.y, g.y), a);
                orbit.distance += (*gd - orbit.distance) * a;
            }
            // a slow drift of the heading around the shot's own, so the
            // picture is never still
            // like a helicopter circling: the heading keeps turning, slowly,
            // around the shot's own, and the pitch breathes a little
            let yaw = yaw0 + sway * 0.5 + 0.5 * (session.demo_t * 0.12).sin();
            orbit.yaw += (yaw - orbit.yaw) * (1.0 - (-0.35 * dt).exp()) * soft;
            let pitch = pitch + 0.03 * (session.demo_t * 0.23).sin();
            orbit.pitch += (pitch - orbit.pitch) * a;
        }
    }
    if session.phase != Phase::Intro || session.frozen || session.freecam {
        session.cut = None;
        session.fade = 0.0;
    }
    // the fire runs: follow it, slowly
    if !photo && session.follow && session.shot.is_none() && matches!(session.phase, Phase::Tutorial | Phase::Gioco) {
        if let (Some((_, d)), Some((mid, span))) = (*home_view, fire_extent(&sim)) {
            let dt = time.delta_secs().min(0.1);
            let (t_mid, t_span) = tracked.get_or_insert((mid, span));
            let s = 1.0 - (-0.6 * dt).exp();
            *t_mid += (mid - *t_mid) * s;
            *t_span += (span - *t_span) * s;
            let goal_d = (*t_span * 2.8).clamp(d * 0.45, d);
            let goal = Vec3::new(t_mid.x, orbit.focus.y, t_mid.y);
            let a = 1.0 - (-1.2 * dt).exp();
            orbit.focus = orbit.focus.lerp(goal, a);
            orbit.distance += (goal_d - orbit.distance) * a;
        }
    }
    if input.keys.just_pressed(KeyCode::Home) {
        session.reset_view = true;
    }
    if session.reset_view {
        session.reset_view = false;
        session.follow = false;
        if let Some((yaw, d)) = *home_view {
            orbit.focus = home;
            orbit.yaw = yaw;
            orbit.pitch = scene_pitch;
            orbit.distance = d * shot_zoom();
        }
    }

    if photo {
        orbit.yaw = (orbit.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    } else {
        orbit.yaw = orbit.yaw.clamp(-MAX_YAW, MAX_YAW);
    }
    let freecam = photo || session.freecam && session.phase == Phase::Intro;
    // the opening looks level at the sunrise; the director's shots stay lower
    let max_pitch = if photo_camera.floating_orbit {
        -NADIR_PITCH
    } else if photo {
        0.0
    } else if session.opening.is_some() {
        -0.01
    } else if session.phase == Phase::Intro && !session.frozen && !freecam {
        INTRO_MAX_PITCH
    } else {
        MAX_PITCH
    };
    // the phone's top-down start is steeper than the computer's steepest
    orbit.pitch = orbit.pitch.clamp(if mobile_web || photo { NADIR_PITCH } else { MIN_PITCH }, max_pitch);
    let min_dist = if photo { 20.0 } else { MIN_DIST * shot_zoom().min(1.0) };
    orbit.distance = orbit.distance.clamp(min_dist, MAX_DIST);
    let off = Vec2::new(orbit.focus.x - home.x, orbit.focus.z - home.z);
    let reach = if freecam { SCENIC_RADIUS_M } else { PAN_RADIUS_M };
    if !photo_camera.floating_orbit && off.length() > reach {
        let c = off.normalize() * reach;
        orbit.focus.x = home.x + c.x;
        orbit.focus.z = home.z + c.y;
    }
    let terrain = &sim.scn.terrain;
    // the intro flies low over the relief: the raw height under the focus and
    // under the eye wiggles with every ridge, so there both are averaged over
    // a wide ring and then eased in time (the eye never dips, it only rises
    // with the broad shape of the ground)
    let area = |p: Pos, r: f32| {
        let mut sum = terrain.height_at(p);
        let mut top = sum;
        for k in 0..8 {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            let h = terrain.height_at(Pos { x: p.x + r * a.cos(), y: p.y + r * a.sin() });
            sum += h;
            top = top.max(h);
        }
        (sum / 9.0, top)
    };
    // the focus rides the broad shape of the ground (a ring average, eased),
    // never the wiggle of every ridge
    let dt = time.delta_secs().min(0.1);
    let (fy, _) = area(crate::frame::to_world(orbit.focus), 300.0);
    let (sf, sg) = *smooth_h.get_or_insert((fy, 0.0));
    let sf = if session.phase == Phase::Intro && !session.frozen && !freecam {
        sf + (fy - sf) * (1.0 - (-1.0 * dt).exp())
    } else {
        terrain.height_at(crate::frame::to_world(orbit.focus))
    };
    if !photo_camera.floating_orbit {
        orbit.focus.y = sf;
    }
    let dir = Vec3::new(orbit.yaw.sin() * orbit.pitch.cos(), -orbit.pitch.sin(), orbit.yaw.cos() * orbit.pitch.cos());
    tf.translation = orbit.focus + dir * orbit.distance;
    if photo {
        // Allow low angles while keeping the eye above the terrain.
        let ground = terrain.height_at(crate::frame::to_world(tf.translation));
        tf.translation.y = tf.translation.y.max(ground + 4.0);
    } else {
        // How high the eye has to be so that it, and the sight line down to the
        // focus, clear the relief by `EYE_CLEARANCE_M`: the ground is read along
        // the line and around its points, and the need is eased, rising fast and
        // falling slowly, so a ridge passing under the camera lifts it smoothly.
        let eye = tf.translation;
        let mut need = f32::MIN;
        for i in 1..=16 {
            let t = i as f32 / 16.0;
            let p = orbit.focus.lerp(eye, t);
            let (mean, top) = area(crate::frame::to_world(p), 120.0 + 200.0 * t);
            let ground = mean.max(top - 20.0);
            // the line is at `focus.y + t * (eye.y - focus.y)` there
            let clearance = EYE_CLEARANCE_M * t.max(0.3);
            need = need.max(orbit.focus.y + (ground + clearance - orbit.focus.y) / t);
        }
        let sg = if sg == 0.0 || !need.is_finite() { need } else { sg };
        let rate = if need > sg { 5.0 } else { 0.8 };
        let sg = sg + (need - sg) * (1.0 - (-rate * dt).exp());
        *smooth_h = Some((sf, sg));
        tf.translation.y = tf.translation.y.max(sg);
    }
    tf.look_at(orbit.focus, Vec3::Y);
    // automation holds the view still (`playtest::camera`), placed exactly as
    // `snap::hold` places it: before and after pictures of two builds at the
    // same framing
    if let Some((p, distance, yaw, pitch)) = crate::playtest::camera() {
        session.cut = None;
        session.fade = 0.0;
        orbit.focus = crate::frame::to_bevy(p, terrain.height_at(p));
        (orbit.distance, orbit.yaw, orbit.pitch) = (distance.max(20.0), yaw, pitch.clamp(-1.553, -0.05));
        let dir = Vec3::new(orbit.yaw.sin() * orbit.pitch.cos(), -orbit.pitch.sin(), orbit.yaw.cos() * orbit.pitch.cos());
        tf.translation = orbit.focus + dir * orbit.distance;
        tf.translation.y = tf.translation.y.max(terrain.height_at(crate::frame::to_world(tf.translation)) + 4.0);
        tf.look_at(orbit.focus, Vec3::Y);
    }
    if let Some(dof) = dof.as_mut() {
        dof.focal_distance = tf.translation.distance(orbit.focus);
    }
}

/// What the follow camera frames: the burning front and the districts it
/// is near (a home within `NEAR_M` of it). Returns the middle (Bevy x, z)
/// and the widest extent in metres. `None` if nothing burns.
pub(super) fn fire_extent(sim: &Sim) -> Option<(Vec2, f32)> {
    // asked every frame by the camera, it changes only with the game state:
    // homes × fire points was a frame's 1 % in the browser (2026-11-01)
    type Extent = Option<(Vec2, f32)>;
    thread_local! { static LAST: std::cell::Cell<Option<(u64, Extent)>> = const { std::cell::Cell::new(None) }; }
    if let Some((generation, extent)) = LAST.get() {
        if generation == sim.generation {
            return extent;
        }
    }
    let extent = fire_extent_now(sim);
    LAST.set(Some((sim.generation, extent)));
    extent
}

fn fire_extent_now(sim: &Sim) -> Option<(Vec2, f32)> {
    const NEAR_M: f32 = 1500.0;
    let cells = sim.fire.active_cells();
    if cells.is_empty() {
        return None;
    }
    let step = (cells.len() / 400).max(1);
    let fire: Vec<Pos> = cells.iter().step_by(step).map(|&c| sim.scn.world.centre_of(c)).collect();
    let mut pts = fire.clone();
    for d in &sim.districts {
        let homes = d.households.iter().map(|&i| Pos::from(sim.scn.population.households[i].pos));
        let near = homes.clone().any(|h| fire.iter().any(|f| (f.x - h.x).powi(2) + (f.y - h.y).powi(2) < NEAR_M * NEAR_M));
        if near {
            pts.extend(homes);
        }
    }
    let v: Vec<Vec2> = pts.iter().map(|&p| { let b = crate::frame::to_bevy(p, 0.0); Vec2::new(b.x, b.z) }).collect();
    let (lo, hi) = v.iter().fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    Some(((lo + hi) * 0.5, (hi - lo).max_element().max(400.0)))
}

/// A scenic place the opening's camera flies over.
pub(super) struct Site {
    at: Pos,
    /// Metres above the ground (a sea stack's top, the tower's roof).
    lift: f32,
    /// Camera distance, as a share of the home view's.
    dist: f32,
    pitch: f32,
    sway: f32,
}

/// The island's sights from `island.json`: sea stacks, the headland tower,
/// the rocca on the summit, the port. None for a territory without them.
fn scenic_sites(sim: &Sim) -> &'static [Site] {
    static S: std::sync::OnceLock<Vec<Site>> = std::sync::OnceLock::new();
    S.get_or_init(|| {
        let path = sim.data.join("scenarios").join(sim.scn.id.as_str()).join("island.json");
        let Some(j) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else {
            return Vec::new();
        };
        let pos = |v: &serde_json::Value| Some(Pos { x: v[0].as_f64()? as f32, y: v[1].as_f64()? as f32 });
        let mut out = Vec::new();
        for (i, st) in j["stacks"].as_array().into_iter().flatten().enumerate() {
            if let Some(at) = pos(&st["pos"]) {
                let lift = st["height_m"].as_f64().unwrap_or(20.0) as f32 * 0.5;
                out.push(Site { at, lift, dist: 0.07, pitch: -0.10, sway: if i % 2 == 0 { 0.9 } else { -0.9 } });
            }
        }
        if let Some(at) = pos(&j["landmarks"]["torre"]["pos"]) {
            out.push(Site { at, lift: 20.0, dist: 0.08, pitch: -0.18, sway: -0.7 });
        }
        if let Some(at) = pos(&j["landmarks"]["rocca"]["pos"]) {
            out.push(Site { at, lift: 30.0, dist: 0.10, pitch: -0.22, sway: 0.8 });
        }
        if let Some(at) = pos(&j["port"]["tip"]) {
            out.push(Site { at, lift: 0.0, dist: 0.10, pitch: -0.20, sway: 0.6 });
        }
        out
    })
}

/// What the opening screen's shot `n` looks at: the whole front first, then,
/// in turn, the town the fire is nearest to, a crew working close to it and
/// the front close; a subject that is not there is skipped, and the one just
/// shown is not shown again. Every `SIGHT_EVERY`th shot is instead a sight of
/// the island (a sea stack, the tower, the rocca, the port), the one that is
/// farthest from the fire among those not shown lately.
fn pick_shot(sim: &Sim, sites: &[Site], n: usize, last: Subject) -> Subject {
    let cells = sim.fire.active_cells();
    if cells.is_empty() {
        return Subject::Wide;
    }
    let step = (cells.len() / 300).max(1);
    let fire: Vec<Pos> = cells.iter().step_by(step).map(|&c| sim.scn.world.centre_of(c)).collect();
    let gap = |p: Pos| fire.iter().map(|f| (f.x - p.x).hypot(f.y - p.y)).fold(f32::MAX, f32::min);
    if n % SIGHT_EVERY == SIGHT_EVERY - 1 && !sites.is_empty() {
        // the sights in turn, so each comes round; the tour starts with one far from the fire
        let mut far: Vec<(usize, f32)> = sites.iter().enumerate().map(|(i, s)| (i, gap(s.at))).collect();
        far.sort_by(|a, b| b.1.total_cmp(&a.1));
        let i = far[(n / SIGHT_EVERY) % far.len()].0;
        if Subject::Scenic(i) != last {
            return Subject::Scenic(i);
        }
    }
    // towns by how near the fire is, within what the eye can take in
    let mut towns: Vec<(usize, f32)> = sim.districts.iter().enumerate().map(|(i, d)| (i, gap(d.centre))).filter(|t| t.1 < 3000.0).collect();
    towns.sort_by(|a, b| a.1.total_cmp(&b.1));
    // ground crews close to the fire, not parked at the base
    let mut crews: Vec<(usize, f32)> = sim.crews.units.iter().enumerate().filter(|(_, u)| !u.kind.is_air()).map(|(i, u)| (i, gap(u.pos))).filter(|t| t.1 < 900.0).collect();
    crews.sort_by(|a, b| a.1.total_cmp(&b.1));
    let order = [0usize, 1, 2, 3, 0, 1, 2];
    for k in 0..order.len() {
        let want = order[(n + k) % order.len()];
        let subject = match want {
            0 => Some(Subject::Wide),
            1 => towns.iter().map(|t| Subject::District(t.0)).find(|s| *s != last),
            2 => crews.iter().map(|t| Subject::Crew(t.0)).find(|s| *s != last),
            _ => Some(Subject::Front),
        };
        if let Some(s) = subject.filter(|s| *s != last) {
            return s;
        }
    }
    Subject::Wide
}

/// One shot in this many is a sight of the island.
const SIGHT_EVERY: usize = 5;

fn shot_zoom() -> f32 {
    static Z: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *Z.get_or_init(|| std::env::var("ROCCA_SHOT_ZOOM").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0))
}

/// `ROCCA_SHOT_FOCUS=x,y` (world metres) for close-ups of a particular place.
fn shot_focus() -> Option<(f32, f32)> {
    static F: std::sync::OnceLock<Option<(f32, f32)>> = std::sync::OnceLock::new();
    *F.get_or_init(|| {
        let v = std::env::var("ROCCA_SHOT_FOCUS").ok()?;
        let (a, b) = v.split_once(',')?;
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    })
}

/// A render layer nothing is on: the scene is not drawn.
const CURTAIN_LAYER: usize = 27;

/// The opening's black, before the island (user, 2026-10-30: the island
/// showed for a second before the logo): the camera draws no scene and the
/// clear colour is black, so nothing shows while the interface, which draws
/// the logo and the fade, is still compiling. Runs after `sky::update_sky`,
/// which sets the clear colour every frame.
pub fn curtain(
    mut commands: Commands,
    session: Option<Res<Session>>,
    cams: Query<(Entity, Has<bevy::camera::visibility::RenderLayers>), With<crate::camera::OrbitCamera>>,
    mut clear: ResMut<ClearColor>,
) {
    let shut = session.is_some_and(|k| {
        k.photo.is_none() && k.phase == Phase::Intro && k.opening.is_some_and(|t| t < super::screens::ISLAND_S)
    });
    for (e, layered) in &cams {
        if shut && !layered {
            commands.entity(e).insert(bevy::camera::visibility::RenderLayers::layer(CURTAIN_LAYER));
        } else if !shut && layered {
            commands.entity(e).remove::<bevy::camera::visibility::RenderLayers>();
        }
    }
    if shut {
        clear.0 = Color::BLACK;
    }
}

#[cfg(test)]
mod photo_camera_tests {
    use super::*;

    #[test]
    fn orbit_and_flight_share_the_same_eye_and_aim() {
        let eye = Vec3::new(340.0, 84.0, -764.0);
        let mut photo = PhotoCamera::default();
        for (yaw, pitch) in [(0.8, -0.9), (-2.2, 0.42), (2.9, NADIR_PITCH)] {
            let rotation = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0);
            let forward = rotation * Vec3::NEG_Z;
            photo.start_flight(forward);
            assert!((photo.rotation() * Vec3::NEG_Z).abs_diff_eq(forward, 0.0001));

            let mut orbit = OrbitCamera { distance: 80.0, ..default() };
            photo.orbit_from_eye(&mut orbit, eye);
            assert!(!photo.flying);
            assert!(photo.floating_orbit);
            let view = super::eye(orbit.focus, orbit.yaw, orbit.pitch, orbit.distance);
            assert!(view.translation.abs_diff_eq(eye, 0.002));
            assert!((*view.forward()).abs_diff_eq(forward, 0.0001));
        }
    }
}
