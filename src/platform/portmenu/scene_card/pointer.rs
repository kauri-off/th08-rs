//! Pointer gestures and hit dispatch for the in-game Scene menu.

use super::{ACCEPT, CARD_LIST, KEEP, LESS, MORE, PICK, ROW, TRACK_TAG, settings, target};
use crate::menu_model::{Effect, Hit, Input, MenuModel, Modality, Page, Target};
use crate::settings_store::CtlOut;
use th08_ui::scene::{Hit as Region, Scene};
use web_time::Instant;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};

#[derive(Default)]
pub(in crate::platform::portmenu) struct Pointer {
    mouse: Option<PhysicalPosition<f64>>,
    finger: Option<u64>,
    grab: Option<Grab>,
}

struct Grab {
    hit: Region,
    from: [f32; 2],
    last_y: f32,
    last_at: Instant,
    list: bool,
    motion: Motion,
}

#[derive(Clone, Copy)]
enum Motion {
    Still,
    Track,
    Scroll,
    Cancelled,
}

#[derive(Clone, Copy)]
enum Event {
    Down([f32; 2]),
    Move([f32; 2]),
    Up([f32; 2]),
    Leave,
}

impl Event {
    fn point(self) -> Option<[f32; 2]> {
        match self {
            Self::Down(p) | Self::Move(p) | Self::Up(p) => Some(p),
            Self::Leave => None,
        }
    }
}

impl Pointer {
    #[cfg(all(target_os = "android", debug_assertions))]
    pub(in crate::platform::portmenu) fn scrolling(&self) -> bool {
        self.grab
            .as_ref()
            .is_some_and(|g| matches!(g.motion, Motion::Scroll))
    }

    pub(in crate::platform::portmenu) fn mouse(&self) -> Option<PhysicalPosition<f64>> {
        self.mouse
    }

    pub(in crate::platform::portmenu) fn pressed(&self) -> Option<u32> {
        self.grab
            .as_ref()
            .filter(|g| matches!(g.motion, Motion::Still | Motion::Track) && !is_list(g.hit.tag))
            .map(|g| g.hit.tag)
    }

    pub(in crate::platform::portmenu) fn refresh_hover(
        &self,
        scene: &Scene,
        model: &mut MenuModel,
    ) {
        if model.modality() != Modality::Pointer {
            return;
        }
        if let Some(hit) = self
            .mouse
            .and_then(|p| scene.hit_at(p.x as f32 / scene.scale, p.y as f32 / scene.scale))
            .and_then(|h| target(h.tag, model))
        {
            model.apply(Input::Over(hit));
        }
        model.apply(Input::HoverEnd);
    }

    pub(in crate::platform::portmenu) fn cancel(&mut self) {
        self.finger = None;
        self.grab = None;
    }

    pub(in crate::platform::portmenu) fn event(
        &mut self,
        event: &WindowEvent,
        scene: Option<&Scene>,
        model: &mut MenuModel,
    ) -> Vec<Effect> {
        self.event_at(event, scene, model, Instant::now())
    }

