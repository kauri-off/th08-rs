//! Layout and hit regions for the in-game Scene settings page.

use super::*;
use crate::i18n;
use crate::menu_model::{Cursor, ListGeometry, Target};
use crate::settings::Group;
use th08_ui::wrap::unbreakable;

const ROWS: u32 = 0x10000;
const TABS: u32 = 0x20000;
pub(super) const BACK: u32 = 0x30000;
pub(in crate::platform::portmenu) const LIST: u32 = 0x30100;
pub(super) const PAGE_UP: u32 = 0x30200;
pub(super) const PAGE_DOWN: u32 = 0x30300;

pub(super) fn row_tag(index: usize) -> u32 {
    ROWS + (u32::try_from(index).unwrap_or_default() << 8)
}

fn tab_tag(index: usize) -> u32 {
    TABS + (u32::try_from(index).unwrap_or_default() << 8)
}

pub(super) fn row_index(tag: u32) -> Option<usize> {
    (ROWS..TABS)
        .contains(&tag)
        .then(|| ((tag - ROWS) >> 8) as usize)
}

pub(super) fn tab_index(tag: u32) -> Option<Target> {
    (TABS..BACK)
        .contains(&tag)
        .then(|| Target::Tab(((tag - TABS) >> 8) as usize))
}

struct SettingRow {
    label: Lines,
    value: Value,
    value_x: f32,
    stacked: bool,
}

struct SteppedTabs {
    band: Rect,
    label: &'static str,
    count: usize,
}

pub(in crate::platform::portmenu) struct SettingsLayout {
    safe: Rect,
    panel: Rect,
    rail: Option<Rect>,
    list: Rect,
    text: Strip,
    back: Rect,
    tabs: Vec<(Rect, Lines)>,
    stepped_tabs: Option<SteppedTabs>,
    rows: Vec<SettingRow>,
    pub(in crate::platform::portmenu) geometry: ListGeometry,
    heading: bool,
    row_size: f32,
    help_size: f32,
    footer: f32,
}

