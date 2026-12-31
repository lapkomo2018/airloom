#![windows_subsystem = "windows"]
mod audio;
mod net;

use eframe::egui::{self, Align2, Color32 as Color, FontId, Rect, RichText, Ui, pos2, vec2};
use std::time::Duration;
const INK: Color = Color::from_rgb(21, 25, 52);
const LIME: Color = Color::from_rgb(205, 250, 117);
const IRIS: Color = Color::from_rgb(85, 68, 210);
const MUTED: Color = Color::from_rgb(87, 94, 117);
const PAPER: Color = Color::from_rgb(242, 243, 249);
const WIDTH: f32 = 540.;
const HEIGHT: f32 = 600.;

fn main() -> eframe::Result {
    let icon = egui::IconData {
        rgba: include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec(),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([WIDTH, HEIGHT])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon),
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "Airloom  ·  Sender",
        options,
        Box::new(|cc| {
            setup(&cc.egui_ctx);
            Ok(Box::new(Sender::new()))
        }),
    )
}

fn setup(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::light());
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    let mut fonts = egui::FontDefinitions::default();
    if let Some(root) = std::env::var_os("WINDIR") {
        for (key, file, family) in [
            ("body", "segoeui.ttf", egui::FontFamily::Proportional),
            ("bold", "seguisb.ttf", egui::FontFamily::Name("bold".into())),
        ] {
            if let Ok(bytes) =
                std::fs::read(std::path::PathBuf::from(&root).join("Fonts").join(file))
            {
                fonts
                    .font_data
                    .insert(key.into(), egui::FontData::from_owned(bytes).into());
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .insert(0, key.into());
            }
        }
    }
    let fallback = fonts.families[&egui::FontFamily::Proportional].clone();
    fonts
        .families
        .entry(egui::FontFamily::Name("bold".into()))
        .or_default()
        .extend(fallback);
    ctx.set_fonts(fonts);
}

struct Sender {
    devices: Vec<audio::Output>,
    links: Vec<net::Link>,
    device: usize,
    route: usize,
    link: usize,
    session: Option<net::Session>,
    status: String,
    copied: Option<std::time::Instant>,
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn bold(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("bold".into()))
}
fn title(ui: &Ui, x: f32, y: f32, size: f32, color: Color, text: &str) {
    ui.painter()
        .text(pos2(x, y), Align2::LEFT_CENTER, text, bold(size), color);
}
fn label(ui: &Ui, x: f32, y: f32, size: f32, color: Color, s: &str) {
    ui.painter().text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s,
        FontId::proportional(size),
        color,
    );
}
fn button(ui: &mut Ui, area: Rect, s: &str, bg: Color, fg: Color, size: f32) -> bool {
    ui.put(
        area,
        egui::Button::new(RichText::new(s).font(bold(size)).color(fg))
            .fill(bg)
            .stroke(egui::Stroke::NONE)
            .corner_radius(10)
            .min_size(area.size()),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}
fn choice(ui: &mut Ui, y: f32, index: &mut usize, items: Vec<String>) {
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect(30., y, 480., 43.)),
        |ui| {
            ui.spacing_mut().interact_size.y = 42.;
            ui.spacing_mut().button_padding.x = 12.;
            ui.style_mut().visuals.widgets.inactive.weak_bg_fill = PAPER;
            ui.style_mut().visuals.widgets.inactive.bg_fill = PAPER;
            ui.style_mut().visuals.widgets.inactive.corner_radius = 8.into();
            let selected = items.get(*index).map_or("Unavailable", String::as_str);
            egui::ComboBox::from_id_salt(y as u32)
                .width(480.)
                .truncate()
                .selected_text(RichText::new(selected).size(16.).color(INK))
                .show_ui(ui, |ui| {
                    ui.set_max_width(456.);
                    for (i, item) in items.iter().enumerate() {
                        ui.selectable_value(index, i, RichText::new(item).size(15.));
                    }
                });
        },
    );
}

