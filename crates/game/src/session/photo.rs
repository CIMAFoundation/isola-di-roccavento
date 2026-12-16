use std::ops::RangeInclusive;

use bevy::core_pipeline::core_3d::DEPTH_PREPASS_TEXTURE_SUPPORTED;
use bevy::post_process::dof::{DepthOfField, DepthOfFieldMode};
use bevy::prelude::*;
use bevy::render::view::{
    screenshot::{save_to_disk, Screenshot, ScreenshotCaptured},
    ColorGrading,
};
use bevy_egui::egui::{self, Align2, RichText};

use super::{ui, Session};
use crate::camera::OrbitCamera;
use crate::pad::PadView;
use crate::sky::{CLOUD_COVERAGE, HAZE_VISIBILITY_M};

const FOV: RangeInclusive<f32> = 15.0..=100.0;
const APERTURE: RangeInclusive<f32> = 1.2..=22.0;
const FOCUS: RangeInclusive<f32> = 1.0..=30_000.0;
const VISIBILITY: RangeInclusive<f32> = 2_000.0..=30_000.0;
const EXPOSURE: RangeInclusive<f32> = -4.0..=4.0;
const SATURATION: RangeInclusive<f32> = 0.0..=2.0;
const WARMTH: RangeInclusive<f32> = -1.0..=1.0;
const ROLL: RangeInclusive<f32> = -180.0..=180.0;

#[derive(Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Lens,
    Scene,
    Color,
    Framing,
}

impl Page {
    const ALL: [Self; 4] = [Self::Lens, Self::Scene, Self::Color, Self::Framing];

    fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Lens => rocca::tr!("Obiettivo"),
            Self::Scene => rocca::tr!("Ambiente"),
            Self::Color => rocca::tr!("Colore"),
            Self::Framing => rocca::tr!("Inquadratura"),
        }
    }
}

#[derive(Default, PartialEq)]
enum Shot {
    #[default]
    Idle,
    Requested,
    Capturing(Entity),
}

/// Temporary camera and weather settings. The incident keeps its own conditions.
pub struct PhotoMode {
    pub hour: Option<f32>,
    pub clouds: f32,
    pub haze_visibility_m: f32,
    pub fly_camera: bool,
    panel: bool,
    page: Page,
    fov_deg: Option<f32>,
    base_fov_deg: f32,
    dof: Option<DepthOfFieldMode>,
    aperture: f32,
    focus_m: Option<f32>,
    auto_focus_m: f32,
    ev: f32,
    saturation: f32,
    warmth: f32,
    roll_deg: f32,
    grid: bool,
    shot: Shot,
}

impl Default for PhotoMode {
    fn default() -> Self {
        Self {
            hour: None,
            clouds: CLOUD_COVERAGE,
            haze_visibility_m: HAZE_VISIBILITY_M,
            fly_camera: false,
            panel: true,
            page: Page::default(),
            fov_deg: None,
            base_fov_deg: PerspectiveProjection::default().fov.to_degrees(),
            dof: Some(DepthOfFieldMode::Gaussian),
            aperture: 4.0,
            focus_m: None,
            auto_focus_m: OrbitCamera::default().distance,
            ev: 0.0,
            saturation: 1.0,
            warmth: 0.0,
            roll_deg: 0.0,
            grid: false,
            shot: Shot::Idle,
        }
    }
}

impl PhotoMode {
    pub(crate) fn uses_dof(&self) -> bool {
        self.dof.is_some() && DEPTH_PREPASS_TEXTURE_SUPPORTED
    }

    fn reset(&mut self) {
        *self = Self {
            panel: self.panel,
            page: self.page,
            fly_camera: self.fly_camera,
            base_fov_deg: self.base_fov_deg,
            auto_focus_m: self.auto_focus_m,
            shot: std::mem::take(&mut self.shot),
            ..default()
        };
    }