impl SettingsLayout {
    pub(in crate::platform::portmenu) fn new(
        model: &MenuModel,
        lay: Layout,
        safe: SafeArea,
        size: (u32, u32),
        measure: &dyn Measure,
    ) -> Self {
        let u = lay.ppp;
        let [x, top, w, h] = safe.rect(size.0, size.1).map(|v| v / u);
        let fx = lay.frame[0] / u;
        let ty = Typography::new(&lay);
        let groups = model.tabs();
        let split = lay.shape == Shape::Split
            && 46.0 + ty.tap.max(64.0) + groups.len() as f32 * ty.tap.max(120.0) <= h;
        let lang = model.store.lang();
        let labels: Vec<_> = groups
            .into_iter()
            .map(|g| match g {
                Group::Display => i18n::ui(lang, "settings_picture"),
                Group::Accessibility => i18n::ui(lang, "settings_advanced"),
                _ => i18n::group_title(lang, g),
            })
            .collect();
        let min_size = lay.font(13.0, 13.0);
        let safe = Rect::new(x, top, w, h);
        let (p, pad, tab_min) =
            Self::panel_bounds(lay, safe, &labels, split, ty.tap, min_size, measure);
        let strip = |p: f32| Strip {
            band_x: p + pad.min(5.0),
            band_w: (x + w - p - pad - pad.min(5.0)).max(0.0),
            x: p + pad,
            w: (x + w - p - pad * 2.0).max(0.0),
        };
        let text = strip(p);
        let head_y = top + 16.0;
        let head_h = 64.0f32.max(ty.tap);
        let count = labels.len().max(1);
        let capacity = (1..=count)
            .take_while(|&n| n as f32 * tab_min <= text.w + 0.01)
            .count()
            .max(1);
        let columns = count.div_ceil(count.div_ceil(capacity));
        let equal = text.w / columns as f32;
        let tab_size = Self::tab_font(lay, split, &labels, equal, min_size, measure);
        let (tab_x, tab_y, tab_w, tab_h) = if split {
            let tx = x + 20.0;
            (
                tx,
                head_y + head_h + 14.0,
                (fx - tx - 24.0).max(1.0),
                120.0f32.max(ty.tap),
            )
        } else {
            let th = labels
                .iter()
                .map(|label| {
                    Lines::new(measure, label, Face::Serif, tab_size, equal - 8.0).height() + 12.0
                })
                .fold(44.0f32.max(ty.tap), f32::max);
            (text.x, head_y + head_h, equal, th)
        };
        let tab = Rect::new(tab_x, tab_y, tab_w, tab_h);
        let (columns, tab_line_w) = if split { (1, tab_w) } else { (columns, text.w) };
        let tabs = Self::tab_grid(&labels, tab, columns, tab_line_w, tab_size, measure);
        let back = if split {
            Rect::new(tab_x, head_y, tab_w, head_h)
        } else {
            let back_w = (text.w * 0.32).max(ty.tap).min(text.w);
            Rect::new(text.x + text.w - back_w, head_y, back_w, head_h)
        };
        let row_size = lay.font(if split { 28.0 } else { 25.0 }, 11.0);
        let help_size = lay.font(if split { 24.0 } else { 19.0 }, 9.5);
        let bottom = top + h;
        let list_y = if split {
            head_y
        } else {
            tab_y + labels.len().div_ceil(columns) as f32 * tab_h + 8.0
        };
        let row_line = measure.line(Face::Serif, row_size).height;
        let row_need = |tops: &[f32]| tops.windows(2).map(|t| t[1] - t[0]).fold(ty.tap, f32::max);
        let full = !lay.touch || split || bottom - list_y >= ty.tap + row_line * 2.0 + 8.0;
        let full_rows = full
            .then(|| Self::layout_rows(model, lay, split, text.w, row_size, false, measure))
            .filter(|(_, tops)| !lay.touch || split || bottom - list_y >= row_need(tops));
        let compact = full_rows.is_none();
        let (p, text) = if compact { (x, strip(x)) } else { (p, text) };
        let (rows, tops) = full_rows.unwrap_or_else(|| {
            Self::layout_rows(model, lay, split, text.w, row_size, true, measure)
        });
        let row_need = row_need(&tops);
        let (back, tabs, list_y, stepped_tabs) = if compact {
            let back_label = format!("‹ {}", i18n::ui(lang, "paused_title"));
            let (back, tabs, end) = Self::compact_tabs(
                labels.iter().copied().chain([back_label.as_str()]),
                text,
                top,
                ty.tap,
                min_size,
                measure,
            );
            if bottom - end >= row_need && text.w + 0.01 >= ty.tap {
                (back, tabs, end, None)
            } else {
                let head_h = ty.tap.min(h);
                let inset = pad.min(5.0).min(((w - 3.0 * ty.tap) * 0.5).max(0.0));
                let head_w = w - 2.0 * inset;
                let back_w = ty.tap.min(head_w);
                let band = Rect::new(x + inset, top, head_w - back_w, head_h);
                let back = Rect::new(band.x + band.w, top, back_w, head_h);
                let stepped = labels.get(model.tab()).map(|&label| SteppedTabs {
                    band,
                    label,
                    count: labels.len(),
                });
                (back, Vec::new(), top + head_h, stepped)
            }
        } else {
            (back, tabs, list_y, None)
        };
        let panel = Rect::new(p, 0.0, size.0 as f32 / u - p, size.1 as f32 / u);
        let rail = split.then(|| Rect::new(0.0, 0.0, fx, panel.h));
        let footer_line = measure.line(Face::Sans, help_size).height;
        let (height, footer) = Self::list_height(
            (bottom - list_y).max(0.0),
            row_need,
            footer_line,
            if split { 3.0 } else { 5.0 },
        );
        let list = Rect::new(
            text.band_x,
            list_y.min(bottom),
            (x + w - text.band_x - pad.min(4.0)).max(0.0),
            height,
        );
        Self {
            safe,
            panel,
            rail,
            list,
            text,
            back,
            tabs,
            stepped_tabs,
            rows,
            geometry: ListGeometry { tops, height },
            heading: !split && !compact,
            row_size,
            help_size,
            footer,
        }
    }

