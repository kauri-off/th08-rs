//! Touch layout editing and its Scene over the held game frame.

use super::overlay::label;
use super::touch::{Control, Ctl, Screen, TouchConfig, TouchLayout, TouchSource};
use crate::i18n::{self, Lang};
use th08_render::gfx::{BlitOptions, SafeArea};
use th08_ui::scene::{Arrow, Color, Dir, Face, Hit, Polygon, Rect, Ring, Round, Scene, Text};
use th08_ui::text::Measure;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};

const ACCENT: Color = Color::rgb(255, 120, 160);
const TEXT: Color = Color::rgb(245, 232, 237);
const MUTED: Color = Color::rgb(203, 181, 190);
const PANEL: Color = Color::rgb(32, 21, 25);
const CELL: Color = Color::rgb(57, 38, 45);
const EDGE: Color = Color::rgb(114, 80, 93);

const HEADER: u32 = 16;
const PANEL_BG: u32 = 17;
const WIDTH: u32 = 18;
const HEIGHT: u32 = 19;
const OPACITY: u32 = 20;
const VISIBLE: u32 = 21;
const RESET: u32 = 22;
const MIRROR: u32 = 23;
const CANCEL: u32 = 24;
const SAVE: u32 = 25;
const VALUE_OFFSET: u32 = 32;

pub enum EditOut {
    Save(TouchLayout),
    Cancel,
}

pub struct TouchEdit {
    src: TouchSource,
    selected: Option<Ctl>,
    focus: Option<u32>,
    numeric: Option<String>,
    panel_at: Option<[f32; 2]>,
    collapsed: bool,
    geometry: Option<Geometry>,
    shown: Option<Scene>,
    shown_blit: Option<BlitOptions>,
    grab: Option<Grab>,
    fingers: Vec<Touch>,
    unfocused: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    size: (u32, u32),
    density: f64,
    safe: SafeArea,
    scale: f32,
}

struct Grab {
    hit: Hit,
    last: [f32; 2],
    dragged: bool,
}

impl TouchEdit {
    pub fn new(cfg: TouchConfig) -> Self {
        Self {
            src: TouchSource::new(cfg),
            selected: None,
            focus: None,
            numeric: None,
            panel_at: None,
            collapsed: false,
            geometry: None,
            shown: None,
            shown_blit: None,
            grab: None,
            fingers: Vec::new(),
            unfocused: false,
        }
    }

    fn layout(&self) -> &TouchLayout {
        &self.src.cfg.layout
    }

    pub fn set_window(&mut self, size: (u32, u32), density: f64, safe: SafeArea, scale: f32) {
        let geometry = Geometry {
            size,
            density,
            safe,
            scale,
        };
        if self.geometry.replace(geometry) != Some(geometry) {
            self.src.set_window(size.0, size.1, density, safe);
            self.invalidate();
        }
    }

    pub fn presented(&mut self, scene: Scene, blit: BlitOptions) {
        self.shown = Some(scene);
        self.shown_blit = Some(blit);
    }

    pub fn blit_needs_frame(&self, blit: BlitOptions) -> bool {
        self.shown_blit.is_some_and(|shown| shown != blit)
    }

    fn invalidate(&mut self) {
        self.shown = None;
        self.grab = None;
        self.fingers.clear();
    }

    fn selected(&self) -> Option<Control> {
        let ctl = self.selected?;
        self.layout()
            .controls(self.src.landscape())
            .iter()
            .copied()
            .find(|c| c.ctl == ctl)
    }

    fn safe(&self, scale: f32) -> Rect {
        let [x, y, w, h] = self.src.rect().map(|v| v / scale);
        Rect::new(x, y, w, h)
    }

    pub fn scene(&self, lang: Lang, measure: &dyn Measure) -> Scene {
        let Geometry {
            size: (w, h),
            scale,
            ..
        } = self.geometry.expect("editor window");
        let mut scene = Scene::new(scale);
        let safe = self.safe(scale);
        scene.rect(
            Rect::new(0.0, 0.0, w as f32 / scale, h as f32 / scale),
            Color::rgba(0, 0, 0, 90),
        );
        scene.polygon(
            quad(safe),
            Color::rgba(0, 0, 0, 0),
            Some(Ring {
                color: Color::WHITE.fade(0.35),
                width: scale,
            }),
        );
        scene.clipped(safe, |scene| {
            let controls = self.layout().controls(self.src.landscape());
            let moves = controls.iter().filter(|c| c.ctl == Ctl::Move);
            let buttons = controls.iter().filter(|c| c.ctl != Ctl::Move);
            for c in moves.chain(buttons).filter(|c| self.src.uses(c.ctl)) {
                let tag = Ctl::ALL
                    .iter()
                    .position(|&ctl| ctl == c.ctl)
                    .expect("control tag");
                self.draw_control(scene, measure, lang, c, tag as u32);
            }
            self.draw_panel(scene, safe, measure, lang);
        });
        scene
    }