    fn adjust(&mut self, pad: &PadView, dt: f32, scene_hour: f32) {
        if pad.photo_reset {
            self.reset();
        }
        if pad.photo_page {
            self.page = self.page.next();
            self.panel = true;
        }
        let Vec3 { x, y, z } = pad.photo_adjust * dt.min(0.1);
        let change = |value: &mut f32, delta: f32, range: RangeInclusive<f32>| {
            *value = (*value + delta).clamp(*range.start(), *range.end());
        };
        match self.page {
            Page::Lens => {
                if x != 0.0 {
                    change(self.fov_deg.get_or_insert(self.base_fov_deg), x * 35.0, FOV);
                }
                if pad.photo_start && DEPTH_PREPASS_TEXTURE_SUPPORTED {
                    self.dof = match self.dof {
                        None => Some(DepthOfFieldMode::Gaussian),
                        Some(DepthOfFieldMode::Gaussian) => Some(DepthOfFieldMode::Bokeh),
                        Some(DepthOfFieldMode::Bokeh) => None,
                    };
                }
                if self.uses_dof() {
                    if pad.photo_option {
                        self.focus_m = self.focus_m.is_none().then_some(self.auto_focus_m);
                    }
                    if y != 0.0 {
                        let focus = self.focus_m.get_or_insert(self.auto_focus_m);
                        *focus = (*focus * (y * 2.0).exp()).clamp(*FOCUS.start(), *FOCUS.end());
                    }
                    self.aperture =
                        (self.aperture * (z * 1.5).exp()).clamp(*APERTURE.start(), *APERTURE.end());
                }
            }
            Page::Scene => {
                if x != 0.0 {
                    self.hour = Some((self.hour.unwrap_or(scene_hour) + x * 2.0).rem_euclid(24.0));
                }
                change(&mut self.clouds, y * 0.45, 0.0..=1.0);
                change(&mut self.haze_visibility_m, -z * 8_000.0, VISIBILITY);
            }
            Page::Color => {
                change(&mut self.ev, x * 2.0, EXPOSURE);
                change(&mut self.saturation, y * 0.65, SATURATION);
                change(&mut self.warmth, z * 0.7, WARMTH);
            }
            Page::Framing => {
                if pad.photo_start {
                    self.fly_camera = !self.fly_camera;
                }
                change(&mut self.roll_deg, x * 65.0, ROLL);
                if pad.photo_option {
                    self.grid = !self.grid;
                }
            }
        }
    }

    fn request_shot(&mut self) {
        if self.shot == Shot::Idle {
            self.shot = Shot::Requested;
        }
    }

    fn lens(&self, base: Option<DepthOfField>) -> DepthOfField {
        let mut lens = base.unwrap_or(DepthOfField {
            mode: DepthOfFieldMode::Gaussian,
            focal_distance: self.auto_focus_m,
            sensor_height: 0.01866,
            aperture_f_stops: 0.012,
            max_circle_of_confusion_diameter: 48.0,
            max_depth: *FOCUS.end(),
        });
        lens.mode = self.dof.unwrap_or_default();
        lens.focal_distance = self.focus_m.unwrap_or(self.auto_focus_m);
        // Keep the apparent scale of the diorama. At f/4 this matches the
        // gameplay lens's blur over the island's kilometre-scale distances.
        lens.aperture_f_stops = self.aperture * 0.003;
        lens.max_depth = lens.max_depth.max(lens.focal_distance);
        lens
    }
}

pub(crate) struct CameraDefaults {
    entity: Entity,
    fov: f32,
    grading: ColorGrading,
    dof: Option<DepthOfField>,
}

