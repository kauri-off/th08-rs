//! Touch controls and gameplay HUD drawn over the blitted frame.

use super::touch::{Ctl, Screen, TouchView};
use crate::i18n::{self, Lang};
use crate::transport::Action;
use egui::{Align2, Color32, FontId, Pos2, Stroke};
use th08_render::gfx::{Overlay, OverlayLayout};
use th08_ui::scene::{Color, Face, Polygon, Rect, Ring, Round, Scene, Text};
use th08_ui::text::{LineMetrics, Measure, wrap_lines};

pub(crate) fn label(lang: Lang, c: Ctl, s: Screen) -> &'static str {
    let id = match (c, s) {
        (Ctl::Shot, Screen::Menu) => "touch_ok",
        (Ctl::Bomb, Screen::Menu) => "touch_back",
        (Ctl::Shot, Screen::Dialogue) => "touch_next",
        (Ctl::Move | Ctl::Stick, _) => "touch_move",
        (Ctl::Shot, _) => "touch_shot",
        (Ctl::Bomb, _) => "touch_bomb",
        (Ctl::Focus, _) => "touch_focus",
        (Ctl::Pause, _) => "touch_pause",
        (Ctl::Skip, _) => "touch_skip",
        (Ctl::Auto, _) => "touch_auto",
        (Ctl::Menu, _) => "touch_menu",
    };
    i18n::ui(lang, id)
}

#[expect(clippy::cast_sign_loss, reason = "alpha is clamped to 0–1 first")]
pub(crate) fn white(a: f32) -> Color32 {
    Color32::from_white_alpha((a.clamp(0.0, 1.0) * 255.0) as u8)
}

