//! In-game pause menu, settings and touch layout editor over the held game frame.

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub use scene_card::check::{self as scene_check, render_image};
mod scene_card;

use super::hitbox::Hitboxes;
use super::touch::{TouchConfig, TouchLayout};
use super::touchedit::{EditOut, TouchEdit};
use crate::i18n::{self, Lang};
use crate::launcher::{self, Action};
pub use crate::menu_model::Nav;
use crate::menu_model::{
    Ask, Context, Effect, Hit, Input, Item, MenuModel, Modality, Page, VOLUME,
};
use crate::settings::Settings;
use crate::settings_store::Ctl;
use th08_render::gfx::{BlitOptions, Gfx, SafeArea};
use winit::event::{ElementState, WindowEvent};
use winit::keyboard::{KeyCode, NativeKeyCode, PhysicalKey};
use winit::window::Window;

impl Nav {
    // Keyboard; Esc, F1 and Android Back go through the app (`PortMenu::back`).
    pub fn of_key(k: KeyCode, shift: bool) -> Option<Self> {
        Some(match k {
            KeyCode::ArrowUp => Self::Up,
            KeyCode::Tab if shift => Self::Up,
            KeyCode::ArrowDown | KeyCode::Tab => Self::Down,
            KeyCode::ArrowLeft => Self::Left,
            KeyCode::ArrowRight => Self::Right,
            KeyCode::KeyZ | KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                Self::Activate
            }
            KeyCode::KeyX | KeyCode::Backspace => Self::Back,
            KeyCode::KeyQ | KeyCode::PageUp => Self::PrevTab,
            KeyCode::KeyE | KeyCode::PageDown => Self::NextTab,
            _ => return None,
        })
    }

    // A gamepad button in `joystick` order: A, B, LB, RB and the d-pad.
    pub fn of_button(i: usize) -> Option<Self> {
        Some(match i {
            0 => Self::Activate,
            1 => Self::Back,
            4 => Self::PrevTab,
            5 => Self::NextTab,
            12 => Self::Up,
            13 => Self::Down,
            14 => Self::Left,
            15 => Self::Right,
            _ => return None,
        })
    }

    // Stick / hat edges (axes of ±1000, y down-positive) from `prev` to `now`.
    fn of_axes(prev: [i32; 2], now: [i32; 2]) -> Vec<Self> {
        let mut out = Vec::new();
        for (i, (neg, pos)) in [(Self::Left, Self::Right), (Self::Up, Self::Down)]
            .into_iter()
            .enumerate()
        {
            if now[i] > STICK_NAV && prev[i] <= STICK_NAV {
                out.push(pos);
            } else if now[i] < -STICK_NAV && prev[i] >= -STICK_NAV {
                out.push(neg);
            }
        }
        out
    }
}

// Stick / hat deflection that moves the focus once.
const STICK_NAV: i32 = 600;

// Where the card goes: the right pillar beside the moved picture, a column over the 4:3 playfield, or the side
// bars of a wide touch screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Pillar,
    Column,
    Split,
}

// Where and how big the menu is for one window. A point is one pixel of the mock-up at its reference size
// (1920×1080 pillar and phone, 1280×960 column), so the menu scales with the game picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    // Window px per point.
    pub ppp: f32,
    pub shape: Shape,
    // The safe area the held frame is drawn in: narrowed by the pillar.
    pub picture: SafeArea,
    // The game frame in window px: x, y, w, h.
    pub frame: [f32; 4],
    // The window's scale factor (Android: dp → px).
    pub density: f32,
    pub touch: bool,
    // The layout editor's px per point.
    pub edit_ppp: f32,
}

// Pillar width at the reference size, points.
const PILLAR: f32 = 480.0;
// A phone side bar's least width, points.
const SPLIT_BAR: f32 = 420.0;
// The picture may shrink to this share of its full size to make room for the pillar.
const SHEET_MIN_PICTURE: f32 = 0.8;
// Touch: 120 points are at least 48 dp.
const TOUCH_PX_PER_DP: f32 = 2.5;

// `Gfx::frame_rect` for a safe area.
fn frame_in(safe: SafeArea, (w, h): (u32, u32), integer: bool) -> [f32; 4] {
    let [x, y, sw, sh] = safe.rect(w, h);
    let mut s = (sw / 640.0).min(sh / 480.0);
    if integer && s >= 1.0 {
        s = s.floor();
    }
    let (vw, vh) = ((640.0 * s).round(), (480.0 * s).round());
    [
        x + ((sw - vw) / 2.0).floor(),
        y + ((sh - vh) / 2.0).floor(),
        vw,
        vh,
    ]
}