/// Runs after the orbit controller and before Bevy builds the view projection.
pub(crate) fn apply_lens(
    mut commands: Commands,
    mut session: ResMut<Session>,
    mut saved: Local<Option<CameraDefaults>>,
    mut cameras: Query<(
        Entity,
        &OrbitCamera,
        &mut Projection,
        &mut Transform,
        &mut ColorGrading,
        Option<&mut DepthOfField>,
    )>,
) {
    if session.photo.is_none() && saved.is_none() {
        return;
    }
    let Ok((entity, orbit, mut projection, mut transform, mut grading, dof)) = cameras.single_mut()
    else {
        return;
    };
    let Projection::Perspective(projection) = &mut *projection else {
        return;
    };
    let focus_distance = transform.translation.distance(orbit.focus);
    if let Some(photo) = &mut session.photo {
        if saved.as_ref().is_none_or(|base| base.entity != entity) {
            *saved = Some(CameraDefaults {
                entity,
                fov: projection.fov,
                grading: grading.clone(),
                dof: dof.as_deref().copied(),
            });
        }
        let base = saved.as_ref().unwrap();
        photo.base_fov_deg = base.fov.to_degrees();
        photo.auto_focus_m = focus_distance.clamp(*FOCUS.start(), *FOCUS.end());
        projection.fov = photo.fov_deg.map_or(base.fov, f32::to_radians);
        transform.rotate_local_z(photo.roll_deg.to_radians());
        let mut look = base.grading.clone();
        look.global.exposure += photo.ev;
        look.global.post_saturation *= photo.saturation;
        look.global.temperature += photo.warmth * 0.04;
        grading.set_if_neq(look);
        if photo.uses_dof() {
            let lens = photo.lens(base.dof);
            if let Some(mut dof) = dof {
                *dof = lens;
            } else {
                commands.entity(entity).insert(lens);
            }
        } else if dof.is_some() {
            commands.entity(entity).remove::<DepthOfField>();
        }
    } else if let Some(base) = saved.take().filter(|base| base.entity == entity) {
        projection.fov = base.fov;
        grading.set_if_neq(base.grading);
        if let Some(mut lens) = base.dof {
            lens.focal_distance = focus_distance;
            commands.entity(entity).insert(lens);
        } else if dof.is_some() {
            commands.entity(entity).remove::<DepthOfField>();
        }
    }
}

/// A request arrives from the previous UI pass. The panel and grid stay hidden
/// while the renderer captures the next frame.
pub(crate) fn capture(
    mut commands: Commands,
    mut session: ResMut<Session>,
    window: Query<(), With<bevy::window::PrimaryWindow>>,
) {
    let Some(photo) = &mut session.photo else {
        return;
    };
    if photo.shot != Shot::Requested || window.single().is_err() {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    #[cfg(target_arch = "wasm32")]
    let stamp = js_sys::Date::now() as u128;
    let path = format!("roccavento-{stamp}.png");
    let shot = commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path))
        .observe(|shot: On<ScreenshotCaptured>, mut session: ResMut<Session>| {
            if let Some(photo) = &mut session.photo {
                if photo.shot == Shot::Capturing(shot.entity) {
                    photo.shot = Shot::Idle;
                }
            }
        })
        .id();
    photo.shot = Shot::Capturing(shot);
}

pub(super) fn draw(
    ctx: &egui::Context,
    session: &mut Session,
    keys: &ButtonInput<KeyCode>,
    pad: &PadView,
    dt: f32,
    connected: bool,
    scene_hour: f32,
) -> bool {
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let first_pass = ctx.current_pass_index() == 0;
    let toggle = first_pass && ctrl && shift && keys.just_pressed(KeyCode::KeyV);
    if session.photo.is_some() {
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if toggle || escape {
            session.photo = None;
            session.click = None;
            return false;
        }
    } else if toggle && !ctx.egui_wants_keyboard_input() && !super::snap::active() {
        session.photo = Some(PhotoMode::default());
        session.dragging = None;
        session.shot = None;
        session.cut = None;
        session.fade = 0.0;
    }

    let Some(photo) = &mut session.photo else {
        return false;
    };
    session.side_w = 0.0;
    session.click = None;

    if first_pass {
        let keyboard = !ctx.egui_wants_keyboard_input();
        if pad.photo_hide || keyboard && keys.just_pressed(KeyCode::KeyH) {
            photo.panel = !photo.panel;
        }
        if pad.photo_capture || keyboard && keys.just_pressed(KeyCode::KeyP) {
            photo.request_shot();
        }
        if photo.shot == Shot::Idle {
            photo.adjust(pad, dt, scene_hour);
            if keyboard && keys.just_pressed(KeyCode::KeyC) {
                photo.fly_camera = !photo.fly_camera;
            }
        }
    }
    if photo.shot != Shot::Idle || !photo.panel {
        return true;
    }
    if photo.grid {
        draw_grid(ctx);
    }
    egui::Area::new(egui::Id::new("photo_mode"))
        .anchor(Align2::LEFT_BOTTOM, [12.0, -12.0])
        .show(ctx, |ui| {
            ui::card(ui::AMBER).show(ui, |ui| {
                ui.set_max_width((ctx.viewport_rect().width() - 60.0).clamp(170.0, 360.0));
                ui.label(
                    RichText::new(rocca::tr!("Modalità foto"))
                        .strong()
                        .color(ui::AMBER),
                );
                ui.horizontal_wrapped(|ui| {
                    for page in Page::ALL {
                        ui.selectable_value(&mut photo.page, page, page.label());
                    }
                });
                page_controls(ui, photo, connected, scene_hour);
                ui.horizontal_wrapped(|ui| {
                    let shot = if connected { "R3" } else { "P" };
                    if ui
                        .button(format!("{} · {shot}", rocca::tr!("Scatta")))
                        .clicked()
                    {
                        photo.request_shot();
                    }
                    let reset = if connected { "X · " } else { "" };
                    if ui
                        .button(format!("{reset}{}", rocca::tr!("Ripristina")))
                        .clicked()
                    {
                        photo.reset();
                    }
                });
                if connected {
                    let (move_label, trigger_label) = if photo.fly_camera {
                        (rocca::tr!("Vola"), rocca::tr!("Quota"))
                    } else {
                        (rocca::tr!("muovi la mappa"), rocca::tr!("zoom"))
                    };
                    ui.label(format!(
                        "L · {move_label}    R · {}    LT/RT · {trigger_label}",
                        rocca::tr!("ruota e inclina"),
                    ));
                    ui.label(format!(
                        "Y · {}    A · {}    B · {}",
                        photo.page.next().label(),
                        rocca::tr!("Pannello"),
                        rocca::tr!("Chiudi")
                    ));
                } else {
                    ui.label(format!(
                        "H · {}    Esc · {}",
                        rocca::tr!("Pannello"),
                        rocca::tr!("Chiudi")
                    ));
                }
            });
        });
    true
}

