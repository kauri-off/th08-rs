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
    settings_fixture(lang, (1920, 720), true)
}

fn settings_fixture(lang: &str, size: (u32, u32), overlay: bool) -> Rig {
    settings_fixture_with_margin(lang, size, overlay, "0", SafeArea::default(), 2.75)
}

#[expect(clippy::cast_sign_loss, reason = "margin and density are positive")]
fn settings_fixture_with_margin(
    lang: &str,
    size: (u32, u32),
    overlay: bool,
    margin: &str,
    insets: SafeArea,
    density: f32,
) -> Rig {
    let mut s = Settings::default();
    s.set_from(crate::settings::Origin::Cli, "language", lang)
        .unwrap();
    s.set_from(crate::settings::Origin::Cli, "screen_margin", margin)
        .unwrap();
    let shot = Shot {
        touch: overlay,
        density,
        settings: Some(usize::from(overlay)),
        ..Shot::default()
    };
    let px = (f64::from(s.screen_margin) * f64::from(shot.density)).round() as u32;
    let safe = SafeArea {
        left: insets.left + px,
        top: insets.top + px,
        right: insets.right + px,
        bottom: insets.bottom + px,
    };
    let mut r = Rig::new(&s, size, safe, &shot);
    r.lay = window_layout(r.safe, size, shot.density, true, s.blit.integer);
    r.model.set_context(r.state().context(&r.lay));
    r.model.apply(Input::Pointer { touch: true });
    r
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

#[test]
fn settings_picture_pointer_edit_redraws_after_the_app_applies_the_blit() {
    use crate::platform::portmenu::SceneCard;
    use crate::settings::{Group, Origin};

    let mut config = Settings::default();
    let mut r = Rig::new(&config, (1920, 1080), SafeArea::default(), &Shot::default());
    let picture = r
        .model
        .tabs()
        .iter()
        .position(|&g| g == Group::Display)
        .unwrap();
    r.model.open_settings(picture);
    let scene = r.settings_frame(0.0);
    let row = r
        .model
        .keys()
        .iter()
        .position(|k| *k == "brightness")
        .unwrap();
    let at = center(&scene, settings::row_tag(row) | LESS);
    let mut card = SceneCard {
        shown: Some(scene),
        shown_blit: Some(config.blit),
        ..SceneCard::default()
    };
    card.on_event(
        &WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: at,
        },
        &mut r.model,
    );
    card.on_event(&mouse(ElementState::Pressed), &mut r.model);
    r.model.take_frame();
    card.on_event(&mouse(ElementState::Released), &mut r.model);
    assert!(card.effects.contains(&Effect::SettingsChanged));
    assert!(r.model.take_frame());
    assert!(!r.model.take_frame());
    assert!(!card.blit_needs_frame(config.blit));

    for (key, value) in r.model.live_values() {
        config.set_from(Origin::Launcher, key, &value).unwrap();
    }
    assert!(card.blit_needs_frame(config.blit));
    assert!(!r.model.take_frame());
    card.shown_blit = Some(config.blit);
    assert!(!card.blit_needs_frame(config.blit));
}