#[expect(
    clippy::cast_sign_loss,
    reason = "the pillar is narrower than the safe width"
)]
// `density`: the window's scale factor; `touch`: a touch screen is the main input; `integer`: integer scaling.
pub fn layout(
    safe: SafeArea,
    (w, h): (u32, u32),
    density: f32,
    touch: bool,
    integer: bool,
) -> Layout {
    let [_, _, sw, sh] = safe.rect(w, h);
    let fit = |width: f32| (width / 640.0).min(sh / 480.0);
    let f = fit(sw);
    let floor = if touch {
        density / TOUCH_PX_PER_DP
    } else {
        density * 0.6
    };
    let edit_ppp = super::ui_scale(sw, sh, density, touch);
    let mk = |shape, ppp: f32, picture| Layout {
        ppp,
        shape,
        picture,
        frame: frame_in(picture, (w, h), integer),
        density,
        touch,
        edit_ppp,
    };
    if sw > sh {
        let u = (f / 2.25).max(floor);
        // Every landscape phone gets the side bars: the picture shrinks (down to `SHEET_MIN_PICTURE`) until both
        // bars are `SPLIT_BAR` points wide.
        let bar = SPLIT_BAR * u;
        if touch && fit(sw - 2.0 * bar) >= SHEET_MIN_PICTURE * f {
            let room = (sw - 640.0 * f) / 2.0;
            let inset = if room >= bar { 0 } else { bar.ceil() as u32 };
            let picture = SafeArea {
                left: safe.left + inset,
                right: safe.right + inset,
                ..safe
            };
            return mk(Shape::Split, u, picture);
        }
        let rest = sw - PILLAR * u;
        if rest > 0.0 && fit(rest) >= SHEET_MIN_PICTURE * f && sh / u >= 600.0 {
            let free = (sw - (640.0 * fit(rest)).floor()).max(PILLAR * u).floor();
            let picture = SafeArea {
                right: safe.right + free as u32,
                ..safe
            };
            return mk(Shape::Pillar, (fit(rest) / 2.25).max(floor), picture);
        }
    }
    mk(Shape::Column, (f / 2.0).max(floor), safe)
}

impl Layout {
    // A font size of `mock` points, at least `min_dp` dp (touch) / OS points (desktop).
    fn font(&self, mock: f32, min_dp: f32) -> f32 {
        mock.max(min_dp * self.density / self.ppp)
    }
}

impl Effect {
    // What the app does for this request; Hitboxes and the layout editor stay in the menu.
    pub fn action(self) -> Option<Action> {
        match self {
            Self::Resume => Some(Action::Resume),
            Self::Quit => Some(Action::QuitToTitle),
            Self::Retry => Some(Action::Retry),
            Self::Screenshot => Some(Action::Screenshot),
            Self::Speed(r) => Some(Action::Speed(r)),
            _ => None,
        }
    }
}

#[expect(clippy::struct_excessive_bools, reason = "independent menu flags")]
pub struct PortMenu {
    // The `live` settings rows; the language row sets the menu's language.
    menu: MenuModel,
    // A row changed since the last `take_changed`.
    changed: bool,
    // "Give up and retry" / "Quit to title" are offered (`quittitle::available`).
    pub quit_ok: bool,
    opened: (Lang, bool),
    // The active gamepad's name for the device line (set by the app before each redraw).
    pub controller: Option<String>,
    // Active Cheats rows (`Settings::active_cheats`), shown as a no-saves note.
    pub cheats: Vec<&'static str>,
    // The last screenshot's outcome (set by the app).
    pub status: Option<String>,
    // The speed row's rate (practice slow motion or replay transport); None hides it.
    pub speed: Option<(u32, u32)>,
    // Slow motion was used: score.dat and replays are not saved.
    pub no_saves: bool,
    // The paused stage, difficulty and team (`stage_line`), the heading's caption.
    pub stage: Option<StageLine>,
    // The live overlay settings (None: no overlay, no layout editor), the open editor, a saved layout not yet taken.
    touch: Option<TouchConfig>,
    edit: Option<TouchEdit>,
    saved: Option<TouchLayout>,
    // Key / pad presses since the last pass.
    navs: Vec<Nav>,
    mods: winit::keyboard::ModifiersState,
    axes: [i32; 2],
    scene: SceneCard,
    // What the last presented frame showed.
    shown: Option<Shown>,
    // The last pass could not get a surface image.
    retry: bool,
}

#[derive(Default)]
struct SceneCard {
    shown: Option<th08_ui::scene::Scene>,
    shown_blit: Option<BlitOptions>,
    pointer: scene_card::pointer::Pointer,
    effects: Vec<Effect>,
    input_view: Option<Shown>,
    unfocused: bool,
    scroll_frame: Option<web_time::Instant>,
    #[cfg(all(target_os = "android", debug_assertions))]
    scroll_trace: Option<(usize, u32, &'static str)>,
}

impl SceneCard {
    fn blit_needs_frame(&self, blit: BlitOptions) -> bool {
        self.shown_blit.is_some_and(|shown| shown != blit)
    }

    fn invalidate(&mut self, menu: &mut MenuModel) {
        self.pointer.cancel();
        self.scroll_frame = None;
        #[cfg(all(target_os = "android", debug_assertions))]
        {
            self.scroll_trace = None;
        }
        menu.cancel_drag();
        if self.shown.take().is_some() {
            menu.apply(Input::HoverEnd);
        }
    }

    fn on_event(&mut self, ev: &WindowEvent, menu: &mut MenuModel) -> bool {
        if matches!(
            ev,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
        ) {
            self.invalidate(menu);
            return true;
        }
        let screen = Shown::current(menu, false);
        let was_animating = menu.animating();
        self.effects
            .extend(self.pointer.event(ev, self.shown.as_ref(), menu));
        match (was_animating, menu.animating()) {
            (false, true) => self.scroll_frame = Some(web_time::Instant::now()),
            (_, false) => self.scroll_frame = None,
            _ => {}
        }
        if screen != Shown::current(menu, false) {
            self.invalidate(menu);
        }
        false
    }