#[expect(clippy::cast_sign_loss, reason = "alpha is clamped to 0–1 first")]
fn accent(a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 120, 160, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub(crate) fn button(p: &egui::Painter, centre: Pos2, r: f32, text: &str, a: f32, lit: bool) {
    let fill = if lit {
        accent(a * 0.7)
    } else {
        white(a * 0.18)
    };
    p.circle(centre, r, fill, Stroke::new(2.0, white(a * 0.8)));
    let colour = white(a.max(0.3) * 1.6);
    let mut size = (r * 0.42).clamp(8.0, 28.0);
    let width = p
        .layout_no_wrap(text.to_owned(), FontId::proportional(size), colour)
        .size()
        .x;
    if width > r * 1.7 {
        size = (size * r * 1.7 / width).max(6.0);
    }
    p.text(
        centre,
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(size),
        colour,
    );
}

const FACE: Face = Face::OverlaySans;
const PINK: Color = Color::rgb(255, 120, 160);
const CLEAR: Color = Color::rgba(0, 0, 0, 0);

fn rounded(scene: &mut Scene, rect: Rect, radius: f32, color: Color, stroke: Option<f32>) {
    scene.round(Round {
        rect,
        radius,
        color,
        stroke,
    });
}

pub(crate) fn circle(
    scene: &mut Scene,
    [x, y]: [f32; 2],
    r: f32,
    fill: Color,
    stroke: Option<Ring>,
) {
    if fill.0[3] != 0 {
        rounded(
            scene,
            Rect::new(x - r, y - r, 2.0 * r, 2.0 * r),
            r,
            fill,
            None,
        );
    }
    if let Some(Ring { color, width }) = stroke {
        let outer = r + width / 2.0;
        rounded(
            scene,
            Rect::new(x - outer, y - outer, 2.0 * outer, 2.0 * outer),
            outer,
            color,
            Some(width),
        );
    }
}

fn centred_text(
    scene: &mut Scene,
    measure: &dyn Measure,
    [x, y]: [f32; 2],
    text: &str,
    (size, min, max_width): (f32, f32, f32),
    color: Color,
) {
    let width = measure.width(text, FACE, size);
    let size = (size * (max_width / width).min(1.0)).max(min);
    let m = measure.line(FACE, size);
    scene.text(Text {
        x: x - measure.width(text, FACE, size) / 2.0,
        baseline: y + (m.ascent - m.descent) / 2.0,
        text: text.into(),
        face: FACE,
        size,
        color,
        ring: None,
    });
}

pub struct TouchOverlay {
    pub view: TouchView,
    lang: Lang,
}

impl TouchOverlay {
    pub fn new(lang: Lang) -> Self {
        Self {
            view: TouchView::default(),
            lang,
        }
    }
}

fn touch_shapes(scene: &mut Scene, v: &TouchView, lang: Lang, measure: &dyn Measure) {
    let white = Color::WHITE;
    let stick = |scene: &mut Scene, centre, r, a| {
        circle(
            scene,
            centre,
            r,
            white.fade(a * 0.12),
            Some(Ring {
                color: white.fade(a * 0.6),
                width: 2.0,
            }),
        );
    };
    for (c, lit) in &v.controls {
        let a = v.opacity * c.opacity;
        let r = c.half[0];
        match c.ctl {
            Ctl::Move => {}
            Ctl::Stick => {
                stick(scene, c.centre, r, a);
                circle(scene, c.centre, r * 0.3, white.fade(a * 0.25), None);
            }
            _ => {
                let fill = if *lit {
                    PINK.fade(a * 0.7)
                } else {
                    white.fade(a * 0.18)
                };
                circle(
                    scene,
                    c.centre,
                    r,
                    fill,
                    Some(Ring {
                        color: white.fade(a * 0.8),
                        width: 2.0,
                    }),
                );
                centred_text(
                    scene,
                    measure,
                    c.centre,
                    label(lang, c.ctl, v.screen),
                    ((r * 0.42).clamp(8.0, 28.0), 6.0, r * 1.7),
                    white.fade(a.max(0.3) * 1.6),
                );
            }
        }
    }
    if let Some((centre, finger, r)) = v.finger {
        let a = v.opacity;
        if r > 0.0 {
            stick(scene, centre, r, a);
            circle(scene, finger, r * 0.35, PINK.fade(a * 0.7), None);
        } else {
            let [x, y] = centre;
            let [u, v] = finger;
            let (dx, dy) = (u - x, v - y);
            let len = (dx * dx + dy * dy).sqrt();
            if len > 0.0 {
                let (dx, dy) = (-dy / len, dx / len);
                scene.polygon(
                    Polygon::Quad([
                        [x + dx, y + dy],
                        [u + dx, v + dy],
                        [u - dx, v - dy],
                        [x - dx, y - dy],
                    ]),
                    white.fade(a * 0.4),
                    None,
                );
            }
            circle(
                scene,
                finger,
                18.0,
                CLEAR,
                Some(Ring {
                    color: PINK.fade(a),
                    width: 2.0,
                }),
            );
        }
    }
}

impl Overlay for TouchOverlay {
    fn append(&self, scene: &mut Scene, _: OverlayLayout, measure: &dyn Measure) {
        touch_shapes(scene, &self.view, self.lang, measure);
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const IDS: [&'static str; 5] = [
        "off",
        "top-left",
        "top-right",
        "bottom-left",
        "bottom-right",
    ];

    pub fn parse(v: &str) -> Option<Self> {
        Some(match v {
            "top-left" => Self::TopLeft,
            "top-right" => Self::TopRight,
            "bottom-left" => Self::BottomLeft,
            "bottom-right" => Self::BottomRight,
            _ => return None,
        })
    }
}

// The input display: the game word of the last logic frame, where and how visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputView {
    pub word: u16,
    pub corner: Corner,
    pub opacity: f32,
}

// What the port HUD shows: the transport speed label, the touch strip (window px) while a replay plays, toasts and
// the input display.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransportView {
    pub label: Option<String>,
    pub strip_scale: Option<f32>,
    pub paused: bool,
    // A save write failure or screenshot result, shown at the bottom for a few seconds.
    pub toast: Option<String>,
    // The BGM title that just started, shown top left for a few seconds.
    pub now_playing: Option<String>,
    pub inputs: Option<InputView>,
}

pub struct TransportOverlay {
    pub view: TransportView,
    lang: Lang,
}

impl TransportOverlay {
    pub fn new(lang: Lang) -> Self {
        Self {
            view: TransportView::default(),
            lang,
        }
    }
}