impl Sender {
    fn new() -> Self {
        let devices = audio::outputs().unwrap_or_default();
        let links = net::links().unwrap_or_default();
        let status = if devices.is_empty() {
            "Connect an audio output and refresh."
        } else if links.is_empty() {
            "Connect to a private IPv4 network."
        } else {
            "Ready to share"
        };
        Self {
            devices,
            links,
            device: 0,
            route: 0,
            link: 0,
            session: None,
            status: status.into(),
            copied: None,
        }
    }
    fn toggle(&mut self) {
        if self.session.take().is_some() {
            self.status = "Sharing stopped".into();
        } else if let (Some(d), Some(link)) =
            (self.devices.get(self.device), self.links.get(self.link))
        {
            let id = d.id.clone();
            let channels = d.channels;
            let routing = audio::choices(channels)
                .get(self.route)
                .map_or(audio::Routing::Pair(0), |x| x.0);
            match net::Session::start(
                link,
                Box::new(move || audio::capture(&id, routing, channels)),
            ) {
                Ok(s) => self.session = Some(s),
                Err(_) => self.status = "Cannot open this address. Refresh the list.".into(),
            }
        }
    }
    fn header(&self, ui: &Ui) {
        use egui::Stroke;
        let p = ui.painter();
        let bounds = rect(0., 0., WIDTH, 138.);
        p.rect_filled(bounds, 0, INK);
        let wave = p.with_clip_rect(bounds);
        for i in 0..19 {
            let t = i as f32 / 18.;
            let points = (0..=128)
                .map(|j| {
                    let u = j as f32 / 128.;
                    let amplitude = 55. * u.powf(0.9);
                    pos2(
                        272. + u * 280.,
                        68. + (t - 0.5) * 37. + amplitude * (u * 8.2 + t * 2.7).sin(),
                    )
                })
                .collect();
            let tint = if i % 5 == 0 {
                LIME
            } else {
                Color::from_rgb(164, 155, 255)
            };
            wave.add(egui::Shape::line(points, Stroke::new(1.25, tint)));
        }
        for (i, h) in [5., 11., 15., 8., 4.].iter().enumerate() {
            let x = 34. + i as f32 * 6.4;
            let color = if i == 3 {
                Color::from_rgb(164, 155, 255)
            } else {
                LIME
            };
            p.line_segment(
                [pos2(x - h * 0.21, 42. + h), pos2(x + h * 0.21, 42. - h)],
                Stroke::new(4.5, color),
            );
        }
        title(ui, 76., 41., 27., Color::WHITE, "Airloom");
        title(ui, 195., 46., 11., Color::from_rgb(183, 189, 223), "SENDER");
        let status = self
            .session
            .as_ref()
            .map_or_else(|| self.status.clone(), net::Session::status);
        let active = self.session.is_some();
        p.circle_filled(
            pos2(36., 101.),
            4.,
            if active {
                LIME
            } else {
                Color::from_rgb(164, 155, 255)
            },
        );
        label(ui, 50., 100., 15., Color::WHITE, &status);
    }
    fn settings(&mut self, ui: &mut Ui) {
        title(ui, 30., 174., 16., INK, "Audio output");
        if button(ui, rect(425., 157., 85., 31.), "Refresh", PAPER, IRIS, 14.) {
            *self = Self::new();
        }
        let prior = self.device;
        choice(
            ui,
            197.,
            &mut self.device,
            self.devices
                .iter()
                .map(|d| {
                    if d.default {
                        format!("{}  ·  Default", d.name)
                    } else {
                        d.name.clone()
                    }
                })
                .collect(),
        );
        if prior != self.device {
            self.route = 0;
        }
        title(ui, 30., 272., 16., INK, "Local network");
        choice(
            ui,
            294.,
            &mut self.link,
            self.links.iter().map(|l| l.name.clone()).collect(),
        );
        if let Some(d) = self.devices.get(self.device) {
            if d.channels > 2 {
                title(ui, 30., 369., 16., INK, "Channel routing");
                choice(
                    ui,
                    391.,
                    &mut self.route,
                    audio::choices(d.channels)
                        .into_iter()
                        .map(|x| x.1)
                        .collect(),
                );
            } else {
                let format = if d.rate == 0 {
                    "Stereo  ·  Float32".into()
                } else {
                    format!("Stereo  ·  {} kHz  ·  Float32", d.rate as f32 / 1000.)
                };
                title(ui, 30., 382., 16., IRIS, &format);
                label(
                    ui,
                    30.,
                    411.,
                    15.,
                    MUTED,
                    "Share all sound from this output, including notifications.",
                );
                label(ui, 30., 435., 15., MUTED, "Your microphone stays private.");
            }
        }
    }
    fn pairing(&mut self, ui: &mut Ui) {
        let Some(session) = &self.session else { return };
        title(ui, 30., 181., 21., INK, "Connect a browser");
        label(
            ui,
            30.,
            211.,
            15.,
            MUTED,
            "Open this address on a device on the same network.",
        );
        ui.painter()
            .rect_filled(rect(30., 239., 480., 61.), 11, PAPER);
        title(ui, 45., 269., 19., INK, &session.url());
        let copied = self
            .copied
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        if button(
            ui,
            rect(411., 251., 85., 36.),
            if copied { "Copied" } else { "Copy link" },
            Color::WHITE,
            IRIS,
            14.,
        ) {
            ui.ctx().copy_text(session.url());
            self.copied = Some(std::time::Instant::now());
        }
        title(ui, 30., 340., 16., INK, "Pairing code");
        let code = session.code();
        for (i, ch) in code.chars().enumerate() {
            let x = 30. + (i as f32) * 59. + if i >= 4 { 15. } else { 0. };
            ui.painter().rect_filled(rect(x, 363., 52., 58.), 10, PAPER);
            ui.painter().text(
                pos2(x + 26., 391.),
                Align2::CENTER_CENTER,
                ch,
                bold(26.),
                INK,
            );
        }
        label(
            ui,
            30.,
            448.,
            14.,
            MUTED,
            "One listener at a time. Stop sharing to retire this code.",
        );
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }
    fn panel(&mut self, ui: &mut Ui) {
        self.header(ui);
        let active = self.session.is_some();
        if active {
            self.pairing(ui)
        } else {
            self.settings(ui)
        }
        let (text, color) = if active {
            ("Stop sharing", Color::from_rgb(177, 53, 69))
        } else {
            ("Start sharing", IRIS)
        };
        ui.add_enabled_ui(
            active || (!self.links.is_empty() && !self.devices.is_empty()),
            |ui| {
                if button(
                    ui,
                    rect(30., 488., 480., 53.),
                    text,
                    color,
                    Color::WHITE,
                    17.,
                ) {
                    self.copied = None;
                    self.toggle()
                }
            },
        );
        ui.painter().text(
            pos2(WIDTH / 2., 568.),
            Align2::CENTER_CENTER,
            "Unencrypted audio. Only share on a trusted network.",
            FontId::proportional(14.),
            MUTED,
        );
    }
}
impl eframe::App for Sender {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color::WHITE))
            .show(ui, |ui| self.panel(ui));
    }
}