fn page_controls(ui: &mut egui::Ui, photo: &mut PhotoMode, connected: bool, scene_hour: f32) {
    let label = |text: &str, buttons: &str| {
        if connected {
            format!("{text}  {buttons}")
        } else {
            text.to_string()
        }
    };
    match photo.page {
        Page::Lens => {
            let mut fov = photo.fov_deg.unwrap_or(photo.base_fov_deg);
            if ui
                .add(
                    egui::Slider::new(&mut fov, FOV)
                        .fixed_decimals(0)
                        .suffix("°")
                        .text(label("FOV", "←/→")),
                )
                .changed()
            {
                photo.fov_deg = Some(fov);
            }
            if DEPTH_PREPASS_TEXTURE_SUPPORTED {
                let mut blur = photo.dof.is_some();
                if ui
                    .checkbox(&mut blur, label(rocca::tr!("Sfocatura"), "Start"))
                    .changed()
                {
                    photo.dof = blur.then_some(DepthOfFieldMode::Gaussian);
                }
                ui.add_enabled_ui(blur, |ui| {
                    let mut bokeh = photo.dof == Some(DepthOfFieldMode::Bokeh);
                    if ui.checkbox(&mut bokeh, "Bokeh").changed() {
                        photo.dof = Some(if bokeh {
                            DepthOfFieldMode::Bokeh
                        } else {
                            DepthOfFieldMode::Gaussian
                        });
                    }
                });
            }
            ui.add_enabled_ui(photo.uses_dof(), |ui| {
                ui.add(
                    egui::Slider::new(&mut photo.aperture, APERTURE)
                        .logarithmic(true)
                        .fixed_decimals(1)
                        .prefix("f/")
                        .text(label(rocca::tr!("Apertura"), "LB/RB")),
                );
                let mut focus = photo.focus_m.unwrap_or(photo.auto_focus_m);
                if ui
                    .add(
                        egui::Slider::new(&mut focus, FOCUS)
                            .logarithmic(true)
                            .fixed_decimals(0)
                            .suffix(" m")
                            .text(label(rocca::tr!("Messa a fuoco"), "↑/↓")),
                    )
                    .changed()
                {
                    photo.focus_m = Some(focus);
                }
                let mut auto = photo.focus_m.is_none();
                if ui.checkbox(&mut auto, label("AF", "L3")).changed() {
                    photo.focus_m = (!auto).then_some(focus);
                }
            });
            if !DEPTH_PREPASS_TEXTURE_SUPPORTED {
                ui.label(format!("{} · WebGPU", rocca::tr!("Sfocatura")));
            }
        }
        Page::Scene => {
            let mut hour = photo.hour.unwrap_or(scene_hour).rem_euclid(24.0);
            if ui
                .add(
                    egui::Slider::new(&mut hour, 0.0..=24.0)
                        .custom_formatter(|hour, _| {
                            let minutes = (hour * 60.0).round() as u32 % 1440;
                            format!("{:02}:{:02}", minutes / 60, minutes % 60)
                        })
                        .custom_parser(|value| {
                            let (hour, minute) = value.split_once(':')?;
                            Some(hour.parse::<f64>().ok()? + minute.parse::<f64>().ok()? / 60.0)
                        })
                        .text(label(rocca::tr!("Ora del giorno"), "←/→")),
                )
                .changed()
            {
                photo.hour = Some(hour.rem_euclid(24.0));
            }
            ui.add(
                egui::Slider::new(&mut photo.clouds, 0.0..=1.0)
                    .text(label(rocca::tr!("Nuvole"), "↑/↓")),
            );
            ui.add(
                egui::Slider::new(&mut photo.haze_visibility_m, VISIBILITY)
                    .suffix(" m")
                    .text(label(rocca::tr!("Visibilità"), "LB/RB")),
            );
        }
        Page::Color => {
            ui.add(
                egui::Slider::new(&mut photo.ev, EXPOSURE)
                    .fixed_decimals(1)
                    .suffix(" EV")
                    .text(label(rocca::tr!("Esposizione"), "←/→")),
            );
            ui.add(
                egui::Slider::new(&mut photo.saturation, SATURATION)
                    .fixed_decimals(2)
                    .text(label(rocca::tr!("Saturazione"), "↑/↓")),
            );
            ui.add(
                egui::Slider::new(&mut photo.warmth, WARMTH)
                    .fixed_decimals(2)
                    .text(label(rocca::tr!("Temperatura colore"), "LB/RB")),
            );
        }
        Page::Framing => {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut photo.fly_camera, false, rocca::tr!("Camera orbitale"));
                ui.selectable_value(&mut photo.fly_camera, true, rocca::tr!("Camera libera"));
                ui.weak(if connected { "Start" } else { "C" });
            });
            if photo.fly_camera && !connected {
                ui.label(format!(
                    "WASD · {}    Q/E · {}",
                    rocca::tr!("Vola"),
                    rocca::tr!("Quota")
                ));
            }
            ui.add(
                egui::Slider::new(&mut photo.roll_deg, ROLL)
                    .fixed_decimals(0)
                    .suffix("°")
                    .text(label(rocca::tr!("Rotazione"), "←/→")),
            );
            ui.checkbox(&mut photo.grid, label(rocca::tr!("Griglia"), "L3"));
        }
    }
}