fn input_shapes(
    scene: &mut Scene,
    v: &InputView,
    safe: [f32; 4],
    lang: Lang,
    measure: &dyn Measure,
) {
    use th08_core::input::{BOMB, DOWN, FOCUS, LEFT, PAUSE, RIGHT, SHOT, UP};
    let a = v.opacity;
    let u = (safe[3] / 32.0).clamp(10.0, 36.0);
    let (w, h) = (u * 9.6, u * 3.4);
    let m = u * 0.5;
    let x = match v.corner {
        Corner::TopLeft | Corner::BottomLeft => safe[0] + m,
        Corner::TopRight | Corner::BottomRight => safe[0] + safe[2] - w - m,
    };
    let y = match v.corner {
        Corner::TopLeft | Corner::TopRight => safe[1] + m,
        Corner::BottomLeft | Corner::BottomRight => safe[1] + safe[3] - h - m,
    };
    rounded(
        scene,
        Rect::new(x, y, w, h),
        u * 0.4,
        Color::BLACK.fade(a * 0.55),
        None,
    );
    let white = Color::WHITE;
    let fill = |bit| {
        if v.word & bit != 0 {
            PINK.fade(a * 0.9)
        } else {
            white.fade(a * 0.18)
        }
    };
    let line = white.fade(a * 0.8);
    let (cx, cy) = (x + u * 1.7, y + h / 2.0);
    let s = u * 0.55;
    for (bit, dx, dy) in [
        (UP, 0.0, -1.0),
        (DOWN, 0.0, 1.0),
        (LEFT, -1.0, 0.0),
        (RIGHT, 1.0, 0.0),
    ] {
        let tip = [cx + dx * s * 2.6, cy + dy * s * 2.6];
        let (bx, by) = (cx + dx * s * 0.9, cy + dy * s * 0.9);
        scene.polygon(
            Polygon::Triangle([tip, [bx - dy * s, by + dx * s], [bx + dy * s, by - dx * s]]),
            fill(bit),
            Some(Ring {
                color: line,
                width: 1.5,
            }),
        );
    }
    let keys = [
        (SHOT, "touch_shot"),
        (BOMB, "touch_bomb"),
        (FOCUS, "touch_focus"),
        (PAUSE, "touch_pause"),
    ];
    let (kw, kh) = (u * 2.6, u * 1.3);
    for (i, (bit, id)) in keys.into_iter().enumerate() {
        let x = x + u * 3.8 + (i % 2) as f32 * (kw + u * 0.3);
        let y = y + u * 0.3 + (i / 2) as f32 * (kh + u * 0.2);
        let r = Rect::new(x, y, kw, kh);
        rounded(scene, r, u * 0.3, fill(bit), None);
        rounded(scene, r, u * 0.3, line, Some(1.5));
        centred_text(
            scene,
            measure,
            [x + kw / 2.0, y + kh / 2.0],
            i18n::ui(lang, id),
            (u * 0.7, 0.0, kw * 0.9),
            white.fade(a.max(0.4)),
        );
    }
}

fn strip_button(scene: &mut Scene, a: Action, [x, y, w, h]: [f32; 4], paused: bool) {
    let rect = Rect::new(x, y, w, h);
    rounded(scene, rect, w * 0.2, Color::WHITE.fade(0.18), None);
    rounded(scene, rect, w * 0.2, Color::WHITE.fade(0.7), Some(2.0));
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let s = w * 0.18;
    let fill = Color::WHITE.fade(0.9);
    let tri = |scene: &mut Scene, x: f32, dir: f32| {
        let (tip, back) = (x + dir * s, x - dir * s);
        scene.polygon(
            Polygon::Triangle([[back, cy - s], [tip, cy], [back, cy + s]]),
            fill,
            None,
        );
    };
    let bar = |scene: &mut Scene, x: f32| {
        scene.rect(Rect::new(x - s * 0.25, cy - s, s * 0.5, s * 2.0), fill);
    };
    match a {
        Action::Pause if paused => tri(scene, cx, 1.0),
        Action::Pause => {
            bar(scene, cx - s * 0.5);
            bar(scene, cx + s * 0.5);
        }
        Action::Step => {
            tri(scene, cx - s * 0.4, 1.0);
            bar(scene, cx + s * 0.9);
        }
        Action::Slower | Action::Faster => {
            let dir = if a == Action::Slower { -1.0 } else { 1.0 };
            tri(scene, cx - s * 0.5, dir);
            tri(scene, cx + s * 0.5, dir);
        }
    }
}

struct HudText {
    lines: Vec<String>,
    size: f32,
    width: f32,
    metrics: LineMetrics,
}

impl HudText {
    fn new(text: &str, size: f32, max_width: Option<f32>, measure: &dyn Measure) -> Self {
        let width = |line: &str| measure.width(line, FACE, size);
        let lines = if let Some(max) = max_width {
            let mut lines = Vec::new();
            for line in wrap_lines(text, max, FACE, size, measure) {
                let mut start = 0;
                if width(&line) > max {
                    let mut previous = 0;
                    for end in line
                        .char_indices()
                        .skip(1)
                        .map(|(i, _)| i)
                        .chain([line.len()])
                    {
                        if previous > start && width(&line[start..end]) > max {
                            lines.push(line[start..previous].to_owned());
                            start = previous;
                        }
                        previous = end;
                    }
                }
                lines.push(line[start..].to_owned());
            }
            lines
        } else {
            vec![text.into()]
        };
        let width = lines.iter().map(|line| width(line)).fold(0.0, f32::max);
        Self {
            lines,
            size,
            width,
            metrics: measure.line(FACE, size),
        }
    }

    fn height(&self) -> f32 {
        self.lines.len() as f32 * self.metrics.height
    }

