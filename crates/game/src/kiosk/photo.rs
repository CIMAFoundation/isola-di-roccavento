use bevy::prelude::*;
use bevy_egui::egui::{self, Align2, RichText};

use super::{ui, Kiosk};
use crate::pad::PadView;
use crate::sky::{CLOUD_COVERAGE, HAZE_VISIBILITY_M};

/// Lighting and weather overrides for the camera, separate from the incident.
pub struct PhotoMode {
    pub hour: Option<f32>,
    pub clouds: f32,
    pub haze_visibility_m: f32,
    panel: bool,
}

impl Default for PhotoMode {
    fn default() -> Self {
        Self {
            hour: None,
            clouds: CLOUD_COVERAGE,
            haze_visibility_m: HAZE_VISIBILITY_M,
            panel: true,
        }
    }
}

pub(super) fn draw(
    ctx: &egui::Context,
    kiosk: &mut Kiosk,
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
    if kiosk.photo.is_some() {
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if toggle || escape {
            kiosk.photo = None;
            kiosk.click = None;
            return false;
        }
    } else if toggle && !ctx.egui_wants_keyboard_input() && !super::snap::active() {
        kiosk.photo = Some(PhotoMode::default());
        kiosk.dragging = None;
        kiosk.shot = None;
        kiosk.cut = None;
        kiosk.fade = 0.0;
    }

    let Some(photo) = &mut kiosk.photo else {
        return false;
    };
    kiosk.side_w = 0.0;
    kiosk.click = None;

    if first_pass {
        if pad.photo_reset {
            let panel = photo.panel;
            *photo = PhotoMode { panel, ..default() };
        }
        if pad.photo_hide || keys.just_pressed(KeyCode::KeyH) {
            photo.panel = !photo.panel;
        }
        let dt = dt.min(0.1);
        let adjustment = pad.photo_adjust * dt;
        if adjustment.x != 0.0 {
            photo.hour =
                Some((photo.hour.unwrap_or(scene_hour) + adjustment.x * 2.0).rem_euclid(24.0));
        }
        photo.clouds = (photo.clouds + adjustment.y * 0.45).clamp(0.0, 1.0);
        photo.haze_visibility_m =
            (photo.haze_visibility_m - adjustment.z * 8_000.0).clamp(2_000.0, 30_000.0);
    }

    if photo.panel {
        egui::Area::new(egui::Id::new("photo_mode"))
            .anchor(Align2::LEFT_BOTTOM, [12.0, -12.0])
            .show(ctx, |ui| {
                ui::card(ui::AMBER).show(ui, |ui| {
                    ui.label(
                        RichText::new(rocca::tr!("Modalità foto"))
                            .strong()
                            .color(ui::AMBER),
                    );
                    let label = |text: &str, buttons: &str| {
                        if connected {
                            format!("{text}  {buttons}")
                        } else {
                            text.to_string()
                        }
                    };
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
                                    Some(
                                        hour.parse::<f64>().ok()?
                                            + minute.parse::<f64>().ok()? / 60.0,
                                    )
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
                        egui::Slider::new(&mut photo.haze_visibility_m, 2_000.0..=30_000.0)
                            .suffix(" m")
                            .text(label(rocca::tr!("Visibilità"), "LB/RB")),
                    );
                    if connected {
                        ui.label(format!(
                            "L · {}    R · {}    LT/RT · {}",
                            rocca::tr!("muovi la mappa"),
                            rocca::tr!("ruota e inclina"),
                            rocca::tr!("zoom"),
                        ));
                        ui.label(format!(
                            "A · {}    X · {}    B · {}",
                            rocca::tr!("Pannello"),
                            rocca::tr!("Ripristina"),
                            rocca::tr!("Chiudi"),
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
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn photo_controls_adjust_reset_and_exit() {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut kiosk = Kiosk::new(rocca::Territory::load(&data).unwrap(), data);
        kiosk.enter(super::super::Phase::Gioco);
        let ctx = egui::Context::default();
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::ControlLeft);
        keys.press(KeyCode::ShiftLeft);
        keys.press(KeyCode::KeyV);

        let _ = ctx.run_ui(default(), |ui| {
            assert!(draw(
                ui.ctx(),
                &mut kiosk,
                &keys,
                &PadView::default(),
                0.1,
                true,
                23.9
            ));
            assert!(!kiosk.shows_marks());
        });
        keys.clear_just_pressed(KeyCode::KeyV);

        let pad = PadView {
            photo_adjust: Vec3::ONE,
            photo_hide: true,
            ..default()
        };
        let _ = ctx.run_ui(default(), |ui| {
            draw(ui.ctx(), &mut kiosk, &keys, &pad, 0.1, true, 23.9);
            let photo = kiosk.photo.as_ref().unwrap();
            assert!((photo.hour.unwrap() - 0.1).abs() < 0.001);
            assert!(photo.clouds > CLOUD_COVERAGE);
            assert!(photo.haze_visibility_m < HAZE_VISIBILITY_M);
            assert!(!photo.panel);
        });

        let pad = PadView {
            photo_reset: true,
            ..default()
        };
        let _ = ctx.run_ui(default(), |ui| {
            draw(ui.ctx(), &mut kiosk, &keys, &pad, 0.1, true, 23.9);
            let photo = kiosk.photo.as_ref().unwrap();
            assert_eq!(photo.hour, None);
            assert_eq!(photo.clouds, CLOUD_COVERAGE);
            assert_eq!(photo.haze_visibility_m, HAZE_VISIBILITY_M);
        });

        keys.release(KeyCode::KeyV);
        keys.press(KeyCode::KeyV);
        let _ = ctx.run_ui(default(), |ui| {
            assert!(!draw(
                ui.ctx(),
                &mut kiosk,
                &keys,
                &PadView::default(),
                0.1,
                true,
                23.9
            ));
            assert!(kiosk.shows_marks());
        });
    }
}
