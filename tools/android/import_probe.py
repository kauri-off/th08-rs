import os
import sys
from pathlib import Path

from ui_matrix import ACTIVITY, ADB, Emulator, PKG, Ui, run, strings


def probe(emu, out):
    emu.adb("install", "-r", "-d", out / "import.apk", timeout=180)
    emu.sh(f"pm clear {PKG}")
    emu.sh("wm size 1080x2400; wm density 420; wm user-rotation lock 0; settings put system font_scale 1")
    emu.sh(f"""run-as {PKG} sh -c 'mkdir -p files && echo language = en > files/port.cfg'""")
    emu.adb("push", out / "fixtures/th08-test-fr.zip", out / "fixtures/th08.dat", "/sdcard/Download/")
    for filename in ("th08-test-fr.zip", "th08.dat"):
        emu.sh(f"am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Download/{filename}")
    emu.sh(f"am start -W -n {ACTIVITY}")
    ui = Ui(emu, out, {})
    ui.foreign_ok = True
    st = strings("en")

    def find(*labels, tap=False):
        for _ in range(6):
            screen = ui.dump()
            node = screen.find(*labels)
            if node:
                if tap:
                    emu.sh(f"input tap {node.cx} {node.cy}")
                print(node.label, flush=True)
                return
        raise RuntimeError(f"Expected {labels}, saw {sorted(set(screen.texts()))}")

    def click(label):
        find(label, tap=True)

    def select_file(filename):
        if not ui.dump().find(filename):
            find("Show roots", "Show navigation", "Navigation drawer", tap=True)
            click("Downloads")
        click(filename)

    click(st["nav_settings"])
    click(st["section_language"])
    click(st["tr_import"])
    select_file("th08-test-fr.zip")
    find(st["tr_imported"].replace("%s", "fr"))
    find("fr — Local French")
    emu.sh("input keyevent 4")
    click(st["section_app"])
    click(st["import_files"])
    select_file("th08.dat")
    find(st["import_version"])
    click(st["import_files"])
    if not ui.dump().find("th08 debug"):
        find("Show roots", "Show navigation", "Navigation drawer", tap=True)
    click("th08 debug")
    click("packs")
    click("lang_fr")
    find("pack.toml", "Preview the file pack.toml")
    print("Android import PASS")


if __name__ == "__main__":
    folder = Path(sys.argv[1])
    emulator = Emulator(int(os.environ["QEMU_PORT"]))
    if any(line.startswith(emulator.serial + "\t") for line in run(ADB, "devices").decode().splitlines()):
        sys.exit(f"{emulator.serial} is already running")
    try:
        emulator.boot(Path(sys.argv[2]) / "emu.log")
        probe(emulator, folder)
    finally:
        emulator.kill()
