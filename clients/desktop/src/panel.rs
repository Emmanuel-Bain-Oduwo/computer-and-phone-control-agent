//! The Freefall panel, as the Mac app's popover: title and state, the ask
//! field with the microphone and its shortcut, the Dry-run / Background /
//! Drive switch, and "Now": the task with each step, its tick and timing,
//! the waiting confirmation (Cancel / Now) and Stop. Light and dark follow
//! the desktop.

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Pos2, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use freefall_client_core::ui::UiEvent;

use crate::model::{Action, PanelMode, PanelModel, StepState};

pub const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x5A, 0x28);
pub const AMBER: Color32 = Color32::from_rgb(0xF5, 0xA6, 0x23);
pub const RED: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);
pub const GREEN: Color32 = Color32::from_rgb(0x34, 0xC7, 0x59);

pub struct Panel {
    pub model: PanelModel,
    events: Receiver<UiEvent>,
    actions: Sender<Action>,
    ask: String,
    shortcut: String,
    /// Set by the tray ("Open Freefall"): show the window again.
    pub show: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Set when the app quits: close for real.
    pub quit: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Background needs one app to work in (Linux, Windows): off without one.
    pub background_ok: bool,
    /// When the window first drew: the intro plays for INTRO seconds.
    born: Option<Instant>,
}

/// Length of the opening animation, in seconds.
const INTRO: f32 = 2.6;

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// A small overshoot, for the drop landing.
fn ease_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.2 * t * t * t + 1.2 * t * t
}

/// The opening animation: the drop falls in on an arc with a trail, lands
/// with a bounce and a ripple, then the name and "Just talk." fade in and the
/// whole card fades away into the panel. A click skips it.
fn intro(ctx: &egui::Context, t: f32, dark: bool) {
    let rect = ctx.content_rect();
    #[allow(deprecated)]
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("intro")));
    let fade = 1.0 - ease_out((t - (INTRO - 0.5)) / 0.5);
    let bg = if dark {
        Color32::from_rgb(0x16, 0x16, 0x19)
    } else {
        Color32::from_rgb(0xFA, 0xFA, 0xFB)
    };
    p.rect_filled(rect, CornerRadius::ZERO, bg.gamma_multiply(fade));
    let c = rect.center() - Vec2::new(0.0, 30.0);
    // 1) the fall: 0.0-0.8 s, from the top left on a curve, with a trail
    let fall = (t / 0.8).clamp(0.0, 1.0);
    let at = |u: f32| -> Pos2 {
        let start = Pos2::new(rect.left() + 40.0, rect.top() - 30.0);
        let ctrl = Pos2::new(c.x - 30.0, rect.top() + 20.0);
        let a = start.lerp(ctrl, u);
        a.lerp(ctrl.lerp(c, u), u)
    };
    let u = ease_out(fall);
    for i in 1..14 {
        let back = (u - i as f32 * 0.025).max(0.0);
        let a = (1.0 - i as f32 / 14.0) * 0.35 * fade * (1.0 - ease_out((t - 0.8) / 0.4));
        p.circle_filled(at(back), 22.0 * (1.0 - i as f32 / 16.0), ORANGE.gamma_multiply(a));
    }
    // 2) the landing: bounce in size, then a ripple ring and a soft glow
    let land = ((t - 0.75) / 0.5).clamp(0.0, 1.0);
    let r = if t < 0.75 {
        22.0
    } else {
        22.0 + 12.0 * ease_back(land) - 12.0 * land.powi(2) + 12.0 * land
    };
    let r = r.min(34.0);
    if t > 0.75 {
        for k in 0..2 {
            let w = ((t - 0.75 - k as f32 * 0.25) / 0.9).clamp(0.0, 1.0);
            if w > 0.0 && w < 1.0 {
                p.circle_stroke(
                    c,
                    r + 70.0 * ease_out(w),
                    Stroke::new(3.0 * (1.0 - w), ORANGE.gamma_multiply((1.0 - w) * fade)),
                );
            }
        }
        p.circle_filled(c, r * 1.9, ORANGE.gamma_multiply(0.10 * fade * land));
    }
    drop_icon(&p, at(u), r, ORANGE.gamma_multiply(fade));
    // 3) the name and line: 1.1-1.6 s
    let text = ease_out((t - 1.1) / 0.5);
    let ink = if dark { Color32::WHITE } else { Color32::from_gray(20) };
    p.text(
        c + Vec2::new(0.0, 62.0 + 12.0 * (1.0 - text)),
        egui::Align2::CENTER_CENTER,
        "Freefall",
        egui::FontId::proportional(30.0),
        ink.gamma_multiply(text * fade),
    );
    let line = ease_out((t - 1.4) / 0.5);
    p.text(
        c + Vec2::new(0.0, 96.0 + 8.0 * (1.0 - line)),
        egui::Align2::CENTER_CENTER,
        "Just talk.",
        egui::FontId::proportional(15.0),
        ORANGE.gamma_multiply(line * fade),
    );
}