    fn panel_bounds(
        lay: Layout,
        safe: Rect,
        labels: &[&str],
        split: bool,
        tap: f32,
        min_size: f32,
        measure: &dyn Measure,
    ) -> (f32, f32, f32) {
        let Rect { x, w, h, .. } = safe;
        let [fx, _, fw, _] = lay.frame.map(|v| v / lay.ppp);
        let tab_min = if lay.touch && !split {
            labels
                .iter()
                .flat_map(|label| unbreakable(label))
                .map(|piece| measure.width(piece, Face::Serif, min_size) + 8.0)
                .fold(tap, f32::max)
        } else {
            0.0
        };
        let pad = if split { 44.0f32 } else { 28.0 }.min(w * 0.09);
        let pad = if lay.touch {
            pad.min(((w - tap * 3.0) * 0.5).max(0.0))
        } else {
            pad
        };
        let p = match lay.shape {
            Shape::Split => fx + fw * 416.0 / 640.0,
            Shape::Pillar => fx + fw * 421.33 / 640.0,
            Shape::Column => (fx + fw * 360.0 / 640.0).min(x + w - 534.0),
        };
        let p = if tab_min > 0.0 && w > h {
            p.min(x + w - labels.len() as f32 * tab_min - pad * 2.0)
        } else if lay.touch && !split {
            p.min(x + w - tap * 3.0 - pad * 2.0)
        } else {
            p
        }
        .max(x);
        (p, pad, tab_min)
    }

    fn tab_font(
        lay: Layout,
        split: bool,
        labels: &[&str],
        width: f32,
        min_size: f32,
        measure: &dyn Measure,
    ) -> f32 {
        let size = lay.font(if split { 30.0 } else { 22.0 }, 13.0);
        if split {
            return size;
        }
        let largest = labels
            .iter()
            .map(|label| measure.width(label, Face::Serif, size))
            .fold(1.0, f32::max);
        (size * (width - 8.0).max(1.0) / largest).clamp(min_size, size)
    }

    fn list_height(
        available: f32,
        row_need: f32,
        footer_line: f32,
        footer_lines: f32,
    ) -> (f32, f32) {
        let footer = (available - row_need - 16.0).min(footer_line * footer_lines + 12.0);
        if footer >= footer_line + 8.0 {
            (available - footer - 16.0, footer)
        } else {
            (available, 0.0)
        }
    }

    fn tab_grid(
        labels: &[&str],
        tab: Rect,
        columns: usize,
        width: f32,
        size: f32,
        measure: &dyn Measure,
    ) -> Vec<(Rect, Lines)> {
        labels
            .chunks(columns)
            .enumerate()
            .flat_map(|(row, labels)| {
                let indent = (width - labels.len() as f32 * tab.w) * 0.5;
                labels.iter().enumerate().map(move |(column, label)| {
                    let r = Rect::new(
                        tab.x + indent + column as f32 * tab.w,
                        tab.y + row as f32 * tab.h,
                        tab.w,
                        tab.h,
                    );
                    (r, Lines::new(measure, label, Face::Serif, size, r.w - 8.0))
                })
            })
            .collect()
    }

