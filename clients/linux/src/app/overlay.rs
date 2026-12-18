//! The on-screen companion for Linux, as the Mac app's overlay: a
//! click-through, always-on-top window over the whole screen that shows the
//! state pill (Listening, Thinking, Working, Done), the reply bubble, what the
//! user said, the "asks before acting" pill, where the next action lands, and
//! the brain's ink (circles, boxes, arrows, labels).
//!
//! X11 override-redirect ARGB window with an empty input shape, so every
//! click goes through to the apps below. On Wayland it runs on XWayland
//! (KDE and GNOME composite it); the compositor keeps it above other windows.
//! Text is rendered with ab_glyph from the desktop's sans-serif font.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use freefall_client_core::ui::{Ink, UiEvent};

use super::settings::Settings;

const BUBBLE_SECS: u64 = 9;
const TARGET_SECS: u64 = 4;
const DONE_SECS: u64 = 3;
const BLUE: u32 = 0xff42_85ff;
const AMBER: u32 = 0xfff5_a623;
const GREEN: u32 = 0xff34_c759;
const RED: u32 = 0xffff_3b30;
const INK: u32 = 0xff42_85ff;

/// Start the overlay on its own thread; UI events arrive on `rx`. Without an
/// X display (or with the overlay off) the events are simply drained.
pub fn start(s: &Settings, rx: Receiver<UiEvent>) {
    let on = s.overlay && std::env::var_os("DISPLAY").is_some();
    std::thread::Builder::new()
        .name("freefall-overlay".into())
        .spawn(move || {
            if on {
                match x11::Window::open() {
                    Ok(w) => return run(w, rx),
                    Err(e) => eprintln!("overlay off: {e}"),
                }
            }
            for _ in rx {}
        })
        .expect("overlay thread");
}

/// What the companion shows now.
#[derive(Default)]
pub struct Scene {
    pub label: Option<(String, u32, Instant)>,
    pub bubble: Option<(String, Instant)>,
    pub heard: Option<(String, Instant)>,
    pub confirm: Option<(String, Instant)>,
    pub target: Option<(f64, f64, Option<String>, Instant)>,
    pub inks: Vec<(Ink, Instant)>,
    pub live: bool,
}

impl Scene {
    /// Apply one event; true when something visible changed.
    pub fn apply(&mut self, e: UiEvent, now: Instant) -> bool {
        match e {
            UiEvent::Label { label, .. } => {
                let color = match label.as_str() {
                    "Listening" => GREEN,
                    "Paused" | "Waiting" => AMBER,
                    "Error" => RED,
                    _ => BLUE,
                };
                let until = if matches!(label.as_str(), "Done" | "Paused") {
                    now + Duration::from_secs(DONE_SECS)
                } else {
                    now + Duration::from_secs(3600)
                };
                self.label = Some((label, color, until));
            }
            UiEvent::Say(text) => self.bubble = Some((text, now + Duration::from_secs(BUBBLE_SECS))),
            UiEvent::Transcript { role, text, .. } if role == "user" => {
                self.heard = Some((text, now + Duration::from_secs(BUBBLE_SECS)))
            }
            UiEvent::Transcript { text, .. } => self.bubble = Some((text, now + Duration::from_secs(BUBBLE_SECS))),
            UiEvent::Confirm { summary, countdown_s } => {
                self.confirm = Some((summary, now + Duration::from_secs_f64(countdown_s.clamp(1.0, 120.0))))
            }
            UiEvent::Target { x, y, label } => {
                self.target = Some((x, y, label, now + Duration::from_secs(TARGET_SECS)))
            }
            UiEvent::Ink(ink) if ink.shape == "clear" => self.inks.clear(),
            UiEvent::Ink(ink) => {
                let ttl = Duration::from_millis(ink.ttl_ms.unwrap_or(4000).min(60_000));
                self.inks.push((ink, now + ttl));
            }
            UiEvent::Live { on, error } => {
                self.live = on;
                if let Some(err) = error {
                    self.bubble = Some((err, now + Duration::from_secs(BUBBLE_SECS)));
                }
            }
            UiEvent::Error { message, .. } => {
                self.label = Some(("Error".into(), RED, now + Duration::from_secs(DONE_SECS)));
                self.bubble = Some((message, now + Duration::from_secs(BUBBLE_SECS)));
            }
            UiEvent::Task { state, .. } if state == "done" => {
                self.confirm = None;
            }
            _ => return false,
        }
        true
    }