    #[cfg(all(target_os = "android", debug_assertions))]
    fn trace_present(&mut self, menu: &MenuModel, scene: &th08_ui::scene::Scene) {
        if menu.page() == Page::Settings {
            let phase = if self.pointer.scrolling() {
                "drag"
            } else if menu.animating() {
                "coast"
            } else {
                "idle"
            };
            let tab = menu.tab();
            let offset = menu.scroll();
            let state = (tab, offset.to_bits(), phase);
            if self.scroll_trace.replace(state) != Some(state)
                && let Some(hit) = scene
                    .hits
                    .iter()
                    .find(|hit| hit.tag == scene_card::settings::LIST)
            {
                let r = hit.rect;
                let [x, y, w, h] = [r.x, r.y, r.w, r.h].map(|v| (v * scene.scale).round());
                log::info!(
                    "scene settings: tab={tab} offset={offset:.2} phase={phase} viewport={x},{y},{w},{h}"
                );
            }
        } else {
            self.scroll_trace = None;
        }
    }
}

// The screen one frame shows; a change between presented frames is a transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Card,
    Confirm,
    Settings(usize),
    Layout,
}

impl Shown {
    fn current(menu: &MenuModel, editing: bool) -> Self {
        if editing {
            Self::Layout
        } else if menu.page() == Page::Settings {
            Self::Settings(menu.tab())
        } else if menu.ask().is_some() {
            Self::Confirm
        } else {
            Self::Card
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Confirm => "confirm",
            Self::Settings(_) => "settings",
            Self::Layout => "layout",
        }
    }
}

fn prepare_frame(menu: &mut MenuModel, navs: &mut Vec<Nav>, card: &mut SceneCard) -> Vec<Effect> {
    if navs.is_empty() {
        return Vec::new();
    }
    let screen = Shown::current(menu, false);
    menu.cancel_drag();
    let effects = navs
        .drain(..)
        .flat_map(|nav| menu.apply(Input::Nav(nav)))
        .collect();
    if screen == Shown::current(menu, false) {
        card.pointer.cancel();
    } else {
        card.invalidate(menu);
    }
    effects
}

impl PortMenu {
    pub fn new(s: &Settings, touch: Option<TouchConfig>) -> Self {
        let modality = if touch.is_some() {
            Modality::Touch
        } else {
            Modality::Keys
        };
        let menu = MenuModel::new(
            crate::settings_store::SettingsStore::port_menu(s, touch.is_some()),
            modality,
        );
        Self {
            menu,
            changed: false,
            quit_ok: false,
            opened: (i18n::resolve(s.language), s.now_playing),
            controller: None,
            cheats: Vec::new(),
            status: None,
            speed: None,
            no_saves: false,
            stage: None,
            touch,
            edit: None,
            saved: None,
            navs: Vec::new(),
            mods: winit::keyboard::ModifiersState::empty(),
            axes: [0; 2],
            scene: SceneCard::default(),
            shown: None,
            retry: false,
        }
    }

    pub fn request_frames(&mut self, window: &Window, blit: BlitOptions) {
        let view_key = if self.edit.is_some() {
            1 << 62
        } else {
            self.scene
                .pointer
                .pressed()
                .map_or(0, |tag| u64::from(tag) + 1)
        };
        self.menu.set_view_key(view_key);
        let held = if let Some(edit) = &self.edit {
            edit.blit_needs_frame(blit)
        } else {
            self.scene.blit_needs_frame(blit)
        };
        if self.menu.take_frame() | held | std::mem::take(&mut self.retry) {
            window.request_redraw();
        }
    }

    fn input_view(&self) -> Shown {
        Shown::current(&self.menu, self.edit.is_some())
    }

    fn sync_pointer_view(&mut self) {
        if self
            .scene
            .input_view
            .is_some_and(|old| old != self.input_view())
        {
            self.scene.input_view = None;
            self.scene.invalidate(&mut self.menu);
        }
    }

    // Esc / Android Back: closes the layout editor, the settings page or the Retry / Quit question; false when
    // the menu itself should close.
    pub fn back(&mut self) -> bool {
        self.scene.invalidate(&mut self.menu);
        if self.edit.take().is_some() {
            return true;
        }
        self.menu.back()
    }

    // The layout editor is open (F1 / Select then close it first).
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    // A gamepad button press (`joystick` order); true when the menu needs a redraw.
    pub fn pad_button(&mut self, i: usize) -> bool {
        let n = Nav::of_button(i).filter(|_| self.edit.is_none());
        self.navs.extend(n);
        n.is_some()
    }

    // The event-fed pad's stick / hat (Android); true when the menu needs a redraw.
    pub fn pad_axes(&mut self, axes: [i32; 2]) -> bool {
        let n = Nav::of_axes(std::mem::replace(&mut self.axes, axes), axes);
        let any = !n.is_empty() && self.edit.is_none();
        if any {
            self.navs.extend(n);
        }
        any
    }

    // The live rows changed since the last call: (key, value text) of every shown row.
    pub fn take_changed(&mut self) -> Option<Vec<(&'static str, String)>> {
        std::mem::take(&mut self.changed).then(|| self.menu.live_values())
    }

    // The language and `now_playing` the menu opened with.
    pub fn opened_with(&self) -> (Lang, bool) {
        self.opened
    }

    // Writes the rows changed in the menu to port.cfg.
    pub fn save(&self) {
        self.menu.store.save_changes();
    }

    // A layout the editor saved since the last call.
    pub fn take_layout(&mut self) -> Option<TouchLayout> {
        self.saved.take()
    }