    fn compact_tabs<'a>(
        labels: impl Iterator<Item = &'a str>,
        text: Strip,
        mut y: f32,
        tap: f32,
        size: f32,
        measure: &dyn Measure,
    ) -> (Rect, Vec<(Rect, Lines)>, f32) {
        let mut pending = labels
            .map(|label| {
                let min = unbreakable(label)
                    .into_iter()
                    .map(|part| measure.width(part, Face::Serif, size) + 8.0)
                    .fold(tap, f32::max);
                (label, min.min(text.w))
            })
            .peekable();
        let mut tabs = Vec::new();
        while pending.peek().is_some() {
            let mut line = Vec::new();
            let mut width = 0.0;
            while let Some(&(label, min)) = pending.peek() {
                if !line.is_empty() && width + min > text.w {
                    break;
                }
                pending.next();
                line.push((label, min));
                width += min;
            }
            let spare = (text.w - width) / line.len() as f32;
            let mut x = text.x;
            let mut height = tap;
            let cells = line
                .into_iter()
                .map(|(label, min)| {
                    let w = min + spare;
                    let label = Lines::new(measure, label, Face::Serif, size, w - 8.0);
                    height = height.max(label.height() + 12.0);
                    let cell = (x, w, label);
                    x += w;
                    cell
                })
                .collect::<Vec<_>>();
            tabs.extend(
                cells
                    .into_iter()
                    .map(|(x, w, label)| (Rect::new(x, y, w, height), label)),
            );
            y += height;
        }
        let (back, _) = tabs.pop().expect("settings Back target");
        (back, tabs, y)
    }

    fn layout_rows(
        model: &MenuModel,
        lay: Layout,
        split: bool,
        width: f32,
        row_size: f32,
        compact: bool,
        measure: &dyn Measure,
    ) -> (Vec<SettingRow>, Vec<f32>) {
        let lang = model.store.lang();
        let labels = model
            .keys()
            .into_iter()
            .map(|k| (model.store.row_text(k, lang).0, model.store.ctl(k, lang)))
            .collect::<Vec<_>>();
        let measure_label = |label| measure.width(label, Face::Serif, row_size);
        let label_w = if split {
            (labels
                .iter()
                .map(|(label, _)| measure_label(label))
                .fold(0.0, f32::max)
                + 16.0)
                .clamp(width * 0.3, width * 0.36)
        } else {
            let floor = if width < 720.0 { width * 0.42 } else { 440.0 };
            let widest = labels
                .iter()
                .flat_map(|(label, _)| unbreakable(label))
                .map(measure_label)
                .fold(0.0, f32::max);
            (widest + 24.0).max(floor).min(width * 0.5)
        };
        let tap = Typography::new(&lay).tap;
        let base_h = if split { 120.0f32 } else { 70.0 }.max(tap);
        let cell = if lay.touch {
            tap
        } else {
            30.0f32.min(width / 3.0)
        };
        let value_size = lay.font(if split { 30.0 } else { 24.0 }, 11.0);
        let control_h = tap.max(measure.line(Face::Serif, value_size).height + 6.0);
        let mut tops = vec![0.0];
        let mut push = |h: f32| {
            let height = if compact {
                h.max(base_h)
            } else {
                let pitch = base_h * 0.5;
                (h / pitch).ceil().max(2.0) * pitch
            };
            tops.push(tops[tops.len() - 1] + height);
        };
        let rows = labels
            .into_iter()
            .map(|(label, ctl)| {
                let label_fit = unbreakable(label)
                    .into_iter()
                    .all(|part| measure_label(part) <= label_w - 12.0);
                let min_track = if lay.touch { 100.0 } else { 65.0 };
                let needed = match &ctl {
                    Ctl::Slider { .. } => {
                        Control::least(&ctl, cell, value_size, measure) + min_track - 65.0
                    }
                    _ => Control::least(&ctl, cell, value_size, measure),
                };
                let stacked = !label_fit || width - label_w < needed;
                let value_x = if stacked { 0.0 } else { label_w };
                let label = Lines::new(
                    measure,
                    label,
                    Face::Serif,
                    row_size,
                    if stacked { width } else { label_w - 12.0 },
                );
                let width = width - value_x;
                let control = Control::new(ctl, width, cell, value_size, measure, false);
                push(if stacked {
                    label.height() + control_h + 8.0
                } else {
                    (label.height() + 4.0).max(control_h)
                });
                SettingRow {
                    label,
                    value_x,
                    stacked,
                    value: Value {
                        control,
                        cell,
                        size: value_size,
                    },
                }
            })
            .collect();
        let reset_height = ["reset_page", "reset_page_ask"]
            .into_iter()
            .map(|id| {
                Lines::new(measure, i18n::ui(lang, id), Face::Serif, row_size, width).height()
            })
            .fold(0.0, f32::max);
        push(reset_height + 12.0);

        (rows, tops)
    }

    pub(in crate::platform::portmenu) fn scene(
        mut self,
        model: &MenuModel,
        metrics: &Metrics<'_>,
        measure: &dyn Measure,
    ) -> Scene {
        let lay = metrics.lay;
        let mut scene = Scene::new(lay.ppp);
        let card = Card {
            model,
            metrics,
            measure,
            ty: Typography::new(&lay),
            words: Words {
                lang: model.store.lang(),
            },
            shape: lay.shape,
        };
        scene.rect(
            Rect::new(0.0, 0.0, metrics.size.0 as f32 / lay.ppp, self.panel.h),
            Color::rgba(0, 0, 0, 96),
        );
        scene.rect(self.panel, PANEL);
        scene.rect(
            Rect {
                w: 2.0,
                ..self.panel
            },
            EDGE,
        );
        if let Some(rail) = self.rail {
            scene.rect(rail, PANEL);
            scene.rect(Rect::new(rail.w - 2.0, rail.y, 2.0, rail.h), EDGE);
        }
        let safe = self.safe;
        scene.clipped(safe, |s| self.draw_content(s, &card));
        scene.hits.retain(|hit| {
            let r = hit.rect;
            let width = if tab_index(hit.tag).is_some() || hit.tag == BACK {
                card.ty.tap
            } else {
                0.0
            };
            let height = if matches!(hit.tag, LIST | PAGE_UP | PAGE_DOWN) {
                0.0
            } else {
                card.ty.tap
            };
            r.x >= safe.x - 0.01
                && r.y >= safe.y - 0.01
                && r.x + r.w <= safe.x + safe.w + 0.01
                && r.y + r.h <= safe.y + safe.h + 0.01
                && r.w > 0.0
                && r.h > 0.0
                && r.w + 0.01 >= width
                && r.h + 0.01 >= height
        });
        scene
    }

    fn draw_content(&mut self, scene: &mut Scene, card: &Card<'_, '_>) {
        let model = card.model;
        let measure = card.measure;
        if self.heading {
            card.text(
                scene,
                card.words.ui("settings_heading"),
                Rect::new(
                    self.text.x,
                    self.back.y,
                    (self.back.x - self.text.x - 5.0).max(0.0),
                    self.back.h,
                ),
                Face::Serif,
                card.ty.title,
                HI,
                Align::Left,
            );
        }
        let back = format!("‹ {}", card.words.ui("paused_title"));
        card.text(
            scene,
            &back,
            self.back,
            Face::Serif,
            self.row_size,
            ACCENT,
            Align::Left,
        );
        scene.hit(self.back, BACK);
        if let Some(tabs) = &self.stepped_tabs {
            tabs.draw(scene, card);
        }
        for (i, (r, label)) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
            let code = tab_tag(i);
            let selected = i == model.tab();
            card.marker(
                scene,
                r,
                selected && model.bar() && model.cursor() == Cursor::Tabs,
                false,
                false,
                card.pressed(code),
                1.0,
            );
            let y = r.y + (r.h - label.height()) * 0.5;
            label.draw(
                scene,
                r.x + 5.0,
                y,
                if selected { HI } else { HELP },
                1.0,
                true,
            );
            if selected {
                scene.rect(
                    Rect::new(r.x + 5.0, r.y + r.h - 3.0, (r.w - 10.0).max(1.0), 2.0),
                    ACCENT,
                );
            }
            scene.hit(r, code);
        }
        scene.hit(self.list, LIST);
        let content = self.geometry.tops.last().copied().unwrap_or_default();
        let offset = model.scroll();
        let end = self.list.y + self.list.h;
        let margin = self.text.x + self.text.w;
        self.draw_rows(scene, card);
        let gutter = self.list.x + self.list.w - margin;
        for (tag, show, dir, y) in [
            (PAGE_UP, offset > 0.0, Dir::Up, self.list.y),
            (
                PAGE_DOWN,
                content - offset > self.list.h + 0.01,
                Dir::Down,
                self.list.y + self.list.h * 0.5,
            ),
        ] {
            if show && gutter > 0.0 {
                let r = Rect::new(margin, y, gutter, self.list.h * 0.5);
                scene.hit(r, tag);
                scene.arrow(Arrow {
                    x: r.x + (r.w - r.w.min(12.0)) * 0.5,
                    y: if dir == Dir::Up {
                        r.y + 8.0
                    } else {
                        end - 20.0
                    },
                    size: r.w.min(12.0),
                    dir,
                    color: HELP,
                    ring: None,
                });
            }
        }
        if self.footer > 0.0 {
            let keys = model.keys();
            let help = model.help_row().map_or("", |i| {
                keys.get(i).map_or_else(
                    || card.words.ui("help_reset_page"),
                    |k| model.store.row_text(k, card.words.lang).1,
                )
            });
            let footer = Rect::new(self.text.x, end + 8.0, self.text.w, self.footer - 8.0);
            let mut help = Lines::new(
                measure,
                &sentence(help),
                Face::Sans,
                self.help_size,
                footer.w,
            );
            while help.height() > footer.h && !help.lines.is_empty() {
                help.lines.pop();
            }
            let y = footer.y + help.height() + 3.0;
            help.draw(scene, footer.x, footer.y, NOTE, 1.0, false);
            if model.modality() != Modality::Touch {
                card.settings_hints(scene, footer, y);
            }
        }
    }

    fn draw_rows(&mut self, scene: &mut Scene, card: &Card<'_, '_>) {
        let model = card.model;
        let measure = card.measure;
        let offset = model.scroll();
        let end = self.list.y + self.list.h;
        let margin = self.text.x + self.text.w;
        let rows_clip = Rect {
            w: margin - self.list.x,
            ..self.list
        };
        scene.clipped(rows_clip, |s| {
            for (i, row) in std::mem::take(&mut self.rows)
                .into_iter()
                .map(Some)
                .chain([None])
                .enumerate()
            {
                let top = self.list.y + self.geometry.tops[i] - offset;
                let h = self.geometry.tops[i + 1] - self.geometry.tops[i];
                let visible = ((top + h).min(end) - top.max(self.list.y)).max(0.0);
                let share = visible / h;
                if share <= 0.7 {
                    continue;
                }
                let opacity = ((share - 0.7) / 0.3).min(1.0);
                let code = row_tag(i);
                let band = Rect::new(self.list.x, top, rows_clip.w, h);
                let keyed = model.bar() && model.cursor() == Cursor::Row(i);
                let hover = model.hovered() == Some(Hit::Row(i));
                let active = visible + 0.01 >= card.ty.tap && band.w + 0.01 >= card.ty.tap;
                if active {
                    card.marker(s, band, keyed, false, hover, card.pressed(code), opacity);
                }
                let first_hit = s.hits.len();
                if active {
                    s.hit(band, code);
                }
                if let Some(row) = row {
                    let ly = if row.stacked {
                        top + 4.0
                    } else {
                        top + (h - row.label.height()) * 0.5
                    };
                    let cy = if row.stacked {
                        ly + row.label.height() + 4.0
                    } else {
                        top
                    };
                    row.label.draw(
                        s,
                        self.text.x,
                        ly,
                        if keyed || hover { HI } else { TEXT },
                        opacity,
                        true,
                    );
                    let width = self.text.w - row.value_x;
                    if !card.metrics.lay.touch || width >= row.value.cell * 2.0 + 1.0 {
                        card.control(
                            s,
                            code,
                            row.value,
                            Rect::new(self.text.x + row.value_x, cy, width, top + h - cy),
                            opacity,
                            active,
                        );
                    }
                } else {
                    s.rect(self.text.at(top + 3.0, 1.0), RULE.fade(opacity));
                    let word = card.words.ui(if model.armed() {
                        "reset_page_ask"
                    } else {
                        "reset_page"
                    });
                    let line = Lines::new(measure, word, Face::Serif, self.row_size, self.text.w);
                    let y = top + (h - line.height()) * 0.5;
                    line.draw(
                        s,
                        self.text.x,
                        y,
                        if model.armed() { QUESTION } else { DANGER },
                        opacity,
                        true,
                    );
                }
                for hit in &mut s.hits[first_hit..] {
                    let bottom = (hit.rect.y + hit.rect.h).min(end);
                    let width = if matches!(hit.tag & 0xff, 0 | TRACK_TAG) {
                        0.0
                    } else {
                        card.ty.tap
                    };
                    hit.rect.y = hit.rect.y.max(self.list.y);
                    hit.rect.h = if active
                        && bottom - hit.rect.y + 0.01 >= card.ty.tap
                        && hit.rect.x + hit.rect.w <= margin + 0.01
                        && hit.rect.w + 0.01 >= width
                    {
                        bottom - hit.rect.y
                    } else {
                        0.0
                    };
                }
                for j in (first_hit..s.hits.len()).rev() {
                    if s.hits[j].rect.h <= 0.0 {
                        s.hits.remove(j);
                    }
                }
            }
        });
    }
}