    fn draw_control(
        &self,
        scene: &mut Scene,
        measure: &dyn Measure,
        lang: Lang,
        c: &Control,
        tag: u32,
    ) {
        let p = self.src.place(c);
        let [x, y] = p.centre.map(|v| v / scene.scale);
        let [w, h] = p.half.map(|v| v / scene.scale);
        let r = Rect::new(x - w, y - h, w * 2.0, h * 2.0);
        let shown = if c.visible { 1.0 } else { 0.35 };
        let a = (self.src.cfg.opacity * c.opacity).max(0.25) * shown;
        let zone = c.ctl == Ctl::Move;
        let selected = self.selected == Some(c.ctl);
        if zone {
            scene.polygon(
                quad(r),
                Color::WHITE.fade(a * 0.1),
                Some(Ring {
                    color: if selected {
                        ACCENT
                    } else {
                        Color::WHITE.fade(a * 0.6)
                    },
                    width: (if selected { 3.0 } else { 2.0 }) * scene.scale,
                }),
            );
        } else {
            round(scene, r, w, Color::WHITE.fade(a * 0.18), None);
            round(
                scene,
                r,
                w,
                Color::WHITE.fade(a * 0.8),
                Some(2.0 * scene.scale),
            );
            if selected {
                round(scene, r, w, ACCENT, Some(3.0 * scene.scale));
            }
        }
        let label = label(lang, c.ctl, Screen::Play);
        let title = if c.visible {
            label.to_owned()
        } else {
            format!("× {label}")
        };
        let size = if zone {
            18.0
        } else {
            (w * 0.42).clamp(8.0, 28.0)
        };
        centre_text(
            scene,
            measure,
            r,
            &title,
            size,
            Color::WHITE.fade(a.max(0.3) * 1.6),
        );
        if let Some(hit) = intersect(r, self.safe(scene.scale)) {
            scene.hit(hit, tag);
        }
    }

    fn draw_panel(&self, scene: &mut Scene, safe: Rect, measure: &dyn Measure, lang: Lang) {
        let word = |key| i18n::ui(lang, key);
        let selected = self.selected();
        let (panel, unit, columns) = self.panel_rect(safe, selected);
        let [x, y, w] = [panel.x, panel.y, panel.w];
        scene.hit(panel, PANEL_BG);
        round(scene, panel, 9.0 * unit, PANEL, None);
        round(scene, panel, 9.0 * unit, EDGE, Some(scene.scale));
        let header = Rect::new(x, y, w, 42.0 * unit);
        self.cell(
            scene,
            measure,
            header,
            HEADER,
            word("touch_edit"),
            18.0 * unit,
        );
        scene.arrow(Arrow {
            x: x + 12.0 * unit,
            y: y + 17.0 * unit,
            size: 8.0 * unit,
            dir: if self.collapsed {
                Dir::Right
            } else {
                Dir::Down
            },
            color: MUTED,
            ring: None,
        });
        if self.collapsed {
            return;
        }
        let orient = Rect::new(x, y + header.h, w, 22.0 * unit);
        let orientation = if self.src.landscape() {
            "touch_landscape"
        } else {
            "touch_portrait"
        };
        centre_text(
            scene,
            measure,
            orient,
            word(orientation),
            14.0 * unit,
            MUTED,
        );
        let mut row = Rect::new(
            x + 8.0 * unit,
            orient.y + orient.h,
            w - 16.0 * unit,
            40.0 * unit,
        );
        if let Some(c) = selected {
            let name = label(lang, c.ctl, Screen::Play);
            centre_text(
                scene,
                measure,
                Rect::new(row.x, row.y, row.w, 22.0 * unit),
                name,
                16.0 * unit,
                TEXT,
            );
            row.y += 22.0 * unit;
            for (tag, caption) in [
                (WIDTH, word("touch_size")),
                (HEIGHT, word("touch_size")),
                (OPACITY, word("touch_opacity")),
            ] {
                if let Some(slider) = Slider::of(tag, c) {
                    self.slider(scene, measure, row, caption, &slider, unit);
                    row.y += row.h;
                }
            }
            let mark = if c.visible { "[x]" } else { "[ ]" };
            self.cell(
                scene,
                measure,
                row,
                VISIBLE,
                &format!("{mark} {}", word("touch_shown")),
                15.0 * unit,
            );
        } else {
            centre_text(scene, measure, row, word("touch_hint"), 15.0 * unit, TEXT);
        }
        row.y += row.h + 4.0 * unit;
        let button_w = row.w / columns as f32;
        for (i, (tag, key)) in [
            (RESET, "touch_reset"),
            (MIRROR, "touch_mirror"),
            (CANCEL, "cancel"),
            (SAVE, "save"),
        ]
        .into_iter()
        .enumerate()
        {
            let button = Rect::new(
                row.x + (i % columns) as f32 * button_w,
                row.y + (i / columns) as f32 * row.h,
                button_w - 3.0 * unit,
                row.h - 3.0 * unit,
            );
            self.cell(scene, measure, button, tag, word(key), 15.0 * unit);
        }
    }