    pub(super) fn event_at(
        &mut self,
        event: &WindowEvent,
        scene: Option<&Scene>,
        model: &mut MenuModel,
        now: Instant,
    ) -> Vec<Effect> {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = Some(*position);
            }
            WindowEvent::CursorLeft { .. } => self.mouse = None,
            WindowEvent::Focused(false) => {
                self.cancel();
                model.cancel_drag();
                return if scene.is_some() {
                    model.apply(Input::HoverEnd)
                } else {
                    Vec::new()
                };
            }
            _ => {}
        }
        let Some(scene) = scene else {
            return Vec::new();
        };
        let (ev, touch) = match event {
            WindowEvent::Touch(t) => {
                let at = [t.location.x as f32, t.location.y as f32];
                let ev = match t.phase {
                    TouchPhase::Started if self.finger.is_none() => {
                        self.finger = Some(t.id);
                        Event::Down(at)
                    }
                    TouchPhase::Moved if self.finger == Some(t.id) => Event::Move(at),
                    TouchPhase::Ended if self.finger == Some(t.id) => {
                        self.finger = None;
                        Event::Up(at)
                    }
                    TouchPhase::Cancelled if self.finger == Some(t.id) => {
                        self.finger = None;
                        Event::Leave
                    }
                    _ => return Vec::new(),
                };
                (ev, true)
            }
            _ if self.finger.is_some() => return Vec::new(),
            WindowEvent::CursorMoved { .. } => (
                Event::Move(self.mouse.expect("cursor moved").cast::<f32>().into()),
                model.context().overlay,
            ),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let Some(at) = self.mouse else {
                    return Vec::new();
                };
                let at = at.cast::<f32>().into();
                (
                    match state {
                        ElementState::Pressed => Event::Down(at),
                        ElementState::Released => Event::Up(at),
                    },
                    model.context().overlay,
                )
            }
            WindowEvent::CursorLeft { .. } => (Event::Leave, model.context().overlay),
            WindowEvent::MouseWheel { delta, .. }
                if self.mouse.is_some_and(|p| {
                    in_list(
                        scene,
                        [(p.x as f32) / scene.scale, (p.y as f32) / scene.scale],
                    )
                }) =>
            {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 70.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / scene.scale,
                };
                model.apply(Input::Pointer { touch: false });
                model.cancel_drag();
                model.apply(Input::Disarm);
                let mut effects = model.apply(Input::Wheel { dy });
                effects.extend(model.apply(Input::Settle));
                return effects;
            }
            _ => return Vec::new(),
        };
        self.apply(ev, touch, scene, model, now)
    }

    fn apply(
        &mut self,
        ev: Event,
        touch: bool,
        scene: &Scene,
        model: &mut MenuModel,
        now: Instant,
    ) -> Vec<Effect> {
        let mut effects = model.apply(Input::Pointer { touch });
        let at = ev.point().map(|[x, y]| [x / scene.scale, y / scene.scale]);
        let hit = at.and_then(|[x, y]| scene.hit_at(x, y));
        if let Some(t) = hit.and_then(|h| target(h.tag, model)) {
            effects.extend(model.apply(Input::Over(t)));
        }
        effects.extend(model.apply(Input::HoverEnd));
        match ev {
            Event::Down(_) => {
                if model.page() == Page::Settings {
                    model.cancel_drag();
                    if hit.and_then(|h| settings::row_index(h.tag)) != Some(model.keys().len()) {
                        effects.extend(model.apply(Input::Disarm));
                    }
                }
                self.grab = hit.zip(at).map(|(hit, from)| {
                    let list = in_list(scene, from);
                    if list && model.page() == Page::Card {
                        model.apply(Input::Press);
                    }
                    Grab {
                        hit,
                        from,
                        last_y: from[1],
                        last_at: now,
                        list,
                        motion: Motion::Still,
                    }
                });
            }
            Event::Move(_) | Event::Up(_) => {
                if let Some(g) = &mut self.grab
                    && let Some([x, y]) = at
                {
                    let dx = (x - g.from[0]).abs();
                    let dy = (y - g.from[1]).abs();
                    if matches!(g.motion, Motion::Still) && dx.max(dy) > 8.0 {
                        effects.extend(model.apply(Input::Disarm));
                        g.motion = if g.hit.tag & 255 == TRACK_TAG && (dx >= dy || !touch) {
                            Motion::Track
                        } else if g.list && touch && dy > dx {
                            Motion::Scroll
                        } else {
                            Motion::Cancelled
                        };
                    }
                    let was_up = matches!(ev, Event::Up(_));
                    let fire = match g.motion {
                        Motion::Track => true,
                        Motion::Still => was_up && hit.is_some_and(|h| h.tag == g.hit.tag),
                        Motion::Scroll | Motion::Cancelled => false,
                    };
                    if matches!(g.motion, Motion::Scroll) {
                        let dy = y - g.last_y;
                        let elapsed = now.saturating_duration_since(g.last_at).as_secs_f32();
                        if dy != 0.0 {
                            let dt = elapsed.clamp(1.0 / 240.0, 0.1);
                            effects.extend(model.apply(Input::Drag { dy, dt }));
                            effects.extend(model.apply(Input::Settle));
                            g.last_y = y;
                            g.last_at = now;
                        }
                        if was_up {
                            let coast = elapsed <= 0.1 || dy != 0.0;
                            if coast || model.page() == Page::Card {
                                effects.extend(model.apply(Input::Release { coast }));
                                effects.extend(model.apply(Input::Settle));
                            } else {
                                model.cancel_drag();
                            }
                        }
                    }
                    if fire && let Some(input) = activation(g.hit, model, x, scene) {
                        effects.extend(model.apply(input));
                    }
                }
                if matches!(ev, Event::Up(_)) {
                    self.grab = None;
                }
            }
            Event::Leave => {
                if self.grab.take().is_some() {
                    model.cancel_drag();
                }
            }
        }
        effects
    }
}

fn is_list(tag: u32) -> bool {
    matches!(tag, CARD_LIST | settings::LIST)
}

pub(in crate::platform::portmenu) fn list_region(scene: &Scene) -> Option<Region> {
    scene.hits.iter().copied().find(|hit| is_list(hit.tag))
}

fn in_list(scene: &Scene, at: [f32; 2]) -> bool {
    list_region(scene).is_some_and(|hit| hit.contains(at[0], at[1]))
}

fn activation(hit: Region, m: &MenuModel, x: f32, scene: &Scene) -> Option<Input> {
    let code = hit.tag;
    match code {
        settings::BACK => return Some(Input::Tap(Target::Back)),
        settings::PAGE_UP | settings::PAGE_DOWN => {
            let height = scene.hits.iter().find(|h| h.tag == settings::LIST)?.rect.h;
            let dy = if code == settings::PAGE_UP {
                height
            } else {
                -height
            };
            return Some(Input::Wheel { dy });
        }
        _ => {}
    }
    if let Some(tab) = settings::tab_index(code) {
        return Some(Input::Tap(tab));
    }
    let target = match target(code, m)? {
        Hit::Item(i) => Target::Item(i),
        Hit::Yes(yes) => Target::Answer(yes),
        Hit::Row(r) => Target::Row(r),
    };
    if matches!(code, KEEP | ACCEPT) {
        return Some(Input::Tap(target));
    }
    let control = match code & 255 {
        ROW => return Some(Input::Tap(target)),
        LESS => CtlOut::Step(-1),
        MORE => CtlOut::Step(1),
        TRACK_TAG => CtlOut::Frac(((x - hit.rect.x) / hit.rect.w).clamp(0.0, 1.0)),
        pick => CtlOut::Pick((pick - PICK) as usize),
    };
    Some(Input::Control(target, control))
}