impl SteppedTabs {
    fn draw(&self, scene: &mut Scene, card: &Card<'_, '_>) {
        let band = self.band;
        let tap = card.ty.tap;
        let selected = card.model.tab();
        let button_width = (band.w * 0.5).min(tap);
        let buttons = self.count > 1 && button_width + 0.01 >= tap;
        let label = if buttons {
            for (x, dir, tab) in [
                (band.x, Dir::Left, (selected + self.count - 1) % self.count),
                (
                    band.x + band.w - button_width,
                    Dir::Right,
                    (selected + 1) % self.count,
                ),
            ] {
                let r = Rect::new(x, band.y, button_width, band.h);
                let code = tab_tag(tab);
                scene.rect(r, CELL);
                card.marker(scene, r, false, false, false, card.pressed(code), 1.0);
                let size = band.h.min(16.0);
                scene.arrow(Arrow {
                    x: r.x + (r.w - size) * 0.5,
                    y: r.y + (r.h - size) * 0.5,
                    size,
                    dir,
                    color: ACCENT,
                    ring: Some(Ring::BLACK_1PX),
                });
                scene.hit(r, code);
            }
            Rect::new(
                band.x + button_width,
                band.y,
                band.w - button_width * 2.0,
                band.h,
            )
        } else {
            band
        };
        if label.w > 0.0 {
            let focused = card.model.bar() && card.model.cursor() == Cursor::Tabs;
            card.marker(scene, label, focused, false, false, false, 1.0);
            card.text(
                scene,
                self.label,
                label,
                Face::Serif,
                card.metrics.lay.font(22.0, 13.0),
                HI,
                Align::Center,
            );
        }
    }
}