#[test]
fn settings_resize_reveals_key_focus_and_preserves_touch_scroll() {
    use crate::menu_model::{Cursor, Target};
    use crate::platform::portmenu::SceneCard;

    for (size, modality, margin) in [
        ((1920, 720), Modality::Keys, "0"),
        ((1920, 720), Modality::Touch, "0"),
        ((720, 480), Modality::Keys, "0"),
        ((720, 480), Modality::Touch, "0"),
        ((720, 480), Modality::Keys, "16"),
        ((720, 480), Modality::Touch, "16"),
    ] {
        let mut r = settings_fixture_with_margin(
            "en",
            (1920, 1920),
            true,
            margin,
            SafeArea::default(),
            2.75,
        );
        let row = r.model.keys().len();
        let tag = settings::row_tag(row);
        r.model.apply(Input::Tap(Target::Row(row)));
        r.model.apply(Input::Disarm);
        if modality == Modality::Keys {
            r.model.apply(Input::Nav(Nav::Down));
        }
        let large = r.settings_frame(0.0);
        assert_eq!(r.model.cursor(), Cursor::Row(row));
        assert_eq!(r.model.modality(), modality);
        assert_eq!(r.model.scroll(), 0.0);
        assert!(large.hits.iter().any(|h| h.tag == tag));

        let mut card = SceneCard {
            shown: Some(large),
            ..SceneCard::default()
        };
        r.size = size;
        r.lay = window_layout(r.safe, r.size, 2.75, true, false);
        assert!(card.on_event(
            &WindowEvent::Resized(winit::dpi::PhysicalSize::from(r.size)),
            &mut r.model,
        ));
        assert!(!r.model.moved());
        let shrunk = r.settings_frame(0.0);
        check_settings_hits(
            &r,
            &shrunk,
            &format!("{size:?}, {modality:?}, margin={margin}"),
        );
        assert_eq!(r.model.cursor(), Cursor::Row(row));
        if modality == Modality::Keys {
            assert!(r.model.scroll() > 0.0);
            assert!(shrunk.hits.iter().any(|h| h.tag == tag));
            assert!(!r.model.armed());
            r.model.apply(Input::Nav(Nav::Activate));
            assert!(r.model.armed());
        } else {
            assert_eq!(r.model.scroll(), 0.0);
            assert!(shrunk.hits.iter().all(|h| h.tag != tag));
        }
    }
}

#[test]
fn settings_touch_tabs_and_rows_are_reachable_with_or_without_the_overlay() {
    for size in [(720, 1920), (1920, 720)] {
        check_touch_settings(size, SafeArea::default());
    }
}

#[test]
fn settings_compact_landscape_keeps_tabs_and_rows_on_screen() {
    check_touch_settings((720, 480), SafeArea::default());
    check_touch_settings(
        (736, 500),
        SafeArea {
            left: 17,
            top: 9,
            right: 7,
            bottom: 15,
        },
    );
}

#[test]
fn settings_public_margin_reserves_space_for_rows() {
    use crate::menu_model::Target;
    use crate::settings::Group;

    let size = (720, 480);
    for (insets, safe) in [
        (SafeArea::default(), [44.0, 44.0, 632.0, 392.0]),
        (
            SafeArea {
                left: 34,
                top: 9,
                right: 7,
                bottom: 18,
            },
            [78.0, 53.0, 591.0, 365.0],
        ),
        (
            SafeArea {
                left: 7,
                top: 18,
                right: 34,
                bottom: 9,
            },
            [51.0, 62.0, 591.0, 365.0],
        ),
    ] {
        for lang in ["en", "ru", "ja"] {
            for overlay in [true, false] {
                let mut r = settings_fixture_with_margin(lang, size, overlay, "16", insets, 2.75);
                assert_eq!(r.safe.rect(size.0, size.1), safe);
                let groups = r.model.tabs();
                let count = groups.len();
                let initial = r.model.tab();
                let case = format!("{size:?}, margin=16, {insets:?}, {lang}, overlay={overlay}");
                for next in [true, false] {
                    for _ in &groups {
                        let scene = r.settings_frame(0.0);
                        check_settings_hits(&r, &scene, &case);
                        let tab = r.model.tab();
                        let prev = (tab + count - 1) % count;
                        let following = (tab + 1) % count;
                        let buttons: Vec<_> = scene
                            .hits
                            .iter()
                            .filter_map(|hit| settings::tab_index(hit.tag).map(|tab| (tab, hit)))
                            .collect();
                        assert_eq!(buttons.len(), 2, "{case}, tab {tab}");
                        assert_eq!(buttons[0].0, Target::Tab(prev), "{case}");
                        assert_eq!(buttons[1].0, Target::Tab(following), "{case}");
                        let left = buttons[0].1.rect;
                        let right = buttons[1].1.rect;
                        assert!(
                            left.x < right.x && (left.y - right.y).abs() < 0.01,
                            "{case}"
                        );
                        let lang = r.model.store.lang();
                        let label = match groups[tab] {
                            Group::Display => crate::i18n::ui(lang, "settings_picture"),
                            Group::Accessibility => crate::i18n::ui(lang, "settings_advanced"),
                            group => crate::i18n::group_title(lang, group),
                        };
                        assert!(
                            scene.cmds.iter().any(|cmd| matches!(cmd, Cmd::Text(text)
                            if text.text == label && text.x >= left.x + left.w - 0.01
                                && text.x < right.x && text.baseline < left.y + left.h)),
                            "{case}, {label}"
                        );
                        let (i, dest) = if next { (1, following) } else { (0, prev) };
                        r.tap(buttons[i].1.tag);
                        assert_eq!(r.model.tab(), dest, "{case}");
                        if next {
                            check_touch_and_key_rows(&mut r, &format!("{case}, tab {dest}"));
                        }
                    }
                    assert_eq!(r.model.tab(), initial, "{case}");
                }
                r.tap(settings::BACK);
                assert_eq!(r.model.page(), Page::Card, "{case}");
            }
        }
    }
}