    pub fn on_event(&mut self, ev: &WindowEvent) -> bool {
        if let WindowEvent::ModifiersChanged(m) = ev {
            self.mods = m.state();
        }
        if let Some(edit) = &mut self.edit {
            self.scene.pointer.event(ev, None, &mut self.menu);
            if let WindowEvent::Focused(focused) = ev {
                self.scene.unfocused = !focused;
            }
            let mouse = self.scene.pointer.mouse().map(|p| p.cast::<f32>().into());
            let (redraw, done) = edit.on_event(ev, mouse, self.mods);
            if let Some(done) = done {
                self.finish_edit(done);
            }
            return redraw;
        }
        if let WindowEvent::KeyboardInput { event, .. } = ev {
            let n = match event.physical_key {
                PhysicalKey::Code(k) => Nav::of_key(k, self.mods.shift_key()),
                PhysicalKey::Unidentified(NativeKeyCode::Android(c)) => {
                    crate::joystick::android_button(c).and_then(Nav::of_button)
                }
                _ => None,
            };
            if let Some(n) = n {
                let once = matches!(n, Nav::Activate | Nav::Back);
                if event.state == ElementState::Pressed && !(once && event.repeat) {
                    self.navs.push(n);
                    return true;
                }
                return false;
            }
        }
        self.scene_menu_event(ev)
    }

    fn scene_menu_event(&mut self, ev: &WindowEvent) -> bool {
        self.sync_pointer_view();
        let view = self.input_view();
        let card = &mut self.scene;
        match ev {
            WindowEvent::Focused(focused) => {
                card.unfocused = !focused;
                card.on_event(ev, &mut self.menu);
                true
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                card.input_view = None;
                card.on_event(ev, &mut self.menu)
            }
            _ if !card.unfocused && self.navs.is_empty() && card.input_view == Some(view) => {
                card.on_event(ev, &mut self.menu)
            }
            _ => {
                card.pointer.event(ev, None, &mut self.menu);
                false
            }
        }
    }

    // One pass: the game frame (left of the pillar when docked), the card or settings page.
    pub fn redraw(&mut self, window: &Window, gfx: &mut Gfx) -> Option<Action> {
        self.sync_pointer_view();
        let size = window.inner_size();
        gfx.resize(size.width, size.height);
        let (w, h) = gfx.surface_size();
        let s = gfx.safe;
        let touch_ui = cfg!(target_os = "android") || self.touch.is_some();
        let lay = layout(
            s,
            (w, h),
            window.scale_factor() as f32,
            touch_ui,
            gfx.blit_options.integer,
        );
        let todo = std::mem::take(&mut self.scene.effects);
        if let Some(action) = self.run_dos(todo, gfx) {
            return Some(action);
        }
        self.menu.set_context(self.menu_state(gfx).context(&lay));
        let todo = prepare_frame(&mut self.menu, &mut self.navs, &mut self.scene);
        if let Some(action) = self.run_dos(todo, gfx) {
            return Some(action);
        }
        self.sync_pointer_view();
        self.scene.input_view = Some(self.input_view());
        if self.edit.is_some() {
            self.redraw_editor(gfx, lay, window.scale_factor());
        } else {
            self.redraw_scene(gfx, lay);
        }
        None
    }

    // A frame showing `now` reached the screen: ends the transition it completes.
    fn note_shown(&mut self, now: Shown) {
        use super::transition;
        match self.shown.replace(now) {
            Some(Shown::Settings(a)) if matches!(now, Shown::Settings(b) if a != b) => {
                transition::begin("tab".into());
            }
            Some(was) if was.name() != now.name() => {
                transition::begin(format!("{}>{}", was.name(), now.name()));
            }
            _ => {}
        }
        transition::presented();
    }

    // Carries out what the card asked for; the action for the app, if any.
    fn run_dos(&mut self, todo: Vec<Effect>, gfx: &mut Gfx) -> Option<Action> {
        let mut act = None;
        for d in todo {
            if matches!(d, Effect::ScrollMoved | Effect::HoverChanged) {
                continue;
            }
            act = d.action().or(act);
            match d {
                Effect::SettingsChanged => self.changed = true,
                Effect::Hitboxes(to) => super::hitbox::set_mode(gfx, to),
                Effect::EditLayout => {
                    if let Some(t) = &self.touch {
                        self.scene.invalidate(&mut self.menu);
                        self.edit = Some(TouchEdit::new(t.clone()));
                    }
                }
                _ => {}
            }
        }
        act
    }