    fn panel_rect(&self, safe: Rect, selected: Option<Control>) -> (Rect, f32, usize) {
        let unit = (safe.w / 300.0).min(safe.h / 338.0).min(1.0);
        let width = (safe.w - 16.0 * unit).min(476.0 * unit);
        let columns = if width >= 400.0 * unit { 4 } else { 2 };
        let height = if self.collapsed {
            42.0
        } else {
            let rows = match selected.map(|c| c.ctl) {
                Some(Ctl::Move) => 4.0,
                Some(_) => 3.0,
                None => 1.0,
            };
            76.0 + 40.0 * (rows + (4 / columns) as f32)
                + if selected.is_some() { 22.0 } else { 0.0 }
        } * unit;
        let [x, y] = self
            .panel_at
            .unwrap_or([safe.x + (safe.w - width) / 2.0, safe.y + 8.0 * unit]);
        let x = x.clamp(safe.x, (safe.x + safe.w - width).max(safe.x));
        let y = y.clamp(safe.y, (safe.y + safe.h - height).max(safe.y));
        (Rect::new(x, y, width, height), unit, columns)
    }

    fn cell(
        &self,
        scene: &mut Scene,
        measure: &dyn Measure,
        rect: Rect,
        tag: u32,
        text: &str,
        size: f32,
    ) {
        let color = if self.grab.as_ref().is_some_and(|g| g.hit.tag == tag) {
            EDGE
        } else if tag == SAVE {
            ACCENT
        } else {
            CELL
        };
        round(scene, rect, 5.0, color, None);
        if self.focus == Some(tag) {
            round(
                scene,
                rect,
                5.0,
                if tag == SAVE { Color::WHITE } else { ACCENT },
                Some(2.0 * scene.scale),
            );
        }
        let label_rect = if tag == HEADER {
            Rect::new(rect.x + 20.0, rect.y, (rect.w - 40.0).max(1.0), rect.h)
        } else {
            rect
        };
        centre_text(
            scene,
            measure,
            label_rect,
            text,
            size,
            if tag == SAVE { PANEL } else { TEXT },
        );
        scene.hit(rect, tag);
    }