    fn draw(self, scene: &mut Scene, [x, y]: [f32; 2], [pad_x, pad_y]: [f32; 2], bg: Color) {
        rounded(
            scene,
            Rect::new(
                x - pad_x,
                y - pad_y,
                self.width + 2.0 * pad_x,
                self.height() + 2.0 * pad_y,
            ),
            self.size * 0.3,
            bg,
            None,
        );
        for (i, text) in self.lines.into_iter().enumerate() {
            scene.text(Text {
                x,
                baseline: y + self.metrics.ascent + i as f32 * self.metrics.height,
                text,
                face: FACE,
                size: self.size,
                color: Color::WHITE,
                ring: None,
            });
        }
    }
}

fn transport_shapes(
    scene: &mut Scene,
    v: &TransportView,
    layout: OverlayLayout,
    lang: Lang,
    measure: &dyn Measure,
) {
    let [x, y, w, h] = layout.safe;
    let target_h = layout.size.1 as f32;
    if let Some(i) = &v.inputs {
        input_shapes(scene, i, layout.safe, lang, measure);
    }
    if let Some(text) = &v.now_playing {
        let size = (target_h / 30.0).clamp(12.0, 26.0);
        let block = HudText::new(text, size, Some(w * 0.6), measure);
        let top = v
            .inputs
            .filter(|i| i.corner == Corner::TopLeft)
            .map_or(0.0, |_| (h / 32.0).clamp(10.0, 36.0) * 4.2);
        block.draw(
            scene,
            [x + size, y + size * 0.8 + top],
            [size * 0.6, size * 0.3],
            Color::rgba(0, 0, 0, 170),
        );
    }
    let strip = v
        .strip_scale
        .map(|scale| crate::transport::strip(layout.safe, scale));
    if let Some(strip) = &strip {
        for (a, r) in strip {
            strip_button(scene, *a, *r, v.paused);
        }
    }
    if let Some(text) = &v.label {
        let size = (target_h / 18.0).clamp(14.0, 40.0);
        let block = HudText::new(text, size, None, measure);
        let y = strip
            .as_ref()
            .map_or(y + size * 0.8, |s| s[0].1[1] + s[0].1[3] + size * 0.4);
        let at = [x + (w - block.width) / 2.0, y];
        block.draw(
            scene,
            at,
            [size * 0.5, size * 0.2],
            Color::rgba(0, 0, 0, 150),
        );
    }
    if let Some(text) = &v.toast {
        let size = (target_h / 26.0).clamp(12.0, 28.0);
        let block = HudText::new(text, size, Some(w * 0.8), measure);
        let at = [
            x + (w - block.width) / 2.0,
            y + h - block.height() - size * 1.5,
        ];
        block.draw(
            scene,
            at,
            [size * 0.6, size * 0.3],
            Color::rgba(120, 20, 20, 210),
        );
    }
}

impl Overlay for TransportOverlay {
    fn append(&self, scene: &mut Scene, layout: OverlayLayout, measure: &dyn Measure) {
        transport_shapes(scene, &self.view, layout, self.lang, measure);
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Labels follow the screen; the layout editor's play labels; every language has its own text.
    #[test]
    fn labels_per_screen() {
        let en = |c, s| label(Lang::En, c, s);
        assert_eq!(en(Ctl::Shot, Screen::Menu), "OK");
        assert_eq!(en(Ctl::Bomb, Screen::Menu), "BACK");
        assert_eq!(en(Ctl::Shot, Screen::Play), "SHOT");
        assert_eq!(en(Ctl::Bomb, Screen::Play), "BOMB");
        assert_eq!(en(Ctl::Shot, Screen::Dialogue), "NEXT");
        assert_eq!(en(Ctl::Bomb, Screen::Dialogue), "BOMB");
        assert_eq!(en(Ctl::Skip, Screen::Dialogue), "SKIP");
        assert_eq!(en(Ctl::Menu, Screen::Menu), "MENU");
        assert_eq!(label(Lang::Ja, Ctl::Bomb, Screen::Menu), "戻る");
        assert_eq!(label(Lang::Ru, Ctl::Shot, Screen::Dialogue), "ДАЛЕЕ");
        for s in [Screen::Menu, Screen::Play, Screen::Dialogue] {
            assert!(Ctl::Menu.shown(s) && Ctl::Shot.shown(s) && Ctl::Bomb.shown(s));
            for c in Ctl::ALL {
                for lang in Lang::ALL {
                    assert!(!label(lang, c, s).is_empty());
                }
            }
        }
        assert!(Ctl::Skip.shown(Screen::Dialogue) && !Ctl::Skip.shown(Screen::Menu));
        assert!(!Ctl::Focus.shown(Screen::Menu) && !Ctl::Auto.shown(Screen::Menu));
    }
}