#[test]
fn settings_stepped_tabs_use_available_width_with_asymmetric_insets() {
    let size = (720, 480);
    for (density, left, right) in [
        (2.75, 63, 112),
        (2.75, 62, 113),
        (2.75, 112, 63),
        (3.0, 79, 112),
        (3.0, 112, 79),
    ] {
        let insets = SafeArea {
            left,
            right,
            ..SafeArea::default()
        };
        for lang in ["en", "ru", "ja"] {
            let mut r = settings_fixture_with_margin(lang, size, true, "16", insets, density);
            let scene = r.settings_frame(0.0);
            let case = format!("{size:?} @{density}, {insets:?}, {lang}");
            check_settings_hits(&r, &scene, &case);
            let mut tabs = scene
                .hits
                .iter()
                .filter(|hit| settings::tab_index(hit.tag).is_some());
            let prev = tabs
                .next()
                .unwrap_or_else(|| panic!("{case}, missing Prev"));
            let next = tabs
                .next()
                .unwrap_or_else(|| panic!("{case}, missing Next"));
            assert!(tabs.next().is_none(), "{case}");
            assert!(!overlap(prev.rect, next.rect), "{case}");
            let before = r.model.tab();
            r.tap(next.tag);
            assert_eq!(r.model.tab(), (before + 1) % r.model.tabs().len(), "{case}");
        }
    }
}

#[test]
fn settings_extreme_insets_keep_hits_safe() {
    for size in [(720, 340), (720, 200), (300, 480), (80, 80)] {
        let mut r = settings_fixture_with_margin("en", size, true, "16", SafeArea::default(), 2.75);
        let scene = r.settings_frame(0.0);
        let [x, y, w, h] = r.safe.rect(size.0, size.1).map(|v| v / scene.scale);
        let safe = Rect::new(x, y, w, h);
        let tap = 48.0 * r.lay.density / scene.scale;
        for (i, hit) in scene.hits.iter().enumerate() {
            assert!(inside(hit.rect, safe), "{size:?}, {hit:?}, {safe:?}");
            if hit.tag == settings::LIST {
                continue;
            }
            assert!(
                scene.hits[..i]
                    .iter()
                    .all(|other| other.tag == settings::LIST || !overlap(hit.rect, other.rect)),
                "{size:?}, {hit:?}"
            );
            if settings::row_index(hit.tag).is_some() {
                assert!(h >= 2.0 * tap, "{size:?}, {hit:?}");
                assert_eq!(hit.tag & 0xff, 0, "{size:?}, {hit:?}");
            }
        }
        assert_eq!(
            scene.hits.iter().any(|hit| hit.tag == settings::BACK),
            w >= tap && h >= tap,
            "{size:?}"
        );
    }
}