    fn slider(
        &self,
        scene: &mut Scene,
        measure: &dyn Measure,
        row: Rect,
        caption: &str,
        slider: &Slider,
        unit: f32,
    ) {
        let label_w = row.w * 0.23;
        let value_w = 58.0 * unit;
        let track = Rect::new(row.x + label_w, row.y, row.w - label_w - value_w, row.h);
        let rail = Rect::new(
            track.x,
            track.y + (track.h - 6.0 * unit) / 2.0,
            track.w,
            6.0 * unit,
        );
        let fill = Rect::new(rail.x, rail.y, rail.w * slider.fraction(), rail.h);
        round(scene, rail, 3.0 * unit, EDGE, None);
        round(scene, fill, 3.0 * unit, ACCENT, None);
        let knob = 12.0 * unit;
        round(
            scene,
            Rect::new(
                fill.x + fill.w - knob / 2.0,
                rail.y - rail.h / 2.0,
                knob,
                knob,
            ),
            knob / 2.0,
            TEXT,
            None,
        );
        if self.focus == Some(slider.tag) {
            round(scene, track, 5.0, ACCENT, Some(2.0 * scene.scale));
        }
        let mut label = Rect::new(row.x, row.y, label_w, row.h);
        if slider.ctl == Ctl::Move && matches!(slider.tag, WIDTH | HEIGHT) {
            let mid = row.y + row.h / 2.0;
            let marks = if slider.tag == WIDTH {
                [(1.0, -2.5, Dir::Left), (7.0, -2.5, Dir::Right)]
            } else {
                [(4.0, -5.5, Dir::Up), (4.0, 0.5, Dir::Down)]
            };
            for (x, y, dir) in marks {
                scene.arrow(Arrow {
                    x: row.x + x * unit,
                    y: mid + y * unit,
                    size: 5.0 * unit,
                    dir,
                    color: MUTED,
                    ring: None,
                });
            }
            label.x += 14.0 * unit;
            label.w -= 14.0 * unit;
        }
        centre_text(scene, measure, label, caption, 15.0 * unit, MUTED);
        let value = Rect::new(
            track.x + track.w + 4.0 * unit,
            row.y + 4.0 * unit,
            value_w - 4.0 * unit,
            row.h - 8.0 * unit,
        );
        let tag = slider.tag + VALUE_OFFSET;
        let text = if self.focus == Some(tag) {
            self.numeric.as_ref().filter(|v| !v.is_empty()).cloned()
        } else {
            None
        }
        .unwrap_or_else(|| format!("{:.1} {}", slider.value, slider.unit));
        scene.hit(track, slider.tag);
        self.cell(scene, measure, value, tag, &text, 14.0 * unit);
    }