impl Panel {
    pub fn new(model: PanelModel, events: Receiver<UiEvent>, actions: Sender<Action>, shortcut: &str) -> Self {
        Panel {
            model,
            events,
            actions,
            ask: String::new(),
            shortcut: shortcut.into(),
            show: Default::default(),
            quit: Default::default(),
            background_ok: true,
            born: None,
        }
    }

    fn send(&self, a: Action) {
        let _ = self.actions.send(a);
    }
}

/// The state's dot colour.
fn status_color(status: &str) -> Color32 {
    match status {
        "Listening" => ORANGE,
        "Thinking" | "Working" => ORANGE,
        "Done" => GREEN,
        "Error" => RED,
        _ => AMBER, // Waiting for you, Paused
    }
}

/// The Freefall drop: a circle with a point to the top left.
pub fn drop_icon(p: &egui::Painter, c: Pos2, r: f32, fill: Color32) {
    p.circle_filled(c, r, fill);
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x - r * 1.25, c.y - r * 1.25),
            Pos2::new(c.x + r * 0.15, c.y - r),
            Pos2::new(c.x - r, c.y + r * 0.15),
        ],
        fill,
        Stroke::NONE,
    ));
    p.circle_filled(
        Pos2::new(c.x - r * 0.3, c.y - r * 0.3),
        r * 0.28,
        Color32::from_white_alpha(90),
    );
}

/// A gear: a ring with eight teeth.
fn gear(p: &egui::Painter, c: Pos2, color: Color32) {
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let (sin, cos) = a.sin_cos();
        p.line_segment(
            [c + Vec2::new(cos, sin) * 6.0, c + Vec2::new(cos, sin) * 10.0],
            Stroke::new(3.0, color),
        );
    }
    p.circle_stroke(c, 6.5, Stroke::new(2.2, color));
    p.circle_filled(c, 2.5, color);
}

fn tick(p: &egui::Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(2.2, color);
    p.line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x - 1.5, c.y + 4.0)], s);
    p.line_segment([Pos2::new(c.x - 1.5, c.y + 4.0), Pos2::new(c.x + 6.0, c.y - 5.0)], s);
}

fn cross(p: &egui::Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(2.2, color);
    p.line_segment([Pos2::new(c.x - 5.0, c.y - 5.0), Pos2::new(c.x + 5.0, c.y + 5.0)], s);
    p.line_segment([Pos2::new(c.x + 5.0, c.y - 5.0), Pos2::new(c.x - 5.0, c.y + 5.0)], s);
}