    /// Drop what has expired; true when something went away.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.visible_count();
        if self.label.as_ref().is_some_and(|l| l.2 <= now) {
            self.label = None;
        }
        if self.bubble.as_ref().is_some_and(|b| b.1 <= now) {
            self.bubble = None;
        }
        if self.heard.as_ref().is_some_and(|b| b.1 <= now) {
            self.heard = None;
        }
        if self.confirm.as_ref().is_some_and(|c| c.1 <= now) {
            self.confirm = None;
        }
        if self.target.as_ref().is_some_and(|t| t.3 <= now) {
            self.target = None;
        }
        self.inks.retain(|(_, until)| *until > now);
        self.visible_count() != before
    }

    fn visible_count(&self) -> usize {
        [
            self.label.is_some(),
            self.bubble.is_some(),
            self.heard.is_some(),
            self.confirm.is_some(),
            self.target.is_some(),
        ]
        .iter()
        .filter(|b| **b)
        .count()
            + self.inks.len()
    }
}

fn run(mut w: x11::Window, rx: Receiver<UiEvent>) {
    let font = load_font();
    let mut scene = Scene::default();
    let mut dirty = true;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(e) => dirty |= scene.apply(e, Instant::now()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        while let Ok(e) = rx.try_recv() {
            dirty |= scene.apply(e, Instant::now());
        }
        dirty |= scene.expire(Instant::now());
        if dirty {
            let mut c = Canvas::new(w.width, w.height);
            draw(&mut c, &scene, font.as_ref(), w.origin);
            if let Err(e) = w.show(&c) {
                eprintln!("overlay: {e}");
                return;
            }
            dirty = false;
        }
    }
}

fn load_font() -> Option<FontVec> {
    let from_fc = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "sans-serif:bold"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .filter(|p| !p.is_empty());
    let candidates = from_fc.into_iter().chain([
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".to_string(),
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf".to_string(),
    ]);
    candidates
        .filter_map(|p| std::fs::read(p).ok())
        .find_map(|bytes| FontVec::try_from_vec(bytes).ok())
}

/// A premultiplied ARGB canvas (X11 32-bit ZPixmap, little endian).
pub struct Canvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u32>,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas {
            w,
            h,
            px: vec![0; (w * h) as usize],
        }
    }

    /// Blend `argb` (straight alpha) at `alpha` coverage 0..=1.
    fn blend(&mut self, x: i32, y: i32, argb: u32, coverage: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || coverage <= 0.0 {
            return;
        }
        let a = ((argb >> 24) as f32 / 255.0) * coverage.min(1.0);
        let i = (y as u32 * self.w + x as u32) as usize;
        let dst = self.px[i];
        let mix = |shift: u32| {
            let s = ((argb >> shift) & 0xff) as f32 * a;
            let d = ((dst >> shift) & 0xff) as f32 * (1.0 - a);
            ((s + d).round() as u32).min(255) << shift
        };
        let da = ((dst >> 24) & 0xff) as f32 / 255.0;
        let out_a = (((a + da * (1.0 - a)) * 255.0).round() as u32).min(255) << 24;
        self.px[i] = out_a | mix(16) | mix(8) | mix(0);
    }

    pub fn fill_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, argb: u32) {
        for yy in y..y + h {
            for xx in x..x + w {
                let dx = if xx < x + r {
                    x + r - xx
                } else if xx >= x + w - r {
                    xx - (x + w - r - 1)
                } else {
                    0
                };
                let dy = if yy < y + r {
                    y + r - yy
                } else if yy >= y + h - r {
                    yy - (y + h - r - 1)
                } else {
                    0
                };
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                let cov = if dx > 0 && dy > 0 {
                    (r as f32 + 0.5 - d).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                self.blend(xx, yy, argb, cov);
            }
        }
    }

    pub fn ring(&mut self, cx: f64, cy: f64, r: f64, width: f64, argb: u32) {
        let (x0, x1) = ((cx - r - width) as i32, (cx + r + width) as i32 + 1);
        let (y0, y1) = ((cy - r - width) as i32, (cy + r + width) as i32 + 1);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
                let cov = (width / 2.0 + 0.5 - (d - r).abs()).clamp(0.0, 1.0);
                self.blend(x, y, argb, cov as f32);
            }
        }
    }

    pub fn disc(&mut self, cx: f64, cy: f64, r: f64, argb: u32) {
        for y in (cy - r) as i32..(cy + r) as i32 + 1 {
            for x in (cx - r) as i32..(cx + r) as i32 + 1 {
                let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
                self.blend(x, y, argb, (r + 0.5 - d).clamp(0.0, 1.0) as f32);
            }
        }
    }

    pub fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, width: f64, argb: u32) {
        let (minx, maxx) = (x1.min(x2) - width, x1.max(x2) + width);
        let (miny, maxy) = (y1.min(y2) - width, y1.max(y2) + width);
        let (dx, dy) = (x2 - x1, y2 - y1);
        let len2 = (dx * dx + dy * dy).max(1e-9);
        for y in miny as i32..maxy as i32 + 1 {
            for x in minx as i32..maxx as i32 + 1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let t = (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0);
                let d = ((px - x1 - t * dx).powi(2) + (py - y1 - t * dy).powi(2)).sqrt();
                self.blend(x, y, argb, (width / 2.0 + 0.5 - d).clamp(0.0, 1.0) as f32);
            }
        }
    }

    pub fn stroke_rect(&mut self, x: f64, y: f64, w: f64, h: f64, width: f64, argb: u32) {
        self.line(x, y, x + w, y, width, argb);
        self.line(x + w, y, x + w, y + h, width, argb);
        self.line(x + w, y + h, x, y + h, width, argb);
        self.line(x, y + h, x, y, width, argb);
    }
}