#[test]
fn settings_compact_portrait_keeps_full_size_stepper_targets() {
    check_touch_settings((432, 1200), SafeArea::default());
    check_touch_settings(
        (446, 1160),
        SafeArea {
            left: 12,
            top: 24,
            right: 8,
            bottom: 10,
        },
    );
}

fn check_touch_settings(size: (u32, u32), safe: SafeArea) {
    for lang in ["en", "ru", "ja"] {
        for overlay in [true, false] {
            let mut r = settings_fixture(lang, size, overlay);
            r.safe = safe;
            r.lay = window_layout(safe, size, 2.75, true, false);
            let tabs = r.model.tabs();
            assert_eq!(tabs.contains(&crate::settings::Group::Touch), overlay);
            for (tab, group) in tabs.into_iter().enumerate() {
                let case = format!("{size:?}, {safe:?}, {lang}, overlay={overlay}, {group:?}");
                let tag = check_touch_tabs(&mut r, tab, &case);
                r.tap(tag);
                assert_eq!(r.model.tab(), tab, "{case}");
                check_touch_and_key_rows(&mut r, &case);
            }
        }
    }
}

fn check_settings_hits(r: &Rig, scene: &Scene, case: &str) {
    let [x, y, w, h] = r.safe.rect(r.size.0, r.size.1).map(|v| v / scene.scale);
    let safe = Rect::new(x, y, w, h);
    let list = settings_viewport(scene);
    let dp = scene.scale / r.lay.density;
    assert!(
        inside(list, safe),
        "{case}, viewport {list:?} outside {safe:?}"
    );
    assert!(
        list.h * dp >= 47.99,
        "{case}, viewport is only {:.2} dp tall",
        list.h * dp
    );
    for (i, hit) in scene.hits.iter().enumerate() {
        let rect = hit.rect;
        assert!(inside(rect, safe), "{case}, {hit:?} outside {safe:?}");
        match hit.tag {
            settings::LIST => continue,
            settings::PAGE_UP | settings::PAGE_DOWN => {
                assert!(inside(rect, list), "{case}, {hit:?}");
            }
            code => {
                assert!(rect.h * dp >= 47.99, "{case}, {hit:?}");
                match settings::row_index(code) {
                    Some(_) => assert!(inside(rect, list), "{case}, {hit:?}"),
                    None => assert!(!overlap(rect, list), "{case}, {hit:?}"),
                }
                if code & 0xff != 0 && code & 0xff != TRACK_TAG
                    || settings::tab_index(code).is_some()
                    || code == settings::BACK
                {
                    assert!(
                        rect.w * dp >= 47.99,
                        "{case}, {hit:?} is only {:.2} dp wide",
                        rect.w * dp
                    );
                }
            }
        }
        for other in &scene.hits[..i] {
            if other.tag == settings::LIST
                || settings::row_index(hit.tag).is_some() && other.tag == hit.tag & !0xff
            {
                continue;
            }
            assert!(
                !overlap(rect, other.rect),
                "{case}, {hit:?} overlaps {other:?}"
            );
        }
    }
}

fn check_touch_tabs(r: &mut Rig, tab: usize, case: &str) -> u32 {
    let scene = r.settings_frame(0.0);
    check_settings_hits(r, &scene, case);
    let regions: Vec<_> = scene
        .hits
        .iter()
        .filter(|h| settings::tab_index(h.tag).is_some())
        .collect();
    let dp = scene.scale / r.lay.density;
    assert_eq!(regions.len(), r.model.tabs().len(), "{case}");
    for region in &regions {
        let rect = region.rect;
        let labels: Vec<_> = scene
            .cmds
            .iter()
            .filter_map(|cmd| match cmd {
                Cmd::Text(t)
                    if t.x == rect.x + 5.0
                        && t.baseline > rect.y
                        && t.baseline < rect.y + rect.h =>
                {
                    Some(t)
                }
                _ => None,
            })
            .collect();
        assert!(!labels.is_empty(), "{case}, {rect:?}");
        assert!(
            labels.iter().all(|t| t.size * dp >= 12.99),
            "{case}, {labels:?}"
        );
    }
    assert_eq!(
        settings::tab_index(regions[tab].tag),
        Some(crate::menu_model::Target::Tab(tab))
    );
    regions[tab].tag
}