    fn menu_state(&self, gfx: &mut Gfx) -> MenuState<'_> {
        MenuState {
            pad: self.controller.as_deref(),
            touch: self.touch.is_some(),
            cheats: &self.cheats,
            hitboxes: super::hitbox::mode(gfx),
            status: self.status.as_deref(),
            speed: self.speed,
            no_saves: self.no_saves,
            quit: self.quit_ok,
            stage: self.stage.as_ref(),
        }
    }

    fn finish_edit(&mut self, done: EditOut) {
        if let EditOut::Save(layout) = done {
            if let Some(touch) = &mut self.touch {
                touch.layout = layout.clone();
            }
            self.saved = Some(layout);
        }
        self.edit = None;
    }

    fn redraw_editor(&mut self, gfx: &mut Gfx, lay: Layout, density: f64) {
        self.menu.set_moved(false);
        let edit = self.edit.as_mut().expect("active editor");
        edit.set_window(gfx.surface_size(), density, gfx.safe, lay.edit_ppp);
        gfx.recover_if_lost();
        let measure = gfx.scene_renderer().expect("Scene renderer").measure();
        let scene = edit.scene(self.menu.store.lang(), measure);
        let shown = gfx.present_scene(&scene);
        if shown {
            edit.presented(scene, gfx.blit_options);
            self.note_shown(Shown::Layout);
        }
        self.retry = !shown;
    }

    fn redraw_scene(&mut self, gfx: &mut Gfx, lay: Layout) {
        let (safe, size) = (gfx.safe, gfx.surface_size());
        let measure = gfx.scene_renderer().expect("Scene renderer").measure();
        let settings = (self.menu.page() == Page::Settings).then(|| {
            scene_card::settings::SettingsLayout::new(&self.menu, lay, safe, size, measure)
        });
        let card_layout = if settings.is_none() {
            let metrics = scene_card::Metrics {
                lay,
                safe,
                size,
                state: self.menu_state(gfx),
                pressed: self.scene.pointer.pressed(),
            };
            let measure = gfx.scene_renderer().expect("Scene renderer").measure();
            Some(scene_card::CardLayout::new(&self.menu, &metrics, measure))
        } else {
            None
        };
        let geometry = if let Some(page) = &settings {
            Some(page.geometry.clone())
        } else if self.menu.ask().is_none() {
            Some(
                card_layout
                    .as_ref()
                    .and_then(scene_card::CardLayout::geometry)
                    .cloned()
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        if let Some(geometry) = geometry {
            let card = &mut self.scene;
            self.menu.apply(Input::Geometry(geometry));
            if self.menu.animating() {
                let now = web_time::Instant::now();
                let dt = card
                    .scroll_frame
                    .replace(now)
                    .map_or(1.0 / 60.0, |at| (now - at).as_secs_f32().min(0.05));
                self.menu.apply(Input::Frame { dt });
            }
            self.menu.apply(Input::Settle);
            if !self.menu.animating() {
                card.scroll_frame = None;
            }
        }
        self.menu.set_moved(false);
        let pressed = self.scene.pointer.pressed();
        let metrics = scene_card::Metrics {
            lay,
            safe,
            size,
            state: self.menu_state(gfx),
            pressed,
        };
        let measure = gfx.scene_renderer().expect("Scene renderer").measure();
        let scene = if let Some(page) = settings {
            page.scene(&self.menu, &metrics, measure)
        } else {
            card_layout
                .expect("pause card")
                .scene(&self.menu, &metrics, measure)
        };
        gfx.safe = lay.picture;
        let shown = gfx.present_scene(&scene);
        gfx.safe = safe;
        if shown {
            let showing = Shown::current(&self.menu, false);
            #[cfg(all(target_os = "android", debug_assertions))]
            if self.shown != Some(showing) {
                scene_card::trace_targets(&self.menu, &scene);
            }
            let card = &mut self.scene;
            card.shown_blit = Some(gfx.blit_options);
            #[cfg(all(target_os = "android", debug_assertions))]
            card.trace_present(&self.menu, &scene);
            if scene_card::pointer::list_region(&scene).is_some() && !card.unfocused {
                card.pointer.refresh_hover(&scene, &mut self.menu);
            }
            card.shown = Some(scene);
            self.note_shown(showing);
        }
        self.retry = !shown;
    }
}

// What the card shows; `touch`: the overlay is on; `quit`: Retry and Quit are offered.
struct MenuState<'a> {
    pad: Option<&'a str>,
    touch: bool,
    cheats: &'a [&'static str],
    hitboxes: Hitboxes,
    status: Option<&'a str>,
    speed: Option<(u32, u32)>,
    no_saves: bool,
    quit: bool,
    stage: Option<&'a StageLine>,
}

impl MenuState<'_> {
    fn context(&self, lay: &Layout) -> Context {
        Context {
            overlay: self.touch,
            touch_screen: lay.touch,
            hitboxes: self.hitboxes,
            speed: self.speed,
            rates: &crate::transport::SLOW,
            quit: self.quit,
            split: lay.shape == Shape::Split,
        }
    }
}

// The paused stage ("1" … "6B", "Extra"), difficulty word and shot type (0–11), while a stage is played.
#[derive(Clone, Copy, Debug)]
pub struct StageLine {
    pub stage: &'static str,
    pub rank: u8,
    pub shot: u8,
}

pub fn stage_line(w: &th08_core::world::World) -> Option<StageLine> {
    const STAGES: [&str; 9] = ["1", "2", "3", "4A", "4B", "5", "6A", "6B", "Extra"];
    let g = &w.game;
    if g.scene != th08_core::types::SceneId::Game {
        return None;
    }
    Some(StageLine {
        stage: STAGES.get(g.stage)?,
        rank: u8::try_from(g.difficulty).ok().filter(|&d| d < 5)?,
        shot: g.shot,
    })
}

struct Words {
    lang: Lang,
}