fn secs(d: Duration) -> String {
    format!("{:.1} s", d.as_secs_f64())
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

impl eframe::App for Panel {
    fn ui(&mut self, root: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let born = *self.born.get_or_insert_with(Instant::now);
        self.panel_ui(root, frame);
        let t = born.elapsed().as_secs_f32();
        if t < INTRO {
            if ctx.input(|i| i.pointer.any_click() || i.key_pressed(egui::Key::Escape)) {
                self.born = Some(Instant::now() - Duration::from_secs_f32(INTRO));
            } else {
                intro(&ctx, t, ctx.theme() == egui::Theme::Dark);
                ctx.request_repaint();
            }
        }
    }
}

impl Panel {
    fn panel_ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let now = Instant::now();
        use std::sync::atomic::Ordering;
        if self.quit.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if ctx.input(|i| i.viewport().close_requested()) {
            // Closing the panel hides it; Freefall keeps listening (tray: Quit).
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if self.show.swap(false, Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        while let Ok(e) = self.events.try_recv() {
            self.model.apply(e, now);
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        let dark = ctx.theme() == egui::Theme::Dark;
        let card = if dark {
            Color32::from_rgb(0x2A, 0x2A, 0x2E)
        } else {
            Color32::from_rgb(0xF2, 0xF2, 0xF4)
        };
        let muted = if dark {
            Color32::from_gray(150)
        } else {
            Color32::from_gray(110)
        };

        egui::Frame::new().inner_margin(16.0).show(root, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 10.0);
            // Title row: drop, "Freefall", state, settings.
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::hover());
                drop_icon(ui.painter(), rect.center() + Vec2::new(2.0, 2.0), 9.0, ORANGE);
                ui.label(RichText::new("Freefall").size(22.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (gr, gresp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                    gear(ui.painter(), gr.center(), muted);
                    if gresp.on_hover_text("Settings").clicked() {
                        self.send(Action::OpenSettings);
                    }
                    let live_text = RichText::new("Live").size(14.0);
                    let live_text = if self.model.live {
                        live_text.color(Color32::WHITE).strong()
                    } else {
                        live_text.color(muted)
                    };
                    let live_btn = egui::Button::new(live_text)
                        .fill(if self.model.live { ORANGE } else { Color32::TRANSPARENT })
                        .corner_radius(CornerRadius::same(10));
                    if ui
                        .add(live_btn)
                        .on_hover_text("Live: it hears and watches all the time, like Skydive (billed per minute)")
                        .clicked()
                    {
                        self.model.live = !self.model.live;
                        self.send(Action::Live(self.model.live));
                    }
                    let status = self.model.status.clone();
                    ui.label(RichText::new(status.as_str()).size(16.0));
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    ui.painter()
                        .circle_filled(r.center(), 5.0, status_color(&self.model.status));
                });
            });

            // Ask row: microphone, field, shortcut chip.
            egui::Frame::new()
                .fill(card)
                .corner_radius(CornerRadius::same(14))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
                        let p = ui.painter();
                        if self.model.talking {
                            p.circle_filled(rect.center(), 21.0, ORANGE);
                        }
                        p.circle_stroke(rect.center(), 20.0, Stroke::new(2.5, ORANGE));
                        let mic = if self.model.talking { Color32::WHITE } else { ORANGE };
                        let c = rect.center();
                        p.rect_filled(
                            egui::Rect::from_center_size(c - Vec2::new(0.0, 3.0), Vec2::new(8.0, 14.0)),
                            4.0,
                            mic,
                        );
                        p.line_segment(
                            [Pos2::new(c.x, c.y + 7.0), Pos2::new(c.x, c.y + 11.0)],
                            Stroke::new(2.0, mic),
                        );
                        if resp.on_hover_text("Talk").clicked() {
                            self.model.talking = !self.model.talking;
                            self.send(Action::Talk(self.model.talking));
                        }
                        let field = egui::TextEdit::singleline(&mut self.ask)
                            .hint_text(RichText::new("Ask Freefall to do something").size(17.0))
                            .font(FontId::proportional(17.0))
                            .frame(egui::Frame::NONE)
                            .desired_width(ui.available_width() - 80.0);
                        let r = ui.add(field);
                        if r.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && !self.ask.trim().is_empty()
                        {
                            self.send(Action::Ask(self.ask.trim().to_string()));
                            self.ask.clear();
                        }
                        egui::Frame::new()
                            .fill(if dark { Color32::from_gray(60) } else { Color32::WHITE })
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Vec2::new(8.0, 4.0))
                            .show(ui, |ui| ui.label(RichText::new(self.shortcut.as_str()).size(15.0)));
                    });
                });

            // Mode switch.
            egui::Frame::new()
                .fill(card)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(4.0)
                .show(ui, |ui| {
                    ui.columns(3, |cols| {
                        for (col, mode) in cols.iter_mut().zip(PanelMode::ALL) {
                            let selected = self.model.mode == mode;
                            let text = RichText::new(mode.label()).size(16.0);
                            let text = if selected { text.strong() } else { text.color(muted) };
                            let button = egui::Button::new(text)
                                .wrap_mode(egui::TextWrapMode::Extend)
                                .fill(if selected {
                                    if dark { Color32::from_gray(70) } else { Color32::WHITE }
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(CornerRadius::same(9))
                                .min_size(Vec2::new((col.available_width() - 4.0).max(40.0), 34.0));
                            let enabled = mode != PanelMode::Background || self.background_ok;
                            let r = col.add_enabled(enabled, button);
                            let r = if enabled {
                                r
                            } else {
                                r.on_disabled_hover_text("Background works inside one app: choose it in Settings")
                            };
                            if r.clicked() && !selected {
                                self.model.mode = mode;
                                self.send(Action::SetMode(mode));
                            }
                        }
                    });
                });
            ui.label(RichText::new(self.model.mode.explain()).size(14.0).color(muted));
            ui.separator();

            // Now: the task, its steps, Stop.
            ui.label(RichText::new("Now").size(14.0).color(muted));
            match &self.model.task {
                None => {
                    ui.label(
                        RichText::new("Say \"Jarvis\" and what you need, or type it above.")
                            .size(15.0)
                            .color(muted),
                    );
                }
                Some(task) => {
                    let mut stop = false;
                    let mut answer: Option<bool> = None;
                    egui::Frame::new()
                        .fill(card)
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(14.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(task.title.as_str()).size(18.0).strong());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if task.ended.is_none() {
                                        let b = egui::Button::new(RichText::new("    Stop").color(RED).size(15.0))
                                            .corner_radius(CornerRadius::same(10));
                                        let r = ui.add(b);
                                        let sq = egui::Rect::from_center_size(
                                            Pos2::new(r.rect.left() + 14.0, r.rect.center().y),
                                            Vec2::splat(9.0),
                                        );
                                        ui.painter().rect_filled(sq, 2.0, RED);
                                        if r.clicked() {
                                            stop = true;
                                        }
                                    }
                                    ui.label(RichText::new(clock(task.elapsed(now))).monospace().size(15.0));
                                });
                            });
                            for step in &task.steps {
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                                    let p = ui.painter();
                                    match step.state {
                                        StepState::Done => {
                                            p.circle_filled(r.center(), 10.0, ORANGE.gamma_multiply(0.18));
                                            tick(p, r.center(), ORANGE);
                                        }
                                        StepState::Failed => cross(p, r.center(), RED),
                                        StepState::Waiting(_) => {
                                            p.circle_stroke(r.center(), 9.0, Stroke::new(2.5, AMBER));
                                        }
                                        StepState::Next => {
                                            p.circle_stroke(r.center(), 9.0, Stroke::new(1.5, muted));
                                        }
                                    }
                                    let text = RichText::new(step.text.as_str()).size(16.0);
                                    let text = if matches!(step.state, StepState::Waiting(_)) {
                                        text.strong()
                                    } else {
                                        text
                                    };
                                    ui.label(text);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match step.state {
                                        StepState::Waiting(until) => {
                                            let left = until.saturating_duration_since(now).as_secs();
                                            ui.label(
                                                RichText::new(format!("in {left} s"))
                                                    .monospace()
                                                    .color(AMBER)
                                                    .size(15.0),
                                            );
                                        }
                                        _ => {
                                            if let Some(t) = step.took {
                                                ui.label(RichText::new(secs(t)).monospace().color(muted).size(15.0));
                                            }
                                        }
                                    });
                                });
                                if matches!(step.state, StepState::Waiting(_)) {
                                    ui.horizontal(|ui| {
                                        ui.add_space(30.0);
                                        if ui
                                            .add(egui::Button::new("Cancel").corner_radius(CornerRadius::same(10)))
                                            .clicked()
                                        {
                                            answer = Some(false);
                                        }
                                        let now_b = egui::Button::new(RichText::new("Now").color(ORANGE).strong())
                                            .corner_radius(CornerRadius::same(10));
                                        if ui.add(now_b).clicked() {
                                            answer = Some(true);
                                        }
                                        ui.label(RichText::new("or say yes / no").size(13.0).color(muted));
                                    });
                                }
                            }
                            if task.steps.is_empty() && task.ended.is_none() {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(RichText::new("Looking at your screen…").color(muted));
                                });
                            }
                        });
                    if stop {
                        self.send(Action::Stop);
                    }
                    if let Some(a) = answer {
                        self.send(Action::Confirm(a));
                    }
                }
            }

            // The last reply, as the companion's bubble shows it.
            if let Some(reply) = &self.model.reply {
                egui::Frame::new()
                    .fill(card)
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(reply.as_str()).size(15.0));
                    });
            }
            if let Some(err) = &self.model.error {
                ui.label(RichText::new(err.as_str()).color(RED).size(14.0));
            }
            if !self.model.recent.is_empty() {
                ui.label(RichText::new("Earlier").size(14.0).color(muted));
                for (title, state) in self.model.recent.iter().take(5) {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        if state == "done" {
                            tick(ui.painter(), r.center(), muted);
                        } else {
                            ui.painter().circle_stroke(r.center(), 5.0, Stroke::new(1.5, muted));
                        }
                        ui.label(RichText::new(title.as_str()).color(muted).size(14.0));
                    });
                }
            }
            let _ = StrokeKind::Inside;
        });
    }
}