fn draw_grid(ctx: &egui::Context) {
    let painter = ctx.layer_painter(egui::LayerId::background());
    let rect = ctx.viewport_rect();
    let stroke = egui::Stroke::new(1.0, egui::Color32::from_white_alpha(150));
    for part in [1.0 / 3.0, 2.0 / 3.0] {
        let x = rect.left() + rect.width() * part;
        let y = rect.top() + rect.height() * part;
        painter.vline(x, rect.y_range(), stroke);
        painter.hline(rect.x_range(), y, stroke);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn photo_controls_adjust_reset_and_exit() {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut session = Session::new(rocca::Territory::load(&data).unwrap(), data);
        session.enter(super::super::Phase::Gioco);
        let ctx = egui::Context::default();
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::ControlLeft);
        keys.press(KeyCode::ShiftLeft);
        keys.press(KeyCode::KeyV);

        let _ = ctx.run_ui(default(), |ui| {
            assert!(draw(
                ui.ctx(),
                &mut session,
                &keys,
                &PadView::default(),
                0.1,
                true,
                23.9
            ));
            assert!(!session.shows_marks());
        });
        keys.clear_just_pressed(KeyCode::KeyV);

        let pad = PadView {
            photo_adjust: Vec3::ONE,
            photo_page: true,
            ..default()
        };
        let _ = ctx.run_ui(default(), |ui| {
            draw(ui.ctx(), &mut session, &keys, &pad, 0.1, true, 23.9);
            let photo = session.photo.as_ref().unwrap();
            assert!((photo.hour.unwrap() - 0.1).abs() < 0.001);
            assert!(photo.clouds > CLOUD_COVERAGE);
            assert!(photo.haze_visibility_m < HAZE_VISIBILITY_M);
            assert!(photo.page == Page::Scene);
        });

        let pad = PadView {
            photo_reset: true,
            ..default()
        };
        let _ = ctx.run_ui(default(), |ui| {
            draw(ui.ctx(), &mut session, &keys, &pad, 0.1, true, 23.9);
            let photo = session.photo.as_ref().unwrap();
            assert_eq!(photo.hour, None);
            assert_eq!(photo.clouds, CLOUD_COVERAGE);
            assert_eq!(photo.haze_visibility_m, HAZE_VISIBILITY_M);
        });

        keys.release(KeyCode::KeyV);
        keys.press(KeyCode::KeyV);
        let _ = ctx.run_ui(default(), |ui| {
            assert!(!draw(
                ui.ctx(),
                &mut session,
                &keys,
                &PadView::default(),
                0.1,
                true,
                23.9
            ));
            assert!(session.shows_marks());
        });
    }

    #[test]
    fn start_switches_camera_only_on_framing_page() {
        let mut photo = PhotoMode::default();
        let start = PadView {
            photo_start: true,
            ..default()
        };
        photo.adjust(&start, 0.1, 12.0);
        assert!(!photo.fly_camera);
        photo.page = Page::Framing;
        photo.adjust(&start, 0.1, 12.0);
        assert!(photo.fly_camera);
        photo.reset();
        assert!(photo.fly_camera);
        photo.adjust(&start, 0.1, 12.0);
        assert!(!photo.fly_camera);
    }

    #[test]
    fn lens_overrides_are_applied_and_gameplay_settings_are_restored() {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut session = Session::new(rocca::Territory::load(&data).unwrap(), data);
        session.photo = Some(PhotoMode {
            fov_deg: Some(31.0),
            focus_m: Some(70.0),
            aperture: 2.0,
            dof: Some(DepthOfFieldMode::Bokeh),
            ev: 1.5,
            saturation: 0.5,
            ..default()
        });

        let original = PerspectiveProjection::default().fov;
        let mut app = App::new();
        app.insert_resource(session).add_systems(Update, apply_lens);
        let camera = app
            .world_mut()
            .spawn((
                OrbitCamera::default(),
                Projection::Perspective(PerspectiveProjection::default()),
                Transform::from_xyz(0.0, 0.0, 250.0),
                ColorGrading::default(),
            ))
            .id();
        app.update();

        let view = app.world().entity(camera);
        assert!(
            matches!(view.get::<Projection>().unwrap(), Projection::Perspective(p) if p.fov == 31.0_f32.to_radians())
        );
        let lens = view.get::<DepthOfField>().unwrap();
        assert_eq!(lens.focal_distance, 70.0);
        assert_eq!(lens.mode, DepthOfFieldMode::Bokeh);
        assert!((lens.aperture_f_stops - 0.006).abs() < 0.0001);
        assert_eq!(view.get::<ColorGrading>().unwrap().global.exposure, 1.5);

        app.world_mut().resource_mut::<Session>().photo = None;
        app.update();

        let view = app.world().entity(camera);
        assert!(
            matches!(view.get::<Projection>().unwrap(), Projection::Perspective(p) if p.fov == original)
        );
        assert!(view.get::<DepthOfField>().is_none());
        assert_eq!(
            *view.get::<ColorGrading>().unwrap(),
            ColorGrading::default()
        );
    }

    #[test]
    fn a_capture_request_is_kept_until_the_renderer_takes_the_shot() {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut session = Session::new(rocca::Territory::load(&data).unwrap(), data);
        let mut photo = PhotoMode::default();
        photo.request_shot();
        session.photo = Some(photo);
        let mut app = App::new();
        app.insert_resource(session).add_systems(Update, capture);
        app.world_mut().spawn(bevy::window::PrimaryWindow);

        app.update();
        let PhotoMode {
            shot: Shot::Capturing(shot),
            ..
        } = app.world().resource::<Session>().photo.as_ref().unwrap()
        else {
            panic!("capture was not queued")
        };
        assert!(app.world().entity(*shot).contains::<Screenshot>());
    }
}