impl Words {
    fn ui(&self, id: &str) -> &'static str {
        i18n::ui(self.lang, id)
    }

    fn item(&self, it: Item) -> &'static str {
        match it {
            Item::Resume => self.ui("resume"),
            Item::Hitboxes => {
                crate::settings::find("hitboxes").map_or("Hitboxes", |e| i18n::label(self.lang, e))
            }
            Item::Volume => self.ui("volume"),
            Item::Speed => self.ui("slow_motion"),
            Item::Screenshot => self.ui("screenshot"),
            Item::TouchLayout => self.ui("touch_layout"),
            Item::Settings => self.ui("settings_heading"),
            Item::Retry => self.ui("retry_title"),
            Item::Quit => self.ui("quit_title"),
        }
    }

    // The original's Latin item captions under the Japanese words (ja only).
    fn latin(&self, it: Item) -> Option<&'static str> {
        (self.lang == Lang::Ja).then_some(())?;
        match it {
            Item::Resume => Some("Return to Game"),
            Item::Retry => Some("Give up and Retry"),
            Item::Quit => Some("Quit and Return to Title"),
            _ => None,
        }
    }

    fn help(&self, it: Item) -> &'static str {
        match it {
            Item::Resume => self.ui("help_resume"),
            Item::Hitboxes => {
                crate::settings::find("hitboxes").map_or("", |e| i18n::summary(self.lang, e))
            }
            Item::Volume => {
                crate::settings::find(VOLUME).map_or("", |e| i18n::summary(self.lang, e))
            }
            Item::Speed => self.ui("help_speed"),
            Item::Screenshot => self.ui("help_screenshot"),
            Item::TouchLayout => self.ui("help_touch_layout"),
            Item::Settings => self.ui("help_settings"),
            Item::Retry => self.ui("help_retry"),
            Item::Quit => self.ui("help_quit"),
        }
    }

    // `team`: add the shot type's team ("Stage 1 · Normal · Reimu & Yukari"); the phone's bar is too narrow.
    fn heading_caption(&self, m: &MenuState<'_>, team: bool) -> String {
        if self.lang == Lang::Ja {
            return "Pause".into();
        }
        m.stage.map_or_else(String::new, |l| {
            let mut c = if l.stage == "Extra" {
                "Extra".to_string()
            } else {
                i18n::ui_fmt(
                    self.lang,
                    "stage_line",
                    &[
                        ("stage", l.stage),
                        ("difficulty", rank_word(self.lang, l.rank)),
                    ],
                )
            };
            if let Some(t) = team.then(|| team_name(self.lang, l.shot)).flatten() {
                c.push_str(" · ");
                c.push_str(t);
            }
            c
        })
    }

    fn device(&self, m: &MenuState<'_>, lay: &Layout) -> String {
        let dev = match m.pad {
            Some(p) => p.to_string(),
            None if lay.touch => self.ui("device_touch").into(),
            None => self.ui("device_keyboard").into(),
        };
        format!("{dev} · {}", version(self.lang))
    }

    fn notes(&self, m: &MenuState<'_>) -> Vec<String> {
        let mut v: Vec<String> = launcher::cheats_note(self.lang, m.cheats)
            .into_iter()
            .collect();
        if m.no_saves {
            v.push(self.ui("slow_nosave").into());
        }
        v.extend(m.status.map(str::to_string));
        v
    }
}

// The table's help texts start lower-case (they are also `--help` lines); the menu shows them as a sentence.
pub(crate) fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

// The difficulty's word in `lang` (the `rank` setting's words).
fn rank_word(lang: Lang, d: u8) -> &'static str {
    ["easy", "normal", "hard", "lunatic", "extra"]
        .get(usize::from(d))
        .and_then(|v| crate::settings::find("rank").and_then(|e| i18n::word(lang, e, v)))
        .unwrap_or("?")
}

fn team_name(lang: Lang, shot: u8) -> Option<&'static str> {
    let e = crate::settings::find("player")?;
    let crate::settings::Kind::Enum(ids) = e.kind else {
        return None;
    };
    i18n::word(lang, e, ids.get(usize::from(shot))?)
}

fn version(lang: Lang) -> String {
    i18n::ui_fmt(lang, "version", &[("version", launcher::short_version())])
}

// Key hints: plain glyphs on keyboard, A / B discs on a pad, none on touch.
enum Hints {
    Card,
    Confirm,
    Settings,
}

fn hint_items(
    w: &Words,
    m: &MenuState<'_>,
    lay: &Layout,
    which: &Hints,
) -> Vec<(String, &'static str)> {
    if m.pad.is_none() && lay.touch {
        return Vec::new();
    }
    let pad = m.pad.is_some();
    let k = |key: &str, pad_key: &str| -> String { if pad { pad_key } else { key }.to_string() };
    let mut v = vec![(k("↑↓", "↑↓"), w.ui("hint_move"))];
    if !matches!(which, Hints::Confirm) {
        v.push((k("←→", "←→"), w.ui("hint_change")));
    }
    v.push((k("Z", "Ⓐ"), w.ui("hint_select")));
    match which {
        Hints::Card => v.push((k("Esc", "Ⓑ"), w.ui("hint_resume"))),
        Hints::Confirm => v.push((k("X", "Ⓑ"), w.ui("hint_back"))),
        Hints::Settings => {
            v.push((k("X", "Ⓑ"), w.ui("hint_back")));
            v.push((k("Q E", "LB RB"), w.ui("hint_tabs")));
        }
    }
    v
}

// The control a card item shows on its row.
fn item_ctl(
    it: Item,
    m: &MenuState<'_>,
    model: &crate::settings_store::SettingsStore,
    lang: Lang,
) -> Ctl {
    match it {
        Item::Hitboxes => Ctl::Choices {
            words: Hitboxes::IDS
                .iter()
                .map(|id| {
                    crate::settings::find("hitboxes")
                        .and_then(|e| i18n::word(lang, e, id))
                        .unwrap_or(id)
                        .to_string()
                })
                .collect(),
            sel: Some(m.hitboxes as usize),
        },
        Item::Volume if model.live_keys().contains(&VOLUME) => model.ctl(VOLUME, lang),
        Item::Speed => {
            let now = m.speed.unwrap_or((1, 1));
            let rates = crate::transport::SLOW;
            Ctl::Choices {
                words: rates
                    .iter()
                    .map(|&r| crate::transport::rate_label(lang, r))
                    .collect(),
                sel: rates.iter().position(|&r| r == now),
            }
        }
        _ => Ctl::None,
    }
}

// The help line of the card: the focused item under keys, the hovered one under the mouse.
fn card_help(menu: &MenuModel, words: &Words) -> &'static str {
    let yes = if menu.bar() {
        Some(menu.yes())
    } else {
        match menu.hovered() {
            Some(Hit::Yes(y)) => Some(y),
            _ => None,
        }
    };
    let item = if menu.bar() {
        Some(menu.item())
    } else {
        match menu.hovered() {
            Some(Hit::Item(it)) => Some(it),
            _ => None,
        }
    };
    match (menu.ask(), yes, item) {
        (Some(a), Some(true), _) => words.help(match a {
            Ask::Retry => Item::Retry,
            Ask::Quit => Item::Quit,
        }),
        (Some(_), Some(false), _) => words.ui("help_keep"),
        (None, _, Some(it)) => words.help(it),
        _ => "",
    }
}