impl Card<'_, '_> {
    fn settings_hints(&self, s: &mut Scene, footer: Rect, mut y: f32) {
        let h = self.measure.line(Face::Sans, self.ty.hint).height + 4.0;
        let mut x = footer.x;
        let bottom = footer.y + footer.h;
        let items = hint_items(
            &self.words,
            &self.metrics.state,
            &self.metrics.lay,
            &super::super::Hints::Settings,
        );
        let has_hints = !items.is_empty();
        for (key, label) in items {
            let cw = if matches!(key.as_str(), "Ⓐ" | "Ⓑ") {
                h
            } else {
                self.measure.width(&key, Face::Sans, self.ty.hint) + 10.0
            };
            let w = (cw + 6.0 + self.measure.width(label, Face::Sans, self.ty.hint)).min(footer.w);
            if x + w > footer.x + footer.w {
                x = footer.x;
                y += h + 4.0;
            }
            if y + h > bottom {
                return;
            }
            self.keycap(s, &key, Rect::new(x, y, cw, h));
            self.text(
                s,
                label,
                Rect::new(x + cw + 6.0, y, (w - cw - 6.0).max(1.0), h),
                Face::Sans,
                self.ty.hint,
                HELP,
                Align::Left,
            );
            x += w + 14.0;
        }
        let device = self.words.device(&self.metrics.state, &self.metrics.lay);
        let line = Lines::new(self.measure, &device, Face::Sans, self.ty.note, footer.w);
        if has_hints {
            y += h + 4.0;
        }
        if y + line.height() <= bottom {
            line.draw(s, footer.x, y, HELP, 1.0, false);
        }
    }
}
