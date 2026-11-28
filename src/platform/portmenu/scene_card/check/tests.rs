//! Input, layout and GPU allocation checks for the in-game Scene menu.

use super::*;
use crate::menu_model::{Nav, Page, VOLUME};
use winit::event::{ElementState, MouseButton};

fn rig(touch: bool, quit: bool) -> Rig {
    let s = Settings::default();
    let shot = Shot {
        touch,
        quit,
        density: if touch { 2.75 } else { 1.0 },
        speed: Some((1, 1)),
        ..Shot::default()
    };
    Rig::new(&s, (2400, 1080), SafeArea::default(), &shot)
}

#[test]
fn every_card_item_is_reachable_by_keys_pad_mouse_and_touch() {
    for pad in [false, true] {
        let mut r = rig(true, true);
        let (down, activate) = if pad {
            (Nav::of_button(13), Nav::of_button(0))
        } else {
            use winit::keyboard::KeyCode;
            (
                Nav::of_key(KeyCode::ArrowDown, false),
                Nav::of_key(KeyCode::Enter, false),
            )
        };
        r.model.apply(Input::Nav(down.unwrap()));
        assert!(r.model.bar());
        for it in r.model.items() {
            assert_eq!(r.model.item(), it);
            if it.danger() {
                r.model.apply(Input::Nav(activate.unwrap()));
                assert_eq!(
                    r.model.ask(),
                    Some(if it == Item::Quit {
                        Ask::Quit
                    } else {
                        Ask::Retry
                    })
                );
                assert!(!r.model.yes());
                assert!(r.model.apply(Input::Nav(activate.unwrap())).is_empty());
                assert!(!r.asking());
            }
            r.model.apply(Input::Nav(down.unwrap()));
        }
    }
    for touch_input in [false, true] {
        for it in rig(touch_input, true).model.items() {
            let mut r = rig(touch_input, true);
            let scene = r.scene();
            let mut at = center(&scene, tag(it, ROW));
            if scene
                .hit_at(at.x as f32 / scene.scale, at.y as f32 / scene.scale)
                .unwrap()
                .tag
                != tag(it, ROW)
            {
                let row = scene.hits.iter().find(|h| h.tag == tag(it, ROW)).unwrap();
                at.x = f64::from((row.rect.x + 1.0) * scene.scale);
            }
            let effects = if touch_input {
                r.event(&touch(TouchPhase::Started, at), &scene);
                r.event(&touch(TouchPhase::Ended, at), &scene)
            } else {
                r.event(
                    &WindowEvent::CursorMoved {
                        device_id: DeviceId::dummy(),
                        position: at,
                    },
                    &scene,
                );
                assert_eq!(r.model.hovered(), Some(Hit::Item(it)));
                r.event(&mouse(ElementState::Pressed), &scene);
                r.event(&mouse(ElementState::Released), &scene)
            };
            assert_eq!(r.model.item(), it);
            match it {
                Item::Resume => assert!(effects.contains(&Effect::Resume)),
                Item::Settings => assert_eq!(r.model.page(), Page::Settings),
                Item::Screenshot => assert!(effects.contains(&Effect::Screenshot)),
                Item::TouchLayout => assert!(effects.contains(&Effect::EditLayout)),
                Item::Retry | Item::Quit => {
                    assert!(r.asking());
                    assert!(!r.model.yes());
                    assert!(
                        r.tap_answer(false)
                            .iter()
                            .all(|&e| e == Effect::HoverChanged)
                    );
                    assert!(!r.asking());
                }
                _ => {}
            }
        }
    }
}

fn mouse(state: ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    }
}

#[test]
fn one_tap_asks_for_a_frame_and_confirms_never_leak_to_the_card() {
    let r = rig(true, false);
    let s = r.scene();
    for it in [Item::Retry, Item::Quit] {
        assert!(s.hits.iter().all(|h| h.tag != tag(it, ROW)));
        assert!(!r.model.items().contains(&it));
    }

    let mut r = rig(true, true);
    r.model.take_frame();
    r.tap_item(Item::Settings);
    assert!(r.model.take_frame());
    assert!(!r.model.take_frame());
    assert!(r.model.back());
    for (it, effect) in [(Item::Retry, Effect::Retry), (Item::Quit, Effect::Quit)] {
        r.model.take_frame();
        let mut out = r.tap_item(it);
        assert!(r.model.take_frame());
        let confirm = r.scene();
        assert_eq!(
            confirm.hits.iter().map(|h| h.tag).collect::<Vec<_>>(),
            [KEEP, ACCEPT]
        );
        assert!(!r.model.yes());
        out.extend(r.tap_answer(true));
        assert_eq!(out, [effect]);
        assert!(r.model.take_frame());
        assert!(!r.asking());
    }
}