/// Text width in pixels at `size`.
fn text_width(font: &FontVec, size: f32, text: &str) -> f32 {
    let f = font.as_scaled(PxScale::from(size));
    text.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
}

fn draw_text(c: &mut Canvas, font: &FontVec, size: f32, x: f32, baseline: f32, text: &str, argb: u32) {
    let f = font.as_scaled(PxScale::from(size));
    let mut pen = x;
    for ch in text.chars() {
        let id = f.glyph_id(ch);
        let glyph = id.with_scale_and_position(PxScale::from(size), ab_glyph::point(pen, baseline));
        pen += f.h_advance(id);
        if let Some(outline) = font.outline_glyph(glyph) {
            let b = outline.px_bounds();
            outline.draw(|gx, gy, cov| c.blend(b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, argb, cov));
        }
    }
}

/// Wrap `text` into lines no wider than `max` pixels, at most `lines` lines.
pub fn wrap(font: &FontVec, size: f32, text: &str, max: f32, lines: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.replace("\\n", " ").split_whitespace() {
        let next = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if text_width(font, size, &next) > max && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.len() > lines {
        out.truncate(lines);
        if let Some(last) = out.last_mut() {
            last.push('…');
        }
    }
    out
}

/// A pill with text, its top-left at (x, y); returns its size.
fn pill(c: &mut Canvas, font: &FontVec, x: i32, y: i32, text: &str, bg: u32) -> (i32, i32) {
    let size = 17.0;
    let w = text_width(font, size, text) as i32 + 28;
    let h = 32;
    c.fill_round_rect(x, y, w, h, 16, bg);
    draw_text(c, font, size, x as f32 + 14.0, y as f32 + 22.0, text, 0xffff_ffff);
    (w, h)
}

fn draw(c: &mut Canvas, s: &Scene, font: Option<&FontVec>, origin: (i32, i32)) {
    let to_local = |x: f64, y: f64| (x - origin.0 as f64, y - origin.1 as f64);
    // Ink: shapes in global points (the brain mapped them).
    for (ink, _) in &s.inks {
        let p = |k: &str| ink.params.get(k).and_then(|v| v.as_f64());
        let color = ink.color.as_deref().and_then(parse_color).unwrap_or(INK);
        match ink.shape.as_str() {
            "circle" => {
                if let (Some(x), Some(y)) = (p("x"), p("y")) {
                    let (w, h) = (p("w").unwrap_or(p("r").unwrap_or(20.0) * 2.0), p("h").unwrap_or(0.0));
                    let r = w.max(h) / 2.0;
                    let (cx, cy) = if p("r").is_some() {
                        to_local(x, y)
                    } else {
                        to_local(x + r, y + r)
                    };
                    c.ring(cx, cy, r, 3.0, color);
                }
            }
            "rect" | "box" | "highlight" => {
                if let (Some(x), Some(y), Some(w), Some(h)) = (p("x"), p("y"), p("w"), p("h")) {
                    let (lx, ly) = to_local(x, y);
                    c.stroke_rect(lx, ly, w, h, 3.0, color);
                }
            }
            "arrow" | "line" => {
                if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (p("x1"), p("y1"), p("x2"), p("y2")) {
                    let (a, b) = to_local(x1, y1);
                    let (d, e) = to_local(x2, y2);
                    c.line(a, b, d, e, 4.0, color);
                    if ink.shape == "arrow" {
                        let ang = (e - b).atan2(d - a);
                        for side in [-0.5f64, 0.5] {
                            let t = ang + std::f64::consts::PI + side;
                            c.line(d, e, d + 16.0 * t.cos(), e + 16.0 * t.sin(), 4.0, color);
                        }
                    }
                }
            }
            "text" => {
                if let (Some(x), Some(y), Some(f), Some(t)) =
                    (p("x"), p("y"), font, ink.params.get("text").and_then(|v| v.as_str()))
                {
                    let (lx, ly) = to_local(x, y);
                    pill(c, f, lx as i32, ly as i32, t, 0xe020_2020);
                }
            }
            _ => {}
        }
    }
    // Where the next action lands.
    if let Some((x, y, label, _)) = &s.target {
        let (lx, ly) = to_local(*x, *y);
        c.ring(lx, ly, 18.0, 4.0, BLUE);
        c.disc(lx, ly, 5.0, BLUE);
        if let (Some(f), Some(l)) = (font, label) {
            pill(c, f, lx as i32 + 26, ly as i32 - 16, l, 0xe042_85ff);
        }
    }
    let Some(f) = font else { return };
    let (w, h) = (c.w as i32, c.h as i32);
    // State pill, top center, with a white dot drawn before the text.
    let state = match (&s.label, s.live) {
        (Some((label, color, _)), true) => Some((format!("{label} · Live"), *color)),
        (Some((label, color, _)), false) => Some((label.clone(), *color)),
        (None, true) => Some(("Live".to_string(), GREEN)),
        (None, false) => None,
    };
    if let Some((text, color)) = state {
        let padded = format!("    {text}");
        let tw = text_width(f, 17.0, &padded) as i32 + 28;
        let x = (w - tw) / 2;
        pill(c, f, x, 18, &padded, (color & 0x00ff_ffff) | 0xe000_0000);
        c.disc(x as f64 + 20.0, 34.0, 5.0, 0xffff_ffff);
    }
    // Confirmation pill, above the bubble.
    let mut bottom = h - 40;
    if let Some((summary, until)) = &s.confirm {
        let left = until.saturating_duration_since(Instant::now()).as_secs();
        let text = format!("Asks before: {summary}  ({left} s, answer in the terminal)");
        let tw = text_width(f, 17.0, &text) as i32 + 28;
        bottom -= 40;
        pill(c, f, w - tw - 30, bottom, &text, 0xf0f5_a623);
    }
    // Reply bubble, bottom right; what the user said above it.
    if let Some((text, _)) = &s.bubble {
        let lines = wrap(f, 18.0, text, 460.0, 6);
        let bh = lines.len() as i32 * 26 + 24;
        bottom -= bh + 10;
        c.fill_round_rect(w - 530, bottom, 500, bh, 18, 0xeb1c_1c1e);
        for (i, line) in lines.iter().enumerate() {
            draw_text(
                c,
                f,
                18.0,
                (w - 510) as f32,
                (bottom + 32 + i as i32 * 26) as f32,
                line,
                0xffff_ffff,
            );
        }
    }
    if let Some((text, _)) = &s.heard {
        let line = wrap(f, 16.0, &format!("You: {text}"), 460.0, 2).join(" ");
        let tw = text_width(f, 16.0, &line) as i32 + 28;
        bottom -= 42;
        c.fill_round_rect(w - tw - 30, bottom, tw, 32, 16, 0xd034_c759);
        draw_text(
            c,
            f,
            16.0,
            (w - tw - 16) as f32,
            (bottom + 22) as f32,
            &line,
            0xffff_ffff,
        );
    }
}

/// "#4285ff" or "#4285ffcc" -> ARGB.
pub fn parse_color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(0xff00_0000 | v),
        8 => Some((v & 0xff) << 24 | v >> 8),
        _ => None,
    }
}