    #[expect(clippy::disallowed_methods, reason = "zoom is UI-only")]
    pub fn on_event(
        &mut self,
        event: &WindowEvent,
        mouse: Option<[f32; 2]>,
        mods: ModifiersState,
    ) -> (bool, Option<EditOut>) {
        match event {
            WindowEvent::Focused(focused) => {
                self.unfocused = !focused;
                self.commit_numeric();
                self.invalidate();
                return (true, None);
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.invalidate();
                return (true, None);
            }
            _ => {}
        }
        if self.unfocused || self.shown.is_none() {
            return (false, None);
        }
        if let WindowEvent::Touch(touch) = event {
            return self.touch(*touch);
        }
        match event {
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(
                    event.physical_key,
                    event.text.as_deref(),
                    mods.shift_key(),
                    event.repeat,
                )
            }
            _ if !self.fingers.is_empty() => (false, None),
            WindowEvent::CursorMoved { .. } => (mouse.is_some_and(|p| self.motion(p)), None),
            WindowEvent::CursorLeft { .. } => (self.grab.take().is_some(), None),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => mouse.map_or((false, None), |p| match state {
                ElementState::Pressed => (self.down(p), None),
                ElementState::Released => self.up(p),
            }),
            WindowEvent::PinchGesture { delta, .. } => (self.scale((*delta as f32).exp()), None),
            WindowEvent::MouseWheel { delta, .. }
                if mods.control_key() || (cfg!(target_os = "macos") && mods.super_key()) =>
            {
                let scale = self.shown.as_ref().expect("shown editor").scale;
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 40.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / scale,
                };
                (self.scale((dy / 200.0).exp()), None)
            }
            _ => (false, None),
        }
    }

    fn touch(&mut self, t: Touch) -> (bool, Option<EditOut>) {
        let index = self
            .fingers
            .iter()
            .position(|f| f.device_id == t.device_id && f.id == t.id);
        let at = t.location.cast::<f32>().into();
        match (t.phase, index) {
            (TouchPhase::Started, None) if self.fingers.len() < 2 => {
                if self.fingers.is_empty() && self.grab.is_some() {
                    return (false, None);
                }
                self.fingers.push(t);
                if self.fingers.len() == 2 {
                    (self.grab.take().is_some(), None)
                } else {
                    (self.down(at), None)
                }
            }
            (TouchPhase::Moved, Some(i)) => {
                let gap = self.finger_gap();
                self.fingers[i] = t;
                match (gap, self.finger_gap()) {
                    (Some(before), Some(after)) if before > 0.0 => {
                        (self.scale(after / before), None)
                    }
                    _ => (self.motion(at), None),
                }
            }
            (TouchPhase::Ended, Some(i)) => {
                self.fingers.remove(i);
                self.up(at)
            }
            (TouchPhase::Cancelled, Some(_)) => {
                self.invalidate();
                (true, None)
            }
            _ => (false, None),
        }
    }

    #[expect(clippy::disallowed_methods, reason = "gesture distance is UI-only")]
    fn finger_gap(&self) -> Option<f32> {
        let [a, b] = self.fingers.as_slice() else {
            return None;
        };
        Some((a.location.x - b.location.x).hypot(a.location.y - b.location.y) as f32)
    }

    fn point(&self, at: [f32; 2]) -> [f32; 2] {
        let scale = self.shown.as_ref().expect("shown editor").scale;
        at.map(|v| v / scale)
    }

    fn down(&mut self, px: [f32; 2]) -> bool {
        if self.grab.is_some() {
            return false;
        }
        self.commit_numeric();
        let at = self.point(px);
        let Some(hit) = self.shown.as_ref().and_then(|s| s.hit_at(at[0], at[1])) else {
            return false;
        };
        if let Some(ctl) = control_tag(hit.tag) {
            self.selected = Some(ctl);
            self.focus = None;
        } else if hit.tag != PANEL_BG {
            self.focus = Some(hit.tag);
        }
        self.grab = Some(Grab {
            hit,
            last: at,
            dragged: false,
        });
        self.set_track(hit, at[0]);
        true
    }

    fn motion(&mut self, px: [f32; 2]) -> bool {
        let at = self.point(px);
        let Some(g) = &mut self.grab else {
            return false;
        };
        let [dx, dy] = [at[0] - g.last[0], at[1] - g.last[1]];
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        let hit = g.hit;
        let track = matches!(hit.tag, WIDTH | HEIGHT | OPACITY);
        if !g.dragged && !track && dx.abs().max(dy.abs()) < 6.0 {
            return false;
        }
        g.dragged = true;
        g.last = at;
        if let Some(ctl) = control_tag(hit.tag) {
            let scale = self.shown.as_ref().expect("shown editor").scale;
            self.src.edit_move(ctl, [dx * scale, dy * scale]);
            return true;
        }
        if hit.tag == HEADER {
            let safe = self.safe(self.shown.as_ref().expect("shown editor").scale);
            let (panel, _, _) = self.panel_rect(safe, self.selected());
            self.panel_at = Some([panel.x + dx, panel.y + dy]);
            return true;
        }
        self.set_track(hit, at[0])
    }

    fn up(&mut self, px: [f32; 2]) -> (bool, Option<EditOut>) {
        self.motion(px);
        let Some(g) = self.grab.take() else {
            return (false, None);
        };
        let [x, y] = self.point(px);
        let inside = self
            .shown
            .as_ref()
            .and_then(|s| s.hit_at(x, y))
            .is_some_and(|h| h.tag == g.hit.tag);
        (
            true,
            if !g.dragged && inside && !matches!(g.hit.tag, WIDTH | HEIGHT | OPACITY) {
                self.activate(g.hit.tag)
            } else {
                None
            },
        )
    }

    fn scale(&mut self, factor: f32) -> bool {
        if let Some(c) = self.selected
            && factor.is_finite()
            && factor > 0.0
            && factor != 1.0
        {
            self.src.edit_scale(c, factor);
            return true;
        }
        false
    }

    fn set_track(&mut self, hit: Hit, x: f32) -> bool {
        let Some(slider) = self.selected().and_then(|c| Slider::of(hit.tag, c)) else {
            return false;
        };
        let t = ((x - hit.rect.x) / hit.rect.w).clamp(0.0, 1.0);
        slider.set(&mut self.src, slider.lo + (slider.hi - slider.lo) * t);
        true
    }

    fn commit_numeric(&mut self) {
        if let Some(text) = self.numeric.take() {
            let tag = self.focus.expect("numeric field focus") - VALUE_OFFSET;
            self.focus = Some(tag);
            if let Some(slider) = self.selected().and_then(|c| Slider::of(tag, c))
                && let Ok(value) = text.parse::<f32>()
            {
                slider.set(&mut self.src, value);
            }
        }
    }

    fn key(
        &mut self,
        key: PhysicalKey,
        text: Option<&str>,
        shift: bool,
        repeat: bool,
    ) -> (bool, Option<EditOut>) {
        if let Some(value) = &mut self.numeric {
            match key {
                PhysicalKey::Code(KeyCode::Backspace) => {
                    value.pop();
                    return (true, None);
                }
                PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => {
                    self.commit_numeric();
                    return (true, None);
                }
                PhysicalKey::Code(KeyCode::Tab) => self.commit_numeric(),
                _ if let Some(text) = text
                    && text
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
                    && value.len() < 12 =>
                {
                    value.push_str(&text.replace(',', "."));
                    return (true, None);
                }
                _ => return (false, None),
            }
        }
        match key {
            PhysicalKey::Code(KeyCode::Tab) => {
                let tags: Vec<u32> = self
                    .shown
                    .as_ref()
                    .expect("shown editor")
                    .hits
                    .iter()
                    .map(|h| h.tag)
                    .filter(|&tag| (HEADER..VALUE_OFFSET).contains(&tag) && tag != PANEL_BG)
                    .collect();
                let current = tags.iter().position(|&tag| Some(tag) == self.focus);
                let next = if shift {
                    current
                        .unwrap_or(0)
                        .checked_sub(1)
                        .unwrap_or(tags.len() - 1)
                } else {
                    current.map_or(0, |i| (i + 1) % tags.len())
                };
                self.focus = Some(tags[next]);
                (true, None)
            }
            PhysicalKey::Code(KeyCode::Space | KeyCode::Enter | KeyCode::NumpadEnter)
                if !repeat =>
            {
                self.focus
                    .map_or((false, None), |tag| (true, self.activate(tag)))
            }
            PhysicalKey::Code(
                KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::ArrowUp | KeyCode::ArrowDown,
            ) => {
                let Some(slider) = self
                    .focus
                    .zip(self.selected())
                    .and_then(|(tag, c)| Slider::of(tag, c))
                else {
                    return (false, None);
                };
                let step = if matches!(
                    key,
                    PhysicalKey::Code(KeyCode::ArrowLeft | KeyCode::ArrowDown)
                ) {
                    -1.0
                } else {
                    1.0
                };
                slider.set(&mut self.src, slider.value + step);
                (true, None)
            }
            _ => (false, None),
        }
    }

    fn activate(&mut self, tag: u32) -> Option<EditOut> {
        let land = self.src.landscape();
        match tag {
            HEADER => self.collapsed = !self.collapsed,
            WIDTH | HEIGHT | OPACITY => {
                self.focus = Some(tag + VALUE_OFFSET);
                self.numeric = Some(String::new());
            }
            tag if tag >= VALUE_OFFSET => self.numeric = Some(String::new()),
            VISIBLE => {
                if let Some(c) = self.selected {
                    self.src.edit(c, |c| c.visible = !c.visible);
                }
            }
            RESET => {
                let preset = TouchLayout::preset(self.src.cfg.preset);
                *self.src.cfg.layout.controls_mut(land) = preset.controls(land).to_vec();
            }
            MIRROR => self.src.cfg.layout.mirror(land),
            CANCEL => return Some(EditOut::Cancel),
            SAVE => return Some(EditOut::Save(self.layout().clone())),
            _ => {}
        }
        None
    }
}