fn settings_viewport(scene: &Scene) -> Rect {
    scene
        .hits
        .iter()
        .find(|h| h.tag == settings::LIST)
        .unwrap()
        .rect
}

fn check_touch_and_key_rows(r: &mut Rig, case: &str) {
    use crate::menu_model::Cursor;

    let last = r.model.keys().len();
    for row in 0..=last {
        let top = r.settings_layout().geometry.tops[row];
        r.model.apply(Input::ScrollTo(top));
        let scene = r.settings_frame(0.0);
        let tag = settings::row_tag(row);
        let region = scene
            .hits
            .iter()
            .find(|h| h.tag == tag)
            .unwrap_or_else(|| panic!("{case}, row {row}"));
        check_settings_hits(r, &scene, case);
        check_setting_control(r, &scene, row, case);
        let at = PhysicalPosition::new(
            f64::from((region.rect.x + 1.0) * scene.scale),
            f64::from((region.rect.y + region.rect.h * 0.5) * scene.scale),
        );
        r.event(&touch(TouchPhase::Started, at), &scene);
        r.event(&touch(TouchPhase::Ended, at), &scene);
        assert_eq!(r.model.cursor(), Cursor::Row(row), "{case}");
    }
    assert!(r.model.armed());
    r.model.apply(Input::Nav(Nav::Up));
    for _ in 0..last {
        r.model.apply(Input::Nav(Nav::Up));
    }
    for row in 0..=last {
        let scene = r.settings_frame(0.0);
        assert_eq!(r.model.cursor(), Cursor::Row(row), "{case}");
        assert!(
            scene.hits.iter().any(|h| h.tag == settings::row_tag(row)),
            "{case}, row {row}"
        );
        check_settings_hits(r, &scene, case);
        check_setting_control(r, &scene, row, case);
        r.model.apply(Input::Nav(Nav::Down));
    }
}

fn check_setting_control(r: &Rig, scene: &Scene, row: usize, case: &str) {
    let keys = r.model.keys();
    let Some(key) = keys.get(row) else { return };
    let base = settings::row_tag(row);
    let codes: Vec<_> = scene
        .hits
        .iter()
        .filter_map(|h| (h.tag & !0xff == base && h.tag != base).then_some(h.tag & 0xff))
        .collect();
    let ctl = r.model.store.ctl(key, r.model.store.lang());
    match ctl {
        Ctl::Slider { .. } => assert_eq!(codes, [TRACK_TAG, LESS, MORE], "{case}, {key}"),
        Ctl::Choices { words, .. } => assert!(
            codes == [LESS, MORE] || codes.iter().copied().eq(PICK..PICK + words.len() as u32),
            "{case}, {key}, {codes:?}"
        ),
        _ => assert!(codes.is_empty(), "{case}, {key}, {codes:?}"),
    }
}