#[test]
fn touch_track_locks_to_the_first_axis_and_other_drags_do_not_activate() {
    let mut r = rig(true, true);
    let scene = r.scene();
    let at = center(&scene, tag(Item::Volume, TRACK_TAG));
    let moved = |dx: f64, dy: f64| PhysicalPosition::new(at.x + dx, at.y + dy);
    let before = r.model.store.value_text(VOLUME);
    r.event(&touch(TouchPhase::Started, at), &scene);
    r.event(&touch(TouchPhase::Moved, moved(0.0, 30.0)), &scene);
    r.event(&touch(TouchPhase::Ended, moved(-70.0, 30.0)), &scene);
    assert_eq!(r.model.store.value_text(VOLUME), before);
    r.event(&touch(TouchPhase::Started, at), &scene);
    assert!(
        r.event(&touch(TouchPhase::Moved, moved(-40.0, 0.0)), &scene)
            .contains(&Effect::SettingsChanged)
    );
    r.event(&touch(TouchPhase::Ended, moved(-40.0, 0.0)), &scene);
    assert_ne!(r.model.store.value_text(VOLUME), before);
    let at = center(&scene, tag(Item::Retry, ROW));
    for (phase, p) in [
        (TouchPhase::Started, at),
        (TouchPhase::Moved, PhysicalPosition::new(at.x, at.y - 25.0)),
        (TouchPhase::Ended, at),
    ] {
        r.event(&touch(phase, p), &scene);
    }
    assert!(!r.asking());
}