struct Slider {
    ctl: Ctl,
    tag: u32,
    value: f32,
    lo: f32,
    hi: f32,
    unit: &'static str,
}

impl Slider {
    fn of(tag: u32, c: Control) -> Option<Self> {
        let (value, [lo, hi], unit) = match tag {
            WIDTH if c.ctl != Ctl::Move => (c.w, c.ctl.mm_range(), "mm"),
            WIDTH => (c.w * 100.0, [10.0, 100.0], "%"),
            HEIGHT if c.ctl == Ctl::Move => (c.h * 100.0, [10.0, 100.0], "%"),
            OPACITY => (c.opacity * 100.0, [0.0, 100.0], "%"),
            _ => return None,
        };
        Some(Self {
            ctl: c.ctl,
            tag,
            value,
            lo,
            hi,
            unit,
        })
    }

    fn fraction(&self) -> f32 {
        ((self.value - self.lo) / (self.hi - self.lo)).clamp(0.0, 1.0)
    }

    fn set(&self, src: &mut TouchSource, value: f32) {
        let value = value.clamp(self.lo, self.hi);
        src.edit(self.ctl, |c| match self.tag {
            WIDTH if self.ctl != Ctl::Move => {
                c.w = value;
                c.h = value;
            }
            WIDTH => c.w = value / 100.0,
            HEIGHT => c.h = value / 100.0,
            OPACITY => c.opacity = value / 100.0,
            _ => unreachable!("editor slider"),
        });
    }
}