/// Run the panel window on this thread (the main thread: the windowing
/// system needs it) until it is closed.
/// Freefall's drop as a 128 px window and taskbar icon (drawn, no file).
pub fn icon() -> egui::IconData {
    let n = 128usize;
    let mut rgba = vec![0u8; n * n * 4];
    let (cx, cy, r) = (70.0f32, 70.0f32, 46.0f32);
    let inside_tail = |x: f32, y: f32| {
        // The triangle from the top-left point to the disc.
        let (ax, ay, bx, by, qx, qy) = (14.0f32, 14.0f32, cx + r * 0.2, cy - r, cx - r, cy + r * 0.2);
        let e = |px: f32, py: f32, qx2: f32, qy2: f32, x: f32, y: f32| (qx2 - px) * (y - py) - (qy2 - py) * (x - px);
        let s1 = e(ax, ay, bx, by, x, y);
        let s2 = e(bx, by, qx, qy, x, y);
        let s3 = e(qx, qy, ax, ay, x, y);
        (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
    };
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let cov = ((r + 0.5 - d).clamp(0.0, 1.0)).max(if inside_tail(fx, fy) { 1.0 } else { 0.0 });
            if cov > 0.0 {
                let shine = ((fx - (cx - 14.0)).powi(2) + (fy - (cy - 14.0)).powi(2)).sqrt() < 12.0;
                let (r8, g8, b8) = if shine { (0xF6, 0x9A, 0x7C) } else { (0xF0, 0x5A, 0x28) };
                let i = (y * n + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[r8, g8, b8, (cov * 255.0) as u8]);
            }
        }
    }
    egui::IconData {
        rgba,
        width: n as u32,
        height: n as u32,
    }
}

pub fn run(panel: Panel, title: &str) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(std::sync::Arc::new(icon()))
            .with_title(title)
            .with_app_id("freefall")
            .with_inner_size([460.0, 640.0])
            .with_min_inner_size([380.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(title, options, Box::new(|_cc| Ok(Box::new(panel)))).map_err(|e| e.to_string())
}