#[test]
fn card_confirm_card_makes_no_gpu_objects() {
    let Ok(mut gfx) = pollster::block_on(Gfx::headless()) else {
        assert!(
            std::env::var_os("TH08_REQUIRE_GPU").is_none(),
            "no GPU adapter"
        );
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let size = (1920, 1080);
    let tex = gfx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Scene card transition gate"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: gfx.surface_format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let before = gfx.scene_renderer().unwrap().made();
    let mut frames = 0;
    for lang in ["en", "ja", "ru"] {
        let mut cfg = Settings::default();
        cfg.set_from(crate::settings::Origin::Cli, "language", lang)
            .unwrap();
        for (window, touch, density) in [
            (size, false, 1.0),
            ((1280, 960), false, 2.0),
            ((1600, 720), true, 2.0),
        ] {
            let shot = Shot {
                quit: true,
                touch,
                density,
                pad: (!touch).then(|| "Pad 手柄 🎮".into()),
                ..Shot::default()
            };
            let mut r = Rig::new(&cfg, window, SafeArea::default(), &shot);
            for (ask, item, effect) in [
                (Ask::Retry, Item::Retry, Effect::Retry),
                (Ask::Quit, Item::Quit, Effect::Quit),
            ] {
                for confirm in [false, true, false] {
                    if confirm {
                        assert!(r.tap_item(item).iter().all(|&e| e == Effect::HoverChanged));
                        assert_eq!(r.model.ask(), Some(ask));
                    } else if r.asking() {
                        assert!(
                            r.tap_answer(false)
                                .iter()
                                .all(|&e| e == Effect::HoverChanged)
                        );
                    }
                    let scene = r.scene();
                    let mut enc = gfx
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                    gfx.draw_scene(&scene, &view, size, &mut enc);
                    gfx.queue.submit([enc.finish()]);
                    assert_eq!(gfx.scene_renderer().unwrap().dropped_glyphs(), 0);
                    frames += 1;
                }
                r.tap_item(item);
                assert!(r.tap_answer(true).contains(&effect));
            }
        }
    }
    let mut scroll_frames = 0;
    for lang in ["en", "ja", "ru"] {
        let mut r = settings_rig(lang);
        let scene = r.settings_frame(0.0);
        gesture(
            &mut r,
            &scene,
            center(&scene, settings::row_tag(0)),
            0.0,
            -54.0,
        );
        let mut offset = r.model.scroll();
        let mut moved = 0;
        for _ in 0..120 {
            let scene = r.settings_frame(0.016);
            assert!(!r.model.animating() || r.model.scroll() > offset);
            if r.model.scroll() != offset {
                moved += 1;
                offset = r.model.scroll();
            }
            let mut enc = gfx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            gfx.draw_scene(&scene, &view, size, &mut enc);
            gfx.queue.submit([enc.finish()]);
            assert_eq!(gfx.scene_renderer().unwrap().dropped_glyphs(), 0);
            if !r.model.animating() {
                break;
            }
        }
        assert!(moved >= 2);
        assert!(!r.model.animating());
        scroll_frames += moved;
    }
    eprintln!("Scene Settings GPU gate: {scroll_frames} changing scroll offsets");
    gfx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    assert_eq!(gfx.scene_renderer().unwrap().made(), before);
    eprintln!("Scene card GPU gate: {frames} frames, zero creations, zero dropped glyphs");
}

fn settings_rig(lang: &str) -> Rig {
    let mut s = Settings::default();
    s.scene_ui = true;
    s.set_from(crate::settings::Origin::Cli, "language", lang)
        .unwrap();
    let shot = Shot {
        touch: true,
        density: 2.75,
        settings: Some(1),
        ..Shot::default()
    };
    Rig::new(&s, (1920, 720), SafeArea::default(), &shot)
}

fn gesture(rig: &mut Rig, scene: &Scene, from: PhysicalPosition<f64>, dx: f64, dy: f64) {
    let now = web_time::Instant::now();
    let to = PhysicalPosition::new(from.x + dx, from.y + dy);
    for (i, (phase, at)) in [
        (TouchPhase::Started, from),
        (TouchPhase::Moved, to),
        (TouchPhase::Ended, to),
    ]
    .into_iter()
    .enumerate()
    {
        rig.pointer.event_at(
            &touch(phase, at),
            Some(scene),
            &mut rig.model,
            now + std::time::Duration::from_millis(16 * i as u64),
        );
    }
}

#[test]
fn settings_scroll_redraws_without_more_input_and_track_drag_changes_only_the_value() {
    let mut r = settings_rig("en");
    assert_eq!(r.model.keys()[0], VOLUME);
    let before = r.model.live_values();
    let first = r.settings_frame(0.0);
    let track = settings::row_tag(0) | TRACK_TAG;
    let at = center(&first, track);
    let moved = PhysicalPosition::new(at.x, at.y - f64::from(first.scale * 46.0));
    let now = web_time::Instant::now();
    r.model.take_frame();
    r.pointer.event_at(
        &touch(TouchPhase::Started, at),
        Some(&first),
        &mut r.model,
        now,
    );
    r.model.take_frame();
    r.pointer.event_at(
        &touch(TouchPhase::Moved, moved),
        Some(&first),
        &mut r.model,
        now + std::time::Duration::from_millis(16),
    );
    assert!(r.model.take_frame());
    assert!(r.model.scroll() > 40.0);
    assert!(!r.model.animating());
    let during = r.settings_frame(0.0);
    assert_ne!(first.cmds, during.cmds);
    let offset = r.model.scroll();
    r.pointer.event_at(
        &touch(TouchPhase::Ended, moved),
        Some(&during),
        &mut r.model,
        now + std::time::Duration::from_millis(32),
    );
    assert!(r.model.take_frame());
    let coast = r.settings_frame(0.016);
    assert!(r.model.scroll() > offset);
    assert_ne!(during.cmds, coast.cmds);
    assert_eq!(r.model.live_values(), before);

    r.model.apply(Input::ScrollTo(0.0));
    let scene = r.settings_frame(0.0);
    r.model.take_frame();
    gesture(&mut r, &scene, center(&scene, track), -48.0, 0.0);
    assert!(r.model.take_frame());
    assert_eq!(r.model.scroll(), 0.0);
    assert!(!r.model.animating());
    assert_ne!(r.model.live_values(), before);
    assert_ne!(r.settings_frame(0.0).cmds, scene.cmds);
    assert!(!r.model.take_frame());
}

#[test]
fn settings_wheel_tabs_and_keys_reveal_rows_inside_the_viewport() {
    let mut r = settings_rig("ru");
    let scene = r.settings_frame(0.0);
    let list = scene
        .hits
        .iter()
        .find(|h| h.tag == settings::LIST)
        .unwrap()
        .rect;
    r.event(
        &WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: center(&scene, settings::LIST),
        },
        &scene,
    );
    r.event(
        &WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta: winit::event::MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                0.0,
                -55.0 * f64::from(scene.scale),
            )),
            phase: TouchPhase::Moved,
        },
        &scene,
    );
    assert!(r.model.scroll() > 0.0);
    let page = r.settings_frame(0.0);
    assert!(
        page.cmds
            .iter()
            .any(|c| matches!(c, Cmd::PushClip(r) if r.y == list.y && r.h == list.h))
    );
    assert!(
        page.hits
            .iter()
            .filter(|h| settings::row_index(h.tag).is_some())
            .all(|h| inside(h.rect, list))
    );
    let count = r.model.keys().len();
    for _ in 0..=count {
        r.model.apply(Input::Nav(Nav::Down));
    }
    let page = r.settings_frame(0.0);
    assert_eq!(r.model.cursor(), crate::menu_model::Cursor::Row(count));
    assert!(page.hits.iter().any(|h| h.tag == settings::row_tag(count)));
    r.model.apply(Input::Nav(Nav::NextTab));
    assert_eq!(r.model.tab(), 2);
    assert_eq!(r.model.scroll(), 0.0);
    assert!(r.model.take_frame());
    let page = r.settings_frame(0.0);
    assert!(page.hits.iter().any(|h| h.tag == settings::row_tag(0)));
}