fn control_tag(tag: u32) -> Option<Ctl> {
    Ctl::ALL.get(tag as usize).copied()
}

fn quad(r: Rect) -> Polygon {
    let (x, y) = (r.x + r.w, r.y + r.h);
    Polygon::Quad([[r.x, r.y], [x, r.y], [x, y], [r.x, y]])
}

fn round(scene: &mut Scene, rect: Rect, radius: f32, color: Color, stroke: Option<f32>) {
    scene.round(Round {
        rect,
        radius,
        color,
        stroke,
    });
}

fn centre_text(
    scene: &mut Scene,
    measure: &dyn Measure,
    r: Rect,
    text: &str,
    size: f32,
    color: Color,
) {
    let width = measure.width(text, Face::Sans, size);
    let size = if width > 0.0 {
        size * ((r.w * 0.94) / width).min(1.0)
    } else {
        size
    };
    let width = measure.width(text, Face::Sans, size);
    let line = measure.line(Face::Sans, size);
    scene.text(Text {
        x: r.x + (r.w - width) / 2.0,
        baseline: r.y + (r.h - line.ascent - line.descent) / 2.0 + line.ascent,
        text: text.to_owned(),
        face: Face::Sans,
        size,
        color,
        ring: None,
    });
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let w = (a.x + a.w).min(b.x + b.w) - x;
    let h = (a.y + a.h).min(b.y + b.h) - y;
    (w > 0.0 && h > 0.0).then_some(Rect::new(x, y, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use th08_ui::text::Shaper;
    use winit::dpi::{PhysicalPosition, PhysicalSize};
    use winit::event::DeviceId;

    fn present(edit: &mut TouchEdit) {
        let scene = edit.scene(Lang::En, &Shaper::default());
        edit.presented(scene, BlitOptions::default());
    }

    fn editor(cfg: TouchConfig) -> TouchEdit {
        let mut edit = TouchEdit::new(cfg);
        let safe = SafeArea {
            left: 90,
            top: 30,
            right: 20,
            bottom: 10,
        };
        edit.set_window((1440, 900), 1.5, safe, 1.5);
        present(&mut edit);
        edit
    }

    fn at(edit: &TouchEdit, tag: u32, fx: f32) -> [f32; 2] {
        let scene = edit.shown.as_ref().unwrap();
        let r = scene.hits.iter().find(|h| h.tag == tag).unwrap().rect;
        let points = [r.x + r.w * fx, r.y + r.h / 2.0];
        assert_eq!(scene.hit_at(points[0], points[1]).unwrap().tag, tag);
        points.map(|p| p * scene.scale)
    }

    fn mouse(edit: &mut TouchEdit, p: [f32; 2], state: ElementState) -> Option<EditOut> {
        let ev = WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            button: MouseButton::Left,
            state,
        };
        edit.on_event(&ev, Some(p), ModifiersState::empty()).1
    }

    fn finger(edit: &mut TouchEdit, p: [f32; 2], id: u64, phase: TouchPhase) -> Option<EditOut> {
        let ev = WindowEvent::Touch(Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: PhysicalPosition::new(f64::from(p[0]), f64::from(p[1])),
            force: None,
            id,
        });
        edit.on_event(&ev, None, ModifiersState::empty()).1
    }

    fn tap(edit: &mut TouchEdit, tag: u32, fx: f32) -> Option<EditOut> {
        let p = at(edit, tag, fx);
        finger(edit, p, 1, TouchPhase::Started);
        let done = finger(edit, p, 1, TouchPhase::Ended);
        present(edit);
        done
    }

    const MOVE: u32 = 0;
    const SHOT: u32 = 2;

    #[test]
    fn full_screen_move_zone_fits_the_scene_atlas() {
        let size = (3840, 2160);
        let mut edit = TouchEdit::new(TouchConfig::default());
        edit.set_window(size, 1.0, SafeArea::default(), 1.0);
        let mut prep = th08_ui::prepare::Prepare::new(4096);
        let scene = edit.scene(Lang::En, &prep.shaper);
        assert!(scene.hits.iter().any(|hit| hit.tag == MOVE));
        prep.run(&scene, size);
        assert_eq!(prep.dropped, 0);
    }

    #[test]
    fn button_above_move_drags_in_window_pixels_and_pinch_only_scales() {
        let mut cfg = TouchConfig::default();
        cfg.layout
            .landscape
            .iter_mut()
            .find(|c| c.ctl == Ctl::Shot)
            .unwrap()
            .x = 0.4;
        let mut edit = editor(cfg);
        let p = at(&edit, SHOT, 0.5);
        let before = edit.layout().clone();
        mouse(&mut edit, p, ElementState::Pressed);
        let q = [p[0] + 40.0, p[1] + 25.0];
        let motion = WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(f64::from(q[0]), f64::from(q[1])),
        };
        assert!(edit.on_event(&motion, Some(q), ModifiersState::empty()).0);
        mouse(&mut edit, q, ElementState::Released);
        present(&mut edit);

        let moved = edit.selected().unwrap();
        assert_eq!(moved.ctl, Ctl::Shot);
        assert!((moved.x - 0.4 - 40.0 / 1330.0).abs() < 0.0001);
        assert!((moved.y - 0.75 - 25.0 / 860.0).abs() < 0.0001);
        assert_eq!(edit.layout().landscape[0], before.landscape[0]);

        finger(&mut edit, q, 4, TouchPhase::Started);
        finger(&mut edit, [q[0] + 80.0, q[1]], 5, TouchPhase::Started);
        finger(&mut edit, [q[0] + 120.0, q[1]], 5, TouchPhase::Moved);
        finger(&mut edit, [q[0] + 120.0, q[1]], 5, TouchPhase::Ended);
        finger(&mut edit, [q[0], q[1] + 100.0], 4, TouchPhase::Moved);
        finger(&mut edit, q, 4, TouchPhase::Ended);
        let resized = edit.selected().unwrap();
        assert_eq!((resized.x, resized.y), (moved.x, moved.y));
        assert_eq!((resized.w, resized.h), (22.5, 22.5));
    }

    #[test]
    fn sliders_visibility_mirror_reset_and_save_use_current_orientation() {
        let cfg = TouchConfig {
            preset: super::super::touch::Preset::Left,
            ..TouchConfig::default()
        };
        let mut edit = editor(cfg.clone());
        tap(&mut edit, MOVE, 0.25);
        tap(&mut edit, WIDTH, 0.5);
        tap(&mut edit, HEIGHT, 0.25);
        tap(&mut edit, OPACITY, 0.25);
        tap(&mut edit, VISIBLE, 0.5);
        let c = edit.selected().unwrap();
        assert!((c.w - 0.55).abs() < 0.0001);
        assert!((c.h - 0.325).abs() < 0.0001);
        assert!((c.opacity - 0.25).abs() < 0.0001);
        assert!(!c.visible);
        tap(&mut edit, MIRROR, 0.5);
        assert!((edit.selected().unwrap().x - (1.0 - c.x)).abs() < 0.0001);
        assert_eq!(edit.layout().portrait, cfg.layout.portrait);
        tap(&mut edit, RESET, 0.5);
        let Some(EditOut::Save(saved)) = tap(&mut edit, SAVE, 0.5) else {
            panic!("save hit should return the draft");
        };
        assert_eq!(saved.landscape, TouchLayout::preset(cfg.preset).landscape);
        assert_eq!(saved.portrait, cfg.layout.portrait);
    }

    #[test]
    fn resize_and_focus_loss_discard_grabs_before_accepting_new_input() {
        let mut edit = editor(TouchConfig::default());
        let p = at(&edit, SAVE, 0.5);
        mouse(&mut edit, p, ElementState::Pressed);
        edit.on_event(
            &WindowEvent::Resized(PhysicalSize::new(560, 900)),
            None,
            ModifiersState::empty(),
        );
        assert!(mouse(&mut edit, p, ElementState::Released).is_none());
        edit.set_window((560, 900), 1.0, SafeArea::default(), 1.0);
        present(&mut edit);
        let p = at(&edit, SAVE, 0.5);
        assert!(mouse(&mut edit, p, ElementState::Released).is_none());
        finger(&mut edit, p, 3, TouchPhase::Started);
        for focused in [false, true] {
            edit.on_event(
                &WindowEvent::Focused(focused),
                None,
                ModifiersState::empty(),
            );
            present(&mut edit);
        }
        assert!(finger(&mut edit, p, 3, TouchPhase::Ended).is_none());
        assert!(matches!(tap(&mut edit, CANCEL, 0.5), Some(EditOut::Cancel)));
    }
}