#[test]
fn settings_cut_row_has_no_ink_or_targets_but_still_scrolls() {
    let mut r = settings_rig("en");
    let geometry = r.settings_layout().geometry;
    let row_label = r.model.store.row_text(VOLUME, crate::i18n::Lang::En).0;
    let label = |scene: &Scene| {
        scene.cmds.iter().find_map(|cmd| match cmd {
            Cmd::Text(t) if t.text == row_label => Some(t.color),
            _ => None,
        })
    };
    let full = r.settings_frame(0.0);
    let color = label(&full).unwrap();
    r.model.apply(Input::ScrollTo(geometry.tops[1] * 0.2));
    assert_eq!(label(&r.settings_frame(0.0)), Some(color.fade(1.0 / 3.0)));

    r.model.apply(Input::ScrollTo(geometry.tops[1] * 0.4));
    let cut = r.settings_frame(0.0);
    assert_eq!(label(&cut), None);
    assert!(
        cut.hits
            .iter()
            .all(|h| settings::row_index(h.tag) != Some(0))
    );
    let list = settings_viewport(&cut);
    let at = PhysicalPosition::new(
        f64::from((list.x + list.w * 0.5) * cut.scale),
        f64::from((list.y + 10.0) * cut.scale),
    );
    let before = r.model.live_values();
    r.event(&touch(TouchPhase::Started, at), &cut);
    assert!(r.event(&touch(TouchPhase::Ended, at), &cut).is_empty());
    let offset = r.model.scroll();
    gesture(&mut r, &cut, at, 0.0, -54.0);
    assert!(r.model.scroll() > offset);
    assert_eq!(r.model.live_values(), before);
}

#[test]
fn compact_pause_card_returns_from_settings_inside_the_safe_area() {
    let safe = SafeArea {
        left: 48,
        top: 48,
        right: 48,
        bottom: 48,
    };
    let shot = Shot {
        touch: true,
        density: 3.0,
        quit: true,
        speed: Some((1, 1)),
        settings: Some(0),
        ..Shot::default()
    };
    let mut rig = Rig::new(&Settings::default(), (720, 480), safe, &shot);
    rig.tap(settings::BACK);
    assert_eq!(rig.model.page(), Page::Card);
    let scene = rig.card_frame(0.0);
    let [x, y, w, h] = safe.rect(720, 480).map(|v| v / scene.scale);
    let bounds = Rect::new(x, y, w, h);
    assert!(scene.hits.iter().all(|hit| inside(hit.rect, bounds)));
    assert!(
        scene
            .hits
            .iter()
            .any(|hit| hit.tag == tag(Item::Settings, ROW))
    );
}

fn compact_card(overlay: bool, speed: bool, insets: SafeArea) -> Rig {
    let mut r = settings_fixture_with_margin("en", (720, 480), overlay, "16", insets, 3.0);
    r.shot.quit = true;
    r.shot.speed = speed.then_some((1, 1));
    r.model.set_context(r.state().context(&r.lay));
    r
}

const CUTOUT: SafeArea = SafeArea {
    left: 72,
    top: 18,
    right: 12,
    bottom: 24,
};

fn check_compact_hits(r: &Rig, scene: &Scene) {
    let (w, h) = r.size;
    let [x, y, w, h] = r.safe.rect(w, h).map(|v| v / scene.scale);
    let bounds = Rect::new(x, y, w, h);
    assert!(matches!(scene.cmds.first(), Some(Cmd::PushClip(clip)) if *clip == bounds));
    assert!(matches!(scene.cmds.last(), Some(Cmd::PopClip)));
    assert!(scene.hit_at(x - 1.0, y + h / 2.0).is_none());
    assert!(scene.hit_at(x + w / 2.0, y + h + 1.0).is_none());
    for hit in &scene.hits {
        assert!(inside(hit.rect, bounds), "{hit:?} outside {bounds:?}");
        if hit.tag != CARD_LIST {
            assert!(hit.rect.h * scene.scale >= 143.98, "{hit:?}");
            if hit.tag >= KEEP || !matches!(hit.tag & 255, ROW | TRACK_TAG) {
                assert!(hit.rect.w * scene.scale >= 143.98, "{hit:?}");
            }
        }
    }
}

fn held_swipe(r: &mut Rig, scene: &Scene, at: PhysicalPosition<f64>, dy: f64) -> Vec<Effect> {
    use std::time::Duration;
    let now = web_time::Instant::now();
    let to = PhysicalPosition::new(at.x, at.y + dy);
    [
        (0, TouchPhase::Started, at),
        (16, TouchPhase::Moved, to),
        (140, TouchPhase::Ended, to),
    ]
    .into_iter()
    .flat_map(|(ms, phase, p)| {
        r.pointer.event_at(
            &touch(phase, p),
            Some(scene),
            &mut r.model,
            now + Duration::from_millis(ms),
        )
    })
    .collect()
}

