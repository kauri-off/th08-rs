#!/usr/bin/env python3
"""Compare Settings anchors on a baseline and candidate at Japanese font scale 1.5."""
import argparse
import hashlib
import os
from pathlib import Path

from ui_matrix import Emulator, PKG, Ui, configure, ensure_rotation, install_fx, launch, open_page, strings


def require(condition, detail):
    if not condition:
        raise RuntimeError(detail)


def rotate(ui, combo, wide):
    ui.xmin = 0
    ui.emu.sh(f"wm user-rotation lock {int(wide)}")
    ensure_rotation(ui, ui.emu, combo | {"land": wide})
    ui.wait(.8)
    screen = ui.dump()
    require(screen.rotation in ((1, 3) if wide else (0, 2)), f"Unexpected rotation {screen.rotation}")
    width, height = ui.size()
    require((width / ui.dp >= 600) == wide, f"Unexpected viewport width {width / ui.dp:.0f} dp")
    print(f"Rotation {screen.rotation}, display {width}×{height}, width {width / ui.dp:.0f} dp", flush=True)
    return screen


def check_category(ui, st, wide):
    width, _ = ui.size()
    for _ in range(8):
        screen = ui.dump()
        controls = screen.find_all(st["section_controls"])
        if wide:
            rows = [t for n in controls if (t := n.click_target()) and t.x1 < width * .6]
            if any(t.a.get("selected") == "true" or t.checkable and t.checked for t in rows):
                return screen
        elif controls and screen.find(st["back"]):
            return screen
        ui.wait(.5)
    raise RuntimeError(f"Controls category is missing from the {'wide' if wide else 'compact'} detail: {screen.texts()}")


def slider(screen):
    return next((n for n in screen.nodes if n.a.get("resource-id") == "touch_sens"), None)


def position(node):
    return (node.x0, node.y0, node.x1, node.y1) if node else None


def field(screen):
    return next((n for n in screen.nodes if n.cls.endswith("EditText")), None)


def trial(emu, out, st, wide, edit):
    combo = dict(land=wide, lang="ja", font="1.5", dark=False, cutout=False, imported=False)
    configure(emu, combo)
    install_fx(emu, out, combo, plain=True)
    launch(emu)
    ui = Ui(emu, out, combo)
    rotate(ui, combo, wide)
    require(ui.tap_label(st["nav_settings"]), "Settings tab is missing")
    require(open_page(ui, st, st["section_controls"]), "Could not open Controls")
    initial = ui.dump()
    initial_slider = position(slider(initial))
    viewport = ui.scroll_region(initial)
    require(viewport, "Controls is missing its scrollable viewport")
    ui.swipe_up(.10, viewport)
    require(ui.scroll_to(match=lambda n: n.a.get("resource-id") == "touch_sens"), "Could not find the slider")
    before_screen = ui.dump()
    before = position(slider(before_screen))
    require(before and before != initial_slider and before[3] - before[1] >= 27 * ui.dp and
            viewport[1] < before[1] < before[3] < viewport[3], f"Slider should be fully visible and scrolled: {before}")
    ui.xmin = 0
    check_category(ui, st, wide)
    cfg = emu.adb("exec-out", "run-as", PKG, "cat", "files/port.cfg")

    if edit:
        title = next((n for n in ui.dump().nodes if n.text == "ドラッグ感度"), None)
        require(title is not None, "Slider editor title is missing")
        emu.sh(f"input tap {title.cx} {title.cy}")
        editor = field(ui.dump())
        require(editor is not None, "Could not open the slider editor")
        ui.tap(editor)
        emu.sh("input keyevent KEYCODE_MOVE_END KEYCODE_DEL KEYCODE_DEL KEYCODE_DEL && input text 73")
        editor = field(ui.dump())
        require(editor is not None and editor.text == "73", "Editor draft should be 73")
        if "mInputShown=true" in emu.sh("dumpsys input_method"):
            ui.back()
            require(field(ui.dump()) is not None, "Hiding the keyboard dismissed the editor")

    for orientation in (not wide, wide):
        screen = rotate(ui, combo, orientation)
        if edit:
            editor = field(screen)
            require(editor is not None and editor.text == "73", "Draft changed during rotation")
        else:
            check_category(ui, st, orientation)

    if edit:
        require(ui.tap_label(st["cancel"]), "Cancel was unavailable")
    after_screen = check_category(ui, st, wide)
    require(field(after_screen) is None, "Editor did not close")
    require(emu.adb("exec-out", "run-as", PKG, "cat", "files/port.cfg") == cfg, "port.cfg bytes changed")
    after = position(slider(after_screen))
    print(f"Slider bounds {before} -> {after}, port.cfg unchanged", flush=True)
    return after is not None and max(abs(b - a) for b, a in zip(before, after)) <= 3


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--apk", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    require(args.baseline or args.apk, "Specify a baseline or candidate APK")
    args.out.mkdir(parents=True, exist_ok=True)
    emu = Emulator(int(os.environ["QEMU_PORT"]))
    st = strings("ja")
    try:
        emu.boot(args.out / "emulator.log")
        emu.sh("wm density 420")
        for kind, apk in (("baseline", args.baseline), ("candidate", args.apk)):
            if apk is None:
                continue
            with apk.open("rb") as f:
                digest = hashlib.file_digest(f, "sha256").hexdigest()
            print(f"{kind} APK SHA-256 {digest}", flush=True)
            emu.adb("install", "-r", "-d", apk, timeout=180)
            results = {}
            for wide in (True, False):
                for edit in (False, True):
                    label = f"{'wide' if wide else 'compact'} with {'draft' if edit else 'no draft'}"
                    print(label, flush=True)
                    results[wide, edit] = trial(emu, args.out, st, wide, edit)
            print(f"{kind} anchors preserved: {results}", flush=True)
            if kind == "baseline":
                require(not results[True, False] and not results[True, True], "Baseline did not reproduce wide anchor loss")
            else:
                require(all(results.values()), "A candidate Settings anchor changed")
    finally:
        emu.kill()


if __name__ == "__main__":
    main()