mod x11 {
    use x11rb::connection::Connection;
    use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
    use x11rb::protocol::xproto::{
        ColormapAlloc, ConfigureWindowAux, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask, ImageFormat,
        StackMode, VisualClass, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;

    pub struct Window {
        conn: RustConnection,
        win: u32,
        gc: u32,
        pub width: u32,
        pub height: u32,
        /// Global position of the window's top-left (the root's, 0 0).
        pub origin: (i32, i32),
    }

    impl Window {
        pub fn open() -> Result<Window, String> {
            let (conn, screen_num) = x11rb::connect(None).map_err(|e| format!("X11: {e}"))?;
            let screen = &conn.setup().roots[screen_num];
            let (root, width, height) = (
                screen.root,
                screen.width_in_pixels as u32,
                screen.height_in_pixels as u32,
            );
            let visual = screen
                .allowed_depths
                .iter()
                .filter(|d| d.depth == 32)
                .flat_map(|d| d.visuals.iter())
                .find(|v| v.class == VisualClass::TRUE_COLOR)
                .map(|v| v.visual_id)
                .ok_or("no 32-bit visual (is a compositor running?)")?;
            let cmap = conn.generate_id().map_err(|e| e.to_string())?;
            conn.create_colormap(ColormapAlloc::NONE, cmap, root, visual)
                .map_err(|e| e.to_string())?;
            let win = conn.generate_id().map_err(|e| e.to_string())?;
            let aux = CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(0)
                .border_pixel(0)
                .colormap(cmap)
                .event_mask(EventMask::EXPOSURE);
            conn.create_window(
                32,
                win,
                root,
                0,
                0,
                width as u16,
                height as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                visual,
                &aux,
            )
            .map_err(|e| e.to_string())?
            .check()
            .map_err(|e| format!("overlay window: {e}"))?;
            // Click-through: an empty input region.
            conn.shape_rectangles(
                SO::SET,
                SK::INPUT,
                x11rb::protocol::xproto::ClipOrdering::UNSORTED,
                win,
                0,
                0,
                &[],
            )
            .map_err(|e| e.to_string())?;
            let gc = conn.generate_id().map_err(|e| e.to_string())?;
            conn.create_gc(gc, win, &CreateGCAux::new())
                .map_err(|e| e.to_string())?;
            conn.map_window(win).map_err(|e| e.to_string())?;
            conn.flush().map_err(|e| e.to_string())?;
            Ok(Window {
                conn,
                win,
                gc,
                width,
                height,
                origin: (0, 0),
            })
        }

        /// Put the canvas on screen, in strips that fit a request.
        pub fn show(&mut self, c: &super::Canvas) -> Result<(), String> {
            let max = x11rb::connection::RequestConnection::maximum_request_bytes(&self.conn)
                .saturating_sub(64)
                .max(4096);
            let row_bytes = (c.w * 4) as usize;
            let rows = (max / row_bytes).clamp(1, c.h as usize);
            let bytes: Vec<u8> = c.px.iter().flat_map(|p| p.to_le_bytes()).collect();
            let mut y = 0usize;
            while y < c.h as usize {
                let n = rows.min(c.h as usize - y);
                self.conn
                    .put_image(
                        ImageFormat::Z_PIXMAP,
                        self.win,
                        self.gc,
                        c.w as u16,
                        n as u16,
                        0,
                        y as i16,
                        0,
                        32,
                        &bytes[y * row_bytes..(y + n) * row_bytes],
                    )
                    .map_err(|e| e.to_string())?;
                y += n;
            }
            self.conn
                .configure_window(self.win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))
                .map_err(|e| e.to_string())?;
            self.conn.flush().map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_scene_follows_events_and_expires() {
        let t0 = Instant::now();
        let mut s = Scene::default();
        assert!(s.apply(
            UiEvent::Label {
                label: "Listening".into(),
                detail: None
            },
            t0
        ));
        assert!(s.apply(UiEvent::Say("Opening Firefox".into()), t0));
        assert!(s.apply(
            UiEvent::Target {
                x: 10.0,
                y: 20.0,
                label: None
            },
            t0
        ));
        assert!(s.apply(
            UiEvent::Ink(Ink {
                shape: "circle".into(),
                params: json!({"x": 1, "y": 2, "w": 28, "h": 28}),
                color: None,
                ttl_ms: Some(900)
            }),
            t0
        ));
        assert_eq!(s.label.as_ref().unwrap().1, GREEN);
        assert!(!s.expire(t0));
        assert!(s.expire(t0 + Duration::from_secs(1)), "the ink went away");
        assert!(s.inks.is_empty());
        s.expire(t0 + Duration::from_secs(10));
        assert!(s.bubble.is_none() && s.target.is_none());
        assert!(s.label.is_some(), "Listening stays until the state changes");
        assert!(s.apply(
            UiEvent::Ink(Ink {
                shape: "clear".into(),
                params: json!({}),
                color: None,
                ttl_ms: None
            }),
            t0
        ));
    }

    #[test]
    fn drawing_stays_inside_the_canvas() {
        let mut c = Canvas::new(64, 48);
        c.ring(60.0, 40.0, 20.0, 3.0, BLUE);
        c.line(-10.0, -10.0, 100.0, 100.0, 4.0, INK);
        c.fill_round_rect(-5, -5, 200, 200, 10, 0x8000_0000);
        assert!(c.px.iter().any(|p| *p != 0));
        assert_eq!(parse_color("#4285ff"), Some(0xff42_85ff));
        assert_eq!(parse_color("#4285ff80"), Some(0x8042_85ff));
        assert_eq!(parse_color("blue"), None);
    }
}