fn touch_reveal_item(r: &mut Rig, it: Item, dy: f64) -> Scene {
    for _ in 0..r.model.items().len() {
        let scene = r.card_frame(0.0);
        check_compact_hits(r, &scene);
        if scene.hits.iter().any(|h| h.tag == tag(it, ROW)) {
            return scene;
        }
        let at = center(&scene, CARD_LIST);
        assert!(held_swipe(r, &scene, at, dy).is_empty());
    }
    panic!("touch scrolling did not reveal {it:?}");
}

#[test]
fn compact_pause_card_touch_scrolls_to_every_action_and_control() {
    for overlay in [false, true] {
        for speed in [false, true] {
            for insets in [
                SafeArea::default(),
                CUTOUT,
                SafeArea {
                    bottom: 108,
                    ..CUTOUT
                },
            ] {
                let mut r = compact_card(overlay, speed, insets);
                r.tap(settings::BACK);
                let scene = r.card_frame(0.0);
                check_compact_hits(&r, &scene);
                r.tap_item(Item::Settings);
                assert_eq!(r.model.page(), Page::Settings);
                r.tap(settings::BACK);
                assert_eq!(r.model.page(), Page::Card);
                touch_reveal_item(&mut r, Item::Resume, 148.0);

                let items = r.model.items();
                assert_eq!(items.contains(&Item::TouchLayout), overlay);
                assert_eq!(items.contains(&Item::Speed), speed);
                for it in items {
                    let scene = touch_reveal_item(&mut r, it, -148.0);
                    match it {
                        Item::Hitboxes | Item::Speed => {
                            let pick = tag(it, PICK + 1);
                            let control = if scene.hits.iter().any(|h| h.tag == pick) {
                                pick
                            } else {
                                tag(it, MORE)
                            };
                            let expected = if it == Item::Hitboxes {
                                Effect::Hitboxes(crate::platform::hitbox::Hitboxes::Player)
                            } else {
                                Effect::Speed((3, 4))
                            };
                            assert!(r.tap(control).contains(&expected));
                        }
                        Item::Volume => {
                            let before = r.model.store.value_text(VOLUME);
                            let track = center(&scene, tag(it, TRACK_TAG));
                            assert!(held_swipe(&mut r, &scene, track, -40.0).is_empty());
                            assert_eq!(r.model.store.value_text(VOLUME), before);
                            let scene = r.card_frame(0.0);
                            let track = center(&scene, tag(it, TRACK_TAG));
                            gesture(&mut r, &scene, track, -24.0, 0.0);
                            assert_ne!(r.model.store.value_text(VOLUME), before);
                        }
                        Item::Retry | Item::Quit => compact_touch_confirm(&mut r, it),
                        Item::Settings => {
                            r.tap_item(it);
                            assert_eq!(r.model.page(), Page::Settings);
                            r.tap(settings::BACK);
                            assert_eq!(r.model.item(), Item::Settings);
                        }
                        Item::Resume | Item::Screenshot | Item::TouchLayout => {
                            let expected = match it {
                                Item::Resume => Effect::Resume,
                                Item::Screenshot => Effect::Screenshot,
                                _ => Effect::EditLayout,
                            };
                            assert_eq!(r.tap_item(it), [expected]);
                        }
                    }
                }
            }
        }
    }
}

fn compact_touch_confirm(r: &mut Rig, it: Item) {
    let (ask, effect) = if it == Item::Retry {
        (Ask::Retry, Effect::Retry)
    } else {
        (Ask::Quit, Effect::Quit)
    };
    for accept in [false, true] {
        assert!(r.tap_item(it).is_empty());
        assert_eq!((r.model.ask(), r.model.yes()), (Some(ask), false));
        let scene = r.card_frame(0.0);
        check_compact_hits(r, &scene);
        assert_eq!(
            scene.hits.iter().map(|h| h.tag).collect::<Vec<_>>(),
            [KEEP, ACCEPT]
        );
        let effects = r.tap_answer(accept);
        if accept {
            assert_eq!(effects, [effect]);
        } else {
            assert!(effects.is_empty());
            assert_eq!(r.model.item(), it);
        }
        assert!(!r.asking());
    }
}