#[test]
fn settings_scroll_stops_at_bounds_or_when_interrupted() {
    for interrupt in ["press", "tab", "back", "blur", "bounds"] {
        let mut r = settings_rig("ja");
        let scene = r.settings_frame(0.0);
        gesture(
            &mut r,
            &scene,
            center(&scene, settings::row_tag(0)),
            0.0,
            -54.0,
        );
        assert!(r.model.animating());
        match interrupt {
            "press" => {
                r.event(
                    &touch(TouchPhase::Started, center(&scene, settings::LIST)),
                    &scene,
                );
            }
            "tab" => {
                r.model.apply(Input::Nav(Nav::NextTab));
            }
            "back" => {
                assert!(r.model.back());
            }
            "blur" => {
                r.event(&WindowEvent::Focused(false), &scene);
            }
            "bounds" => {
                for _ in 0..240 {
                    r.settings_frame(0.016);
                    if !r.model.animating() {
                        break;
                    }
                }
            }
            _ => unreachable!(),
        }
        let offset = r.model.scroll();
        r.model.take_frame();
        assert!(!r.model.animating(), "{interrupt}");
        r.model.apply(Input::Frame { dt: 0.016 });
        assert_eq!(r.model.scroll(), offset);
        assert!(!r.model.take_frame());
    }
}

#[test]
fn settings_page_reset_and_pointer_tabs_update_without_another_event() {
    use crate::settings::Group;
    let mut r = settings_rig("en");
    assert_eq!(
        r.model.tabs(),
        [
            Group::Touch,
            Group::Sound,
            Group::Display,
            Group::Language,
            Group::Accessibility
        ]
    );
    let all: Vec<_> = r
        .model
        .tabs()
        .into_iter()
        .flat_map(|g| r.model.store.live_rows(g))
        .collect();
    assert!(
        r.model
            .store
            .live_keys()
            .iter()
            .all(|k| all.iter().filter(|x| *x == k).count() == 1)
    );
    let before = r.model.store.value_text(VOLUME);
    r.settings_frame(0.0);
    r.model.take_frame();
    let less = settings::row_tag(0) | LESS;
    assert!(r.tap(less).contains(&Effect::SettingsChanged));
    assert!(r.model.take_frame());
    assert_ne!(r.model.store.value_text(VOLUME), before);

    for _ in 0..r.model.keys().len() {
        if !r.scene().hits.iter().any(|h| h.tag == settings::PAGE_DOWN) {
            break;
        }
        r.tap(settings::PAGE_DOWN);
        r.settings_frame(0.0);
    }
    let reset = settings::row_tag(r.model.keys().len());
    r.tap(reset);
    assert!(r.model.armed());
    assert!(r.tap(reset).contains(&Effect::SettingsChanged));
    assert_eq!(r.model.store.value_text(VOLUME), before);
    assert!(!r.model.armed());

    let tab = r
        .scene()
        .hits
        .iter()
        .find(|h| settings::tab_index(h.tag) == Some(crate::menu_model::Target::Tab(2)))
        .unwrap()
        .tag;
    r.model.take_frame();
    r.tap(tab);
    assert!(r.model.take_frame());
    assert_eq!(r.model.tab(), 2);
    assert_eq!(r.model.scroll(), 0.0);
    assert!(r.model.keys().contains(&"color_filter"));
    assert!(!r.model.keys().contains(&"screenshot_size"));
    r.model.take_frame();
    r.tap(settings::BACK);
    assert_eq!(r.model.page(), Page::Card);
    assert!(r.model.take_frame());
}