// What a `render_image` shows besides the settings.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
#[derive(Clone, Debug, Default)]
pub struct Shot {
    pub quit: bool,
    pub touch: bool,
    // The window's scale factor (dp → px).
    pub density: f32,
    pub pad: Option<String>,
    pub speed: Option<(u32, u32)>,
    pub no_saves: bool,
    pub status: Option<String>,
    pub stage: Option<StageLine>,
    // The settings page open at this tab.
    pub settings: Option<usize>,
    // The Retry / Quit question open.
    pub ask: Option<ShotAsk>,
    // Key presses before the shot.
    pub navs: Vec<Nav>,
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotAsk {
    Retry,
    Quit,
}

// Tools: the safe area to capture the game frame in, so it sits where the menu's pillar leaves it.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn picture_safe(safe: SafeArea, size: (u32, u32), shot: &Shot, integer: bool) -> SafeArea {
    layout(safe, size, shot.density.max(1.0), shot.touch, integer).picture
}

// The game frame's window rect (x, y, w, h) inside `picture_safe`.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn picture_frame(safe: SafeArea, size: (u32, u32), shot: &Shot, integer: bool) -> [f32; 4] {
    layout(safe, size, shot.density.max(1.0), shot.touch, integer).frame
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn shot_texture(gfx: &Gfx, frame: &image::RgbaImage) -> wgpu::Texture {
    let (w, h) = frame.dimensions();
    let tex = gfx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("port menu shot"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: gfx.surface_format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut px = frame.clone().into_raw();
    if matches!(
        gfx.surface_format(),
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    ) {
        px.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p.swap(0, 2));
    }
    gfx.queue.write_texture(
        tex.as_image_copy(),
        &px,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        tex.size(),
    );
    tex
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> crate::settings_store::SettingsStore {
        crate::settings_store::SettingsStore::port_menu(&Settings::default(), false)
    }

    #[test]
    fn keys_and_buttons() {
        assert_eq!(Nav::of_key(KeyCode::KeyZ, false), Some(Nav::Activate));
        assert_eq!(Nav::of_key(KeyCode::Enter, false), Some(Nav::Activate));
        assert_eq!(Nav::of_key(KeyCode::KeyX, false), Some(Nav::Back));
        assert_eq!(Nav::of_key(KeyCode::Tab, true), Some(Nav::Up));
        assert_eq!(Nav::of_key(KeyCode::KeyE, false), Some(Nav::NextTab));
        assert_eq!(Nav::of_key(KeyCode::Escape, false), None);
        assert_eq!(Nav::of_key(KeyCode::F1, false), None);
        assert_eq!(Nav::of_button(0), Some(Nav::Activate));
        assert_eq!(Nav::of_button(1), Some(Nav::Back));
        assert_eq!(Nav::of_button(13), Some(Nav::Down));
        assert_eq!(Nav::of_button(crate::joystick::MENU_BUTTON), None);
        assert_eq!(Nav::of_axes([0, 0], [1000, 0]), [Nav::Right]);
        assert_eq!(Nav::of_axes([1000, 0], [1000, 0]), []);
        assert_eq!(Nav::of_axes([0, 0], [0, -800]), [Nav::Up]);
    }

    #[test]
    fn queued_back_shows_the_card_in_the_same_frame() {
        for nav in [
            Nav::of_key(KeyCode::KeyX, false),
            Nav::of_key(KeyCode::Backspace, false),
            Nav::of_button(
                crate::joystick::android_button(crate::joystick::ANDROID_KEYS[1]).unwrap(),
            ),
        ] {
            let mut menu = MenuModel::new(model(), Modality::Keys);
            let mut scene = SceneCard {
                shown: Some(resume_scene(1.0, 0.0)),
                ..SceneCard::default()
            };
            menu.open_settings(0);
            let mut queue = vec![nav.unwrap()];
            let effects = prepare_frame(&mut menu, &mut queue, &mut scene);
            assert_eq!(Shown::current(&menu, false), Shown::Card);
            assert!(scene.shown.is_none());
            assert!(queue.is_empty());
            assert!(!effects.contains(&Effect::Resume));
        }
    }

    fn resume_scene(scale: f32, x: f32) -> th08_ui::scene::Scene {
        let mut scene = th08_ui::scene::Scene::new(scale);
        scene.hit(
            th08_ui::scene::Rect::new(x, 0.0, 20.0, 20.0),
            (Item::Resume as u32) << 8,
        );
        scene
    }

    fn click(state: ElementState) -> WindowEvent {
        WindowEvent::MouseInput {
            device_id: winit::event::DeviceId::dummy(),
            state,
            button: winit::event::MouseButton::Left,
        }
    }

    #[test]
    fn scene_resize_keeps_mouse_position_and_discards_old_hit_regions_and_grabs() {
        let mut menu = MenuModel::new(model(), Modality::Keys);
        let mut card = SceneCard {
            shown: Some(resume_scene(1.0, 20.0)),
            ..SceneCard::default()
        };
        card.on_event(
            &WindowEvent::CursorMoved {
                device_id: winit::event::DeviceId::dummy(),
                position: winit::dpi::PhysicalPosition::new(24.0, 10.0),
            },
            &mut menu,
        );
        card.on_event(&click(ElementState::Pressed), &mut menu);
        assert!(card.pointer.pressed().is_some());

        assert!(card.on_event(
            &WindowEvent::Resized(winit::dpi::PhysicalSize::new(1920, 1080)),
            &mut menu
        ));
        assert!(card.shown.is_none());
        card.on_event(&click(ElementState::Released), &mut menu);
        card.on_event(&click(ElementState::Pressed), &mut menu);
        card.shown = Some(resume_scene(2.0, 10.0));
        card.on_event(&click(ElementState::Released), &mut menu);
        assert!(!card.effects.contains(&Effect::Resume));

        card.on_event(&click(ElementState::Pressed), &mut menu);
        card.on_event(&click(ElementState::Released), &mut menu);
        assert!(card.effects.contains(&Effect::Resume));
    }

    #[test]
    fn scene_invalidation_drops_the_finger_and_cursor_exit_forgets_the_mouse() {
        use winit::event::{DeviceId, Touch, TouchPhase};
        let device_id = DeviceId::dummy();
        let position = winit::dpi::PhysicalPosition::new(10.0, 10.0);
        let finger = |id, phase| {
            WindowEvent::Touch(Touch {
                device_id,
                phase,
                location: position,
                force: None,
                id,
            })
        };
        for exit in [
            WindowEvent::CursorLeft { device_id },
            WindowEvent::Focused(false),
        ] {
            let mut menu = MenuModel::new(model(), Modality::Keys);
            let mut card = SceneCard {
                shown: Some(resume_scene(1.0, 0.0)),
                ..SceneCard::default()
            };
            card.on_event(
                &WindowEvent::CursorMoved {
                    device_id,
                    position,
                },
                &mut menu,
            );
            card.on_event(&finger(1, TouchPhase::Started), &mut menu);
            card.on_event(&exit, &mut menu);
            card.invalidate(&mut menu);
            card.shown = Some(resume_scene(1.0, 0.0));

            assert_eq!(
                card.pointer.mouse().is_some(),
                matches!(exit, WindowEvent::Focused(false))
            );
            card.on_event(&click(ElementState::Released), &mut menu);
            card.on_event(&finger(2, TouchPhase::Started), &mut menu);
            card.on_event(&finger(1, TouchPhase::Ended), &mut menu);
            assert!(!card.effects.contains(&Effect::Resume));
            card.on_event(&finger(2, TouchPhase::Ended), &mut menu);
            assert!(card.effects.contains(&Effect::Resume));
        }
    }

    // The value controls a row paints: a slider with its number and unit, Off / On words, the choice words.
    #[test]
    fn row_controls() {
        let model = model();
        let Ctl::Slider { text, unit, frac } = model.ctl(VOLUME, Lang::En) else {
            panic!("volume is a slider");
        };
        assert_eq!((text.as_str(), unit.as_str(), frac), ("100", "%", 1.0));
        assert_eq!(
            model.ctl("mute_unfocused", Lang::En),
            Ctl::Choices {
                words: vec!["Off".into(), "On".into()],
                sel: Some(1)
            }
        );
        let Ctl::Choices { words, sel } = model.ctl("scale_filter", Lang::Ja) else {
            panic!("scale_filter is a choice");
        };
        assert_eq!(words.len(), 3);
        assert!(sel.is_some());
    }

    // Phones split the card into the side bars with 48 dp targets; 16:9 desktops dock the pillar and move the
    // picture left; 4:3 windows put the column over the playfield.
    #[test]
    fn shapes_and_scale() {
        let phone_safe = SafeArea {
            left: 112,
            ..SafeArea::default()
        };
        let phone = layout(phone_safe, (2400, 1080), 2.625, true, false);
        assert_eq!(phone.shape, Shape::Split);
        assert!(120.0 * phone.ppp >= 48.0 * 2.625 - 0.01);
        assert!(phone.font(24.0, 12.0) * phone.ppp >= 12.0 * 2.625 - 0.01);
        assert!(phone.frame[0] - 112.0 >= SPLIT_BAR * phone.ppp - 1.0);
        let small = layout(phone_safe, (1600, 720), 2.0, true, false);
        assert_eq!(small.shape, Shape::Split);
        assert!(120.0 * small.ppp >= 48.0 * 2.0 - 0.01);
        assert!(small.frame[0] - 112.0 >= SPLIT_BAR * small.ppp - 1.0);
        let portrait = layout(SafeArea::default(), (1080, 2400), 2.625, true, false);
        assert_eq!(portrait.shape, Shape::Column);
        assert!(120.0 * portrait.ppp >= 48.0 * 2.625 - 0.01);
        let hd = layout(SafeArea::default(), (1920, 1080), 1.0, false, false);
        assert_eq!(hd.shape, Shape::Pillar);
        assert!((hd.ppp - 1.0).abs() < 1e-4);
        assert_eq!(hd.picture.right, 480);
        assert_eq!(hd.frame, [0.0, 0.0, 1440.0, 1080.0]);
        let qhd = layout(SafeArea::default(), (2560, 1440), 1.0, false, false);
        assert_eq!(qhd.shape, Shape::Pillar);
        assert_eq!(qhd.picture.right, 640);
        for size in [(1280, 960), (800, 600), (640, 480)] {
            let l = layout(SafeArea::default(), size, 1.0, false, false);
            assert_eq!(l.shape, Shape::Column, "{size:?}");
            assert_eq!(l.picture, SafeArea::default());
        }
        assert!(
            (layout(SafeArea::default(), (1280, 960), 1.0, false, false).ppp - 1.0).abs() < 1e-4
        );
    }
}