#[test]
fn compact_confirmation_keeps_the_replay_warning_with_full_size_buttons() {
    use crate::i18n;
    for (ask, key) in [(Ask::Retry, "retry_note"), (Ask::Quit, "quit_note")] {
        let mut r = compact_card(
            true,
            false,
            SafeArea {
                top: 8,
                bottom: 8,
                ..CUTOUT
            },
        );
        assert!(r.model.back());
        r.model.open_ask(ask);
        let scene = r.card_frame(0.0);
        check_compact_hits(&r, &scene);
        let warning: String = scene
            .cmds
            .iter()
            .filter_map(|cmd| match cmd {
                Cmd::Text(text) if text.color == NOTE => Some(text.text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(warning, i18n::ui(r.model.store.lang(), key));
        let [keep, accept] = scene.hits.as_slice() else {
            panic!("expected two confirmation buttons");
        };
        assert_eq!((keep.tag, accept.tag), (KEEP, ACCEPT));
        assert_eq!(keep.rect.y, accept.rect.y);
        assert!(!r.model.yes());
    }
}

#[test]
fn compact_pause_card_reveals_key_and_pad_focus_with_safe_confirm_default() {
    use winit::keyboard::KeyCode;
    for pad in [false, true] {
        let (down, up, activate, back) = if pad {
            (
                Nav::of_button(13),
                Nav::of_button(12),
                Nav::of_button(0),
                Nav::of_button(1),
            )
        } else {
            let key = |code| Nav::of_key(code, false);
            (
                key(KeyCode::ArrowDown),
                key(KeyCode::ArrowUp),
                key(KeyCode::Enter),
                key(KeyCode::KeyX),
            )
        };
        let (down, up, activate, back) = (
            Input::Nav(down.unwrap()),
            Input::Nav(up.unwrap()),
            Input::Nav(activate.unwrap()),
            Input::Nav(back.unwrap()),
        );
        let mut r = compact_card(true, true, CUTOUT);
        r.tap(settings::BACK);
        let initial = r.model.item();
        r.model.apply(up.clone());
        assert_eq!(r.model.item(), initial);
        let items = r.model.items();
        for _ in &items {
            r.model.apply(up.clone());
        }
        for it in items {
            let scene = r.card_frame(0.0);
            check_compact_hits(&r, &scene);
            assert_eq!(r.model.item(), it);
            let row = scene
                .hits
                .iter()
                .find(|h| h.tag == tag(it, ROW))
                .unwrap()
                .rect;
            assert!(scene.cmds.iter().any(|cmd| matches!(cmd,
                Cmd::Rect { rect, color: ACCENT } if rect.w == 4.0 && inside(*rect, row)
            )));
            if it == Item::Settings {
                r.model.apply(activate.clone());
                assert_eq!(r.model.page(), Page::Settings);
                r.settings_frame(0.0);
                r.model.apply(back.clone());
                assert_eq!(r.model.item(), it);
                assert!(r.card_frame(0.0).hits.iter().any(|h| h.tag == tag(it, ROW)));
            }
            if it.danger() {
                r.model.apply(activate.clone());
                check_compact_hits(&r, &r.scene());
                assert!(r.asking() && !r.model.yes());
                assert!(r.model.apply(activate.clone()).is_empty());
                assert!(!r.asking());
                r.model.apply(activate.clone());
                r.model.apply(down.clone());
                assert_eq!(
                    r.model.apply(activate.clone()),
                    [if it == Item::Retry {
                        Effect::Retry
                    } else {
                        Effect::Quit
                    }]
                );
            }
            r.model.apply(down.clone());
        }
    }
}
