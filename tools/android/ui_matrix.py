#!/usr/bin/env -S python3 -I
"""Drives the Android launcher on an emulator with real input across the UI matrix and writes contact sheets."""
import argparse, itertools, json, os, re, shutil, subprocess, sys, tempfile, time, xml.etree.ElementTree as ET
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
SDK = Path(os.environ.get("ANDROID_SDK") or os.environ.get("ANDROID_HOME") or Path.home() / ".local/share/android-sdk/Sdk")
ADB = str(SDK / "platform-tools/adb")
PKG = "org.th08.port.debug"
ACTIVITY = f"{PKG}/org.th08.port.LauncherActivity"
CUTOUT = "com.android.internal.display.cutout.emulation.tall"
LANGS = ["en", "ru", "ja"]
DP_MIN = 48
FULL = {(True, "en", "1.0", False), (True, "ru", "1.5", True), (False, "ja", "1.5", True)}


def run(*a, check=True, timeout=120, stdin=None):
    r = subprocess.run(a, capture_output=True, timeout=timeout, input=stdin)
    if r.returncode:
        err = r.stderr.decode(errors="replace")
        detail = f"{' '.join(map(str, a))}: {err[:400]}"
        if re.search(r"(device offline|device .* not found|no devices/emulators|error: closed)", err):
            raise EmulatorGone(detail)
        if check:
            raise RuntimeError(detail)
    return r.stdout


class Emulator:
    def __init__(self, port):
        self.serial, self.proc = f"emulator-{port}", None
        self.port = port

    def adb(self, *a, **k):
        return run(ADB, "-s", self.serial, *map(str, a), **k)

    def sh(self, cmd, **k):
        return self.adb("shell", cmd, **k).decode(errors="replace").strip()

    def boot(self, log):
        env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
        self.proc = subprocess.Popen(
            [str(SDK / "emulator/emulator"), "-avd", "th08dbg", "-port", str(self.port), "-no-window", "-no-audio",
             "-no-boot-anim", "-read-only", "-no-snapshot", "-gpu", "swiftshader_indirect"],
            stdout=open(log, "wb"), stderr=subprocess.STDOUT, env=env)
        self.adb("wait-for-device", timeout=300)
        end = time.time() + 400
        while self.sh("getprop sys.boot_completed", check=False) != "1":
            if time.time() > end:
                raise RuntimeError("emulator did not boot")
            time.sleep(2)
        self.sh("settings put global window_animation_scale 0; settings put global transition_animation_scale 0; "
                "settings put global animator_duration_scale 0; settings put system accelerometer_rotation 0; "
                "settings put secure show_ime_with_hard_keyboard 0; input keyevent 82")

    def kill(self):
        if self.proc and self.proc.poll() is None:
            try:
                self.adb("emu", "kill", check=False, timeout=10)
            except (EmulatorGone, subprocess.TimeoutExpired):
                self.proc.terminate()
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()


class LeftApp(Exception):
    pass


class EmulatorGone(Exception):
    pass


class Node:
    def __init__(self, e, parent):
        self.a, self.parent = e.attrib, parent
        m = re.findall(r"\d+", self.a.get("bounds", "[0,0][0,0]"))
        self.x0, self.y0, self.x1, self.y1 = map(int, m)
        self.text = self.a.get("text", "").replace("\u200b", "").replace("\u2060", "")
        self.desc = self.a.get("content-desc", "")
        self.label = self.text or self.desc
        self.clickable = self.a.get("clickable") == "true"
        self.checkable = self.a.get("checkable") == "true"
        self.checked = self.a.get("checked") == "true"
        self.scrollable = self.a.get("scrollable") == "true"
        self.cls = self.a.get("class", "")

    w = property(lambda s: s.x1 - s.x0)
    h = property(lambda s: s.y1 - s.y0)
    cx = property(lambda s: (s.x0 + s.x1) // 2)
    cy = property(lambda s: (s.y0 + s.y1) // 2)

    def click_target(self):
        n = self
        while n is not None:
            if n.clickable:
                return n
            n = n.parent
        return None


class Screen:
    def __init__(self, xml_text):
        self.nodes = []

        def walk(e, parent):
            n = Node(e, parent) if e.tag == "node" else None
            if n is not None:
                self.nodes.append(n)
            for c in e:
                walk(c, n if n is not None else parent)
            if n is not None and not n.label:
                n.label = next((x.label for x in self.nodes if x.parent is n and x.label), "")
        root = ET.fromstring(xml_text)
        self.rotation = int(root.get("rotation", "-1"))
        walk(root, None)
        self.package = self.nodes[0].a.get("package", "") if self.nodes else ""

    def find_all(self, *labels):
        return [n for n in self.nodes for l in labels if l and (n.text == l or n.desc == l or n.text.startswith(l + "\n"))]

    def find(self, *labels, clickable=False):
        hits = self.find_all(*labels)
        tappable = [n for n in hits if n.click_target()]
        return tappable[0] if tappable else (hits[-1] if hits and not clickable else None)

    def texts(self):
        return [n.label for n in self.nodes if n.label]

    def position(self, region=None):
        return tuple((n.label, n.x0, n.y0, n.x1, n.y1) for n in self.nodes if n.label and
                     (region is None or region[0] <= n.x0 and n.x1 <= region[2]))

    def toggles(self):
        return sorted((n.y0 > -1 and n.label, n.checked) for n in self.nodes if n.checkable)


class Ui:
    def __init__(self, emu, out, combo):
        self.emu, self.out, self.combo = emu, out, combo
        self.problems, self.shots, self.n = [], [], 0
        self.dpi = int(re.search(r"\d+$", emu.sh("wm density").splitlines()[-1]).group())
        self.seen_problem = set()
        self.actions, self.foreign_ok = [], False
        self.xmin, self.page = 0, None

    @property
    def dp(self):
        return self.dpi / 160

    def size(self):
        m = re.search(r"cur=(\d+)x(\d+)", self.emu.sh("dumpsys window displays", timeout=30))
        return int(m[1]), int(m[2])

    def dump(self):
        for _ in range(6):
            out = self.emu.adb("exec-out", "uiautomator dump /dev/tty", check=False, timeout=60).decode(errors="replace")
            i = out.find("<hierarchy")
            j = out.rfind("</hierarchy>")
            if i >= 0 and j > 0:
                s = Screen(out[i:j + 12])
                if s.package != PKG and not self.foreign_ok:
                    raise LeftApp(f"foreground is {s.package!r}; last actions: {self.actions[-8:]}")
                if self.xmin:
                    s.nodes = [n for n in s.nodes if n.x0 >= self.xmin]
                return s
            time.sleep(1)
        if self.emu.proc and self.emu.proc.poll() is not None:
            raise EmulatorGone(f"emulator exited with {self.emu.proc.returncode}; last actions: {self.actions[-8:]}")
        raise RuntimeError("uiautomator dump failed")

    def problem(self, kind, detail):
        key = (kind, detail)
        if key not in self.seen_problem:
            self.seen_problem.add(key)
            self.problems.append({"combo": self.combo, "kind": kind, "detail": detail, "shot": self.n})
            print(f"  [{kind}] {detail}", flush=True)

    def lint(self, s, where):
        W, H = self.size()
        cut = self.cutout_rect()
        window = [n for n in s.nodes if n.parent is None]
        leaves = [n for n in s.nodes if n.text]
        vp = self.scroll_region(s)
        st = strings(self.combo["lang"])
        tabs = [t.y1 for t in s.nodes if t.text in (st["stats_tab_overview"], st["stats_tab_history"])]
        for n in s.nodes:
            if tabs and n.y0 <= max(tabs) + 2 and n.clickable:
                continue
            full = n.y0 > 0 and n.y1 < H - 1 and not (vp and (n.y0 <= vp[1] + 2 or n.y1 >= vp[3] - 2))
            if n.clickable and n.w and n.h and full and (n.w < DP_MIN * self.dp - 2 or n.h < DP_MIN * self.dp - 2):
                self.problem("small target", f"{where}: '{n.label or n.cls}' {round(n.w / self.dp)}x{round(n.h / self.dp)} dp")
            if (n.text or n.desc) and cut and n.x0 < cut[2] and n.x1 > cut[0] and n.y0 < cut[3] and n.y1 > cut[1] and n.w < W * .98:
                self.problem("cut-out overlap", f"{where}: '{n.label[:40]}' x {n.x0}..{n.x1} y {n.y0}..{n.y1}, cut-out {cut}")
            if n.x1 > W + 1 or n.x0 < -1:
                self.problem("off-screen", f"{where}: '{n.label[:40]}' x {n.x0}..{n.x1}")
        for n in leaves:
            if len(n.text) >= 6 and n.w < 3.2 * 14 * self.dp and n.h > 2.2 * 18 * self.dp:
                self.problem("squeezed text", f"{where}: '{n.text[:40]}' {round(n.w / self.dp)} dp wide")
        for a, b in itertools.combinations(leaves, 2):
            ox = min(a.x1, b.x1) - max(a.x0, b.x0)
            oy = min(a.y1, b.y1) - max(a.y0, b.y0)
            if ox > 4 * self.dp and oy > 6 * self.dp and a.parent is b.parent and a.text != b.text:
                self.problem("overlapping text", f"{where}: '{a.text[:30]}' / '{b.text[:30]}'")

    def cutout_rect(self):
        if not self.combo.get("cutout"):
            return None
        W, H = self.size()
        m = re.search(r"mDisplayCutout=.*?safeInsets=Rect\((\d+), (\d+) - (\d+), (\d+)\)|insets=Rect\((\d+), (\d+) - (\d+), (\d+)\)",
                      self.emu.sh("dumpsys window displays", timeout=30))
        ins = [int(v) for v in m.groups() if v is not None] if m else [0, 0, 0, 0]
        l, t, r, b = ins
        if W > H and t and not (l or r):
            l, t = t, 0
        if l:
            return (0, 0, l, H)
        if r:
            return (W - r, 0, W, H)
        if t:
            return (0, 0, W, t)
        return None

    def shot(self, name, s=None):
        s = s or self.dump()
        self.n += 1
        fn = self.out / f"{self.n:03d}_{name}.png"
        data = self.emu.adb("exec-out", "screencap -p", timeout=60)
        if not data.startswith(b"\x89PNG\r\n\x1a\n"):
            raise RuntimeError(f"{name}: emulator returned no PNG")
        fn.write_bytes(data)
        self.shots.append(fn)
        if s.package == PKG:
            self.lint(s, name)
            self.text_audit(name)
        return fn

    def text_audit(self, where):
        got = self.emu.sh(f"run-as {PKG} rm -f cache/text_audit.json && "
                          f"am broadcast -n {PKG}/org.th08.port.TextAuditReceiver >/dev/null && "
                          f"run-as {PKG} cat cache/text_audit.json", check=False, timeout=30)
        try:
            r = json.loads(got)
        except ValueError:
            self.problem("driver error", f"{where}: no text audit: {got[:80]}")
            return
        for t in r["broken"]:
            if not re.search(r"[._/\\]", t):
                self.problem("word broken", f"{where}: {t[:80]}")
        for t in r["cut"]:
            if ".rpy" not in t and "/" not in t:
                self.problem("text cut", f"{where}: {t[:80]}")

    def wait(self, t=1.0):
        time.sleep(t)

    def tap(self, n):
        t = n.click_target() or n
        self.actions.append(f"tap '{t.label[:30]}' {t.cx},{t.cy}")
        self.emu.sh(f"input tap {t.cx} {t.cy}")
        self.wait(1.2)

    def tap_label(self, *labels):
        s = self.dump()
        n = s.find(*labels, clickable=True)
        if n is None:
            return False
        self.tap(n)
        return True

    def back(self):
        self.actions.append("back")
        self.emu.sh("input keyevent 4")
        self.wait(1.0)

    def swipe_up(self, frac_x, region):
        x0, y0, x1, y1 = region
        x = int(x0 + (x1 - x0) * frac_x)
        h = y1 - y0
        self.emu.sh(f"input swipe {x} {int(y0 + h * .85)} {x} {int(y0 + h * .2)} 450")
        self.wait(.9)

    def swipe_down(self, frac_x, region):
        x0, y0, x1, y1 = region
        x = int(x0 + (x1 - x0) * frac_x)
        h = y1 - y0
        self.emu.sh(f"input swipe {x} {int(y0 + h * .2)} {x} {int(y0 + h * .85)} 300")
        self.wait(.6)

    def scroll_region(self, s):
        rs = [n for n in s.nodes if n.scrollable and n.w > 100 and n.h > 100]
        if not rs:
            return None
        rs.sort(key=lambda n: -(n.w * n.h))
        n = rs[0]
        return (n.x0, n.y0, n.x1, n.y1)

    def cfg(self):
        return self.emu.sh(f"run-as {PKG} cat files/port.cfg", check=False)

    def value(self, key, default=None):
        for line in self.cfg().splitlines():
            name, sep, value = line.partition("=")
            if sep and name.strip() == key:
                return value.strip()
        return default

    def scroll_all(self, name, frac_x=.5, want=(), shots=True, max_swipes=60, restore=True):
        """Swipes to the end by real gestures; returns every label seen and checks no value changed."""
        s = self.dump()
        region = self.scroll_region(s)
        seen, before_cfg = set(s.texts()), self.cfg()
        tog = {}
        for n in s.nodes:
            if n.checkable and n.w > 200 * self.dp:
                tog[n.label] = n.checked
        if shots:
            self.shot(f"{name}_top", s)
        if region is None:
            return seen, True
        prev, i = s.position(), 0
        while i < max_swipes:
            i += 1
            self.swipe_up(frac_x, region)
            s = self.dump()
            seen |= set(s.texts())
            for n in s.nodes:
                if n.checkable and n.label and n.w > 200 * self.dp:
                    if n.label in tog and tog[n.label] != n.checked:
                        self.problem("scroll changed a toggle", f"{name}: {n.label}")
                    tog[n.label] = n.checked
            sig = s.position()
            if sig == prev:
                break
            prev = sig
            if shots and i % 3 == 0:
                self.shot(f"{name}_s{i}", s)
            else:
                self.text_audit(name)
        if shots:
            self.shot(f"{name}_end", s)
        if self.cfg() != before_cfg:
            self.problem("scroll changed a value", f"{name}: port.cfg differs")
        missing = [w for w in want if w not in seen and not any(t.startswith(w) for t in seen)]
        for w in missing:
            self.problem("unreachable", f"{name}: '{w}'")
        for _ in range(i + 2 if restore else 0):
            self.swipe_down(frac_x, region)
        return seen, not missing

    def scroll_to(self, *labels, clickable=True, tries=40, match=None):
        def find(s):
            if match is not None:
                return next((n for n in s.nodes if match(n)), None)
            return s.find(*labels, clickable=clickable)

        s = self.dump()
        region = self.scroll_region(s)
        for down in (True, False):
            prev = s.position()
            for _ in range(tries):
                n = find(s)
                if n is not None and (region is None or (n.y0 >= region[1] and n.y1 <= region[3] - 4 * self.dp)):
                    return n
                if region is None:
                    return None
                (self.swipe_up if down else self.swipe_down)(.25, region)
                s = self.dump()
                sig = s.position()
                if sig == prev:
                    n = find(s)
                    if n is not None and n.y0 >= region[1] and n.y1 <= region[3]:
                        return n
                    break
                prev = sig
        return None


def strings(lang):
    p = REPO / "android/app/src/main/res" / ("values" if lang == "en" else f"values-{lang}") / "strings.xml"
    out = {}
    for e in ET.parse(p).getroot():
        if e.tag == "string":
            out[e.get("name")] = (e.text or "").strip('"').replace("\\'", "'").replace("\\n", "\n")
    return out


def schema(tmp):
    p = tmp / "schema.json"
    if not p.exists():
        subprocess.run(["cargo", "run", "-q", "--release", "-p", "th08-tools", "--bin", "settings_schema", str(p)], cwd=REPO, check=True)
    return json.loads(p.read_text())


def text_of(e, lang):
    return e[lang] if lang != "en" and lang in e else e


def fixtures(tmp, imported):
    d = tmp / ("fx_imported" if imported else "fx_missing")
    if d.exists():
        return d
    (d / "replay").mkdir(parents=True)
    src = REPO / "specs/data/sessions/gameover_save/replays/th8_02.rpy"
    other = REPO / "specs/data/sessions/hiscore_entry/replays/th8_01.rpy"
    shutil.copy(src, d / "replay/th8_02.rpy")
    shutil.copy(other, d / "replay/th8_01.rpy")
    shutil.copy(src, d / "replay/th8_a_really_long_replay_file_name_that_keeps_going_and_going_2026.rpy")
    (d / "replay/th8_damaged.rpy").write_bytes(b"not a replay" * 20)
    (d / "update_test.json").write_text(json.dumps({
        "tag_name": "v9.9.9", "html_url": "https://example.invalid/r", "draft": False, "prerelease": False,
        "assets": [{"name": "th08-9.9.9-android-apk.apk", "browser_download_url": "https://example.invalid/a.apk"},
                   {"name": "SHA256SUMS", "browser_download_url": "https://example.invalid/SHA256SUMS"}]}))
    (d / "last_error.txt").write_text("th08 0.1.0\n\npanic:\nfixture failure: could not open a very long path "
                                      "/data/user/0/org.th08.port.debug/files/game/th08.pak for reading\n\nbacktrace:\n  0: x\n")
    if imported:
        (d / "game").mkdir()
        (d / "game/th08.pak").write_bytes(b"x")
        (d / "game/thbgm.pak").write_bytes(b"x")
        shutil.copy(REPO / "specs/data/sessions/hiscore_entry/end/score.dat", d / "score.dat")
        v = re.search(r"const VERSION: u\d+ = (\d+)", (REPO / "src/stats.rs").read_text())[1]
        lines, t = [], 1790000000
        for run_ in range(25):
            t += 1000
            ev = [{"ev": "start", "mode": "story", "shot": run_ % 12, "diff": run_ % 5, "stage": 0}]
            ev += [{"ev": "stage", "stage": s} for s in range(1, run_ % 6 + 1)]
            ev += [{"ev": "death", "stage": 1}, {"ev": "bomb", "stage": 2},
                   {"ev": "spell", "card": 3 + run_ % 4, "stage": 1, "name": "Fixture Sign \"An Unusually Long Spell Card Name\""},
                   {"ev": "spell_end", "card": 3 + run_ % 4, "captured": False},
                   {"ev": "end", "score": 123456780 * (run_ + 1), "stage": run_ % 6, "frames": 60000 + run_, "reason": "menu"}]
            lines += [json.dumps({**e, "v": int(v), "t": t}) for e in ev]
        (d / "stats.jsonl").write_text("\n".join(lines) + "\n")
    return d


def configure(emu, c):
    emu.sh(f"am force-stop {PKG}")
    emu.sh("wm user-rotation lock %d" % (1 if c["land"] else 0))
    emu.sh("settings put system font_scale %s" % c["font"])
    emu.sh("cmd uimode night %s" % ("yes" if c["dark"] else "no"))
    emu.sh(f"cmd overlay {'enable' if c['cutout'] else 'disable'} --user 0 {CUTOUT}", check=False)
    time.sleep(2.5)


def install_fx(emu, tmp, c, plain=False):
    d = fixtures(tmp, c["imported"])
    tar = tmp / f"{d.name}.tar"
    if not tar.exists():
        subprocess.run(["tar", "-C", str(d), "-cf", str(tar), "."], check=True)
    emu.adb("push", tar, "/data/local/tmp/fx.tar")
    emu.sh(f"run-as {PKG} sh -c 'rm -rf files shared_prefs cache/*; mkdir files; cd files; tar xf /data/local/tmp/fx.tar; "
           f"printf \"language = {c['lang']}\\n\" > port.cfg'")
    if plain:
        emu.sh(f"run-as {PKG} sh -c 'rm -f files/last_error.txt files/update_test.json; echo update_check = off >> files/port.cfg'")


def launch(emu):
    emu.sh(f"am start -W -n {ACTIVITY}", timeout=90)
    time.sleep(3.5)


def ensure_rotation(ui, emu, c):
    """A rotation locked while the portrait-only home screen is on top can be dropped: re-lock with the app in front."""
    want = 1 if c["land"] else 0
    for _ in range(4):
        W, H = ui.size()
        if (W > H) == c["land"]:
            return
        emu.sh(f"wm user-rotation lock {1 - want}")
        time.sleep(1.5)
        emu.sh(f"wm user-rotation lock {want}")
        time.sleep(2.5)
    if is_land(ui) != c["land"]:
        raise RuntimeError(f"could not set the orientation (landscape={c['land']})")


def close_dialog(ui, label):
    button = ui.dump().find(label, clickable=True)
    if button is None:
        ui.problem("dialog button missing", label)
        return
    ui.tap(button)
    for _ in range(10):
        if ui.dump().find(label, clickable=True) is None:
            return
        ui.wait(.5)
    ui.problem("dialog did not close", label)


def go(ui, st, tab):
    ui.xmin, ui.page = 0, None
    if not ui.tap_label(st[tab]):
        ui.problem("no destination", tab)


def is_land(ui):
    W, H = ui.size()
    return W > H


def open_page(ui, st, title):
    """The Settings page: a list row to push in portrait, the left pane's row in landscape."""
    if ui.page == title:
        return True
    ui.xmin = 0
    if is_land(ui):
        s = ui.dump()
        W, _ = ui.size()
        left = [n for n in s.nodes if n.scrollable and n.x1 < W * .6]
        region = (left[0].x0, left[0].y0, left[0].x1, left[0].y1) if left else None
        for swipe in (ui.swipe_up, ui.swipe_down):
            for _ in range(12):
                hit = [t for n in s.find_all(title) if (t := n.click_target()) and
                       t.x1 < W * .6 and t.h >= DP_MIN * ui.dp - 2]
                if hit:
                    ui.tap(hit[0])
                    ui.page = title
                    ui.xmin = left[0].x1 if left else hit[0].x1
                    return True
                if region is None:
                    break
                prev = s.position(region)
                swipe(.5, region)
                s = ui.dump()
                if s.position(region) == prev:
                    break
        ui.problem("unreachable", f"page '{title}'")
        return False
    s = ui.dump()
    arrow = s.find(st["back"], clickable=True)
    if arrow is not None:
        ui.tap(arrow)
    n = ui.scroll_to(title)
    if n is None:
        ui.problem("unreachable", f"page '{title}'")
        return False
    ui.tap(n)
    ui.page = title
    return True


def sections():
    """(title string name, keys) per section, from the launcher's one table."""
    src = (REPO / "android/app/src/main/java/org/th08/port/Sections.kt").read_text()
    out = []
    for part in src[src.index("val SECTIONS"):].split("Section(")[1:]:
        keys = part.split("listOf(", 1)[1].split(")", 1)[0]
        out.append((re.search(r"R\.string\.(\w+)", part)[1], re.findall(r'"([a-z_]+)"', keys)))
    return out


def check_no_play(ui, st, where):
    n = ui.dump().find(st["play"])
    if n is not None:
        ui.problem("Play outside Home", where)


def on_main(ui, st):
    """No overlay on top: another destination's navigation item is tappable (the selected one never is)."""
    xmin, ui.xmin = ui.xmin, 0
    try:
        return ui.dump().find(st["replays_title"], clickable=True) is not None
    finally:
        ui.xmin = xmin


def wait_closed(ui, st):
    """After Back on an overlay: wait until it is gone, so a slow system never gets a second Back."""
    for _ in range(10):
        if on_main(ui, st):
            return True
        ui.wait(.5)
    ui.problem("overlay did not close", str(ui.actions[-3:]))
    return False


def check_play(ui, st, where):
    if ui.dump().find(st["play"]) is None:
        ui.problem("Play not on screen", where)


def exercise_row(ui, st, e, lang, n):
    label = text_of(e, lang)["label"]
    kind = e["kind"]["type"]
    if n.click_target() is None:
        key, default = e["key"], e["default"]
        before = ui.value(key, default)
        other = next((v for v in e["kind"].get("choices", []) if v != before), None)

        def segment(value):
            tag = f"setting_{key}_{value}"
            return ui.scroll_to(match=lambda target: target.a.get("resource-id") == tag and
                                target.clickable and target.h >= DP_MIN * ui.dp - 2)

        seg = segment(other) if other is not None else None
        if seg is None:
            ui.problem("segment not found", label)
            return
        ui.tap(seg)
        if ui.value(key, default) != other:
            ui.problem("segment did not change the value", f"{key}: expected {other}")
        back = segment(before)
        if back is None:
            ui.problem("segment not found", f"{key}: restore {before}")
        else:
            ui.tap(back)
            if ui.value(key, default) != before:
                ui.problem("segment did not restore the value", key)
        return
    before = ui.cfg()
    x, y = n.x0 + min(n.w // 2, int(24 * ui.dp)), n.y0 + min(n.h // 2, int(24 * ui.dp))
    ui.actions.append(f"tap {e['key']} {x},{y}")
    ui.emu.sh(f"input tap {x} {y}")
    ui.wait(1.2)
    if kind == "bool":
        if ui.cfg() == before:
            ui.problem("switch did not change the value", label)
        ui.tap(n)
        if ui.cfg() != before:
            ui.problem("switch did not change back", label)
        return
    if ui.cfg() != before:
        ui.problem("opening a control changed its value", label)
    ui.shot(f"ctl_{e['key']}")
    if on_main(ui, st):
        ui.problem("control opened nothing", label)
        return
    ui.back()
    wait_closed(ui, st)


def slider_drag(ui):
    key = "volume_master"
    b = ui.scroll_to(match=lambda n: n.cls.endswith("SeekBar") and n.a.get("resource-id") == key and n.h >= 40 * ui.dp)
    if b is None:
        ui.problem("no fully visible slider", key)
        return
    before = ui.value(key)
    x0, x1 = b.x0 + b.w * 9 // 10, b.x0 + b.w // 2
    ui.actions.append(f"drag {key} {x0},{b.cy} to {x1},{b.cy}")
    ui.emu.sh(f"input swipe {x0} {b.cy} {x1} {b.cy} 500")
    for _ in range(16):
        after = ui.value(key)
        if after is not None and after != before:
            print(f"  {ui.actions[-1]}: {before or 'default'} -> {after}", flush=True)
            break
        ui.wait(.5)
    else:
        ui.problem("slider drag did not change the value", ui.actions[-1])
    ui.shot("slider_dragged")


def picker(ui, st):
    """Export through the system picker, then pick the zip for import; a miss is reported, not fatal."""
    open_page(ui, st, st["section_app"])
    n = ui.scroll_to(st["saves_export"])
    if n is None:
        ui.problem("unreachable", "export")
        return
    ui.foreign_ok = True
    ui.tap(n)
    ui.wait(3)
    ui.shot("picker_export")
    s = ui.dump()
    save = s.find("SAVE", "Save", clickable=True)
    if save is None:
        ui.problem("not exercised", "export: no SAVE button in the picker")
        ui.back()
        return
    ui.tap(save)
    ui.wait(3)
    s = ui.dump()
    replace = s.find("OK", clickable=True)
    if replace:
        ui.tap(replace)
        ui.wait(3)
    ui.shot("export_done")
    n = ui.scroll_to(st["saves_import"])
    if n:
        ui.tap(n)
        ui.wait(3)
        ui.shot("picker_import")
        ui.back()
    ui.foreign_ok = False


def walk_settings(ui, emu, c, full_controls, sc, st, lang, rows):
    secs = sections()
    where = {k: st[t] for t, keys in secs for k in keys}
    for e in rows:
        if e["key"] not in where:
            ui.problem("no Settings section", e["key"])
    rows = [e for e in rows if e["key"] in where]
    seen = set()
    app = st["section_app"]
    open_page(ui, st, app)
    n = ui.scroll_to(st["version"])
    if n is None:
        ui.problem("unreachable", "version line")
    else:
        ui.tap(n)
    ui.page = None
    for i, (t, _) in enumerate(secs):
        if open_page(ui, st, st[t]):
            got, _ = ui.scroll_all(f"settings_{t}", .5, restore=False)
            seen.update(line for label in got for line in label.splitlines())
    for e in rows:
        if text_of(e, lang)["label"] not in seen:
            ui.problem("unreachable", f"control '{e['key']}'")
    if not full_controls:
        return
    by_key = {e["key"]: e for e in rows}
    for key in where:
        e = by_key.get(key)
        if e is None or e["audience"] == "dev":
            continue
        if not open_page(ui, st, where[e["key"]]):
            continue
        n = ui.scroll_to(text_of(e, lang)["label"], clickable=False)
        if n is None:
            ui.problem("unreachable", f"control '{e['key']}'")
            continue
        exercise_row(ui, st, e, lang, n)
    open_page(ui, st, where["volume_master"])
    slider_drag(ui)
    open_page(ui, st, where["language"])
    info = ui.dump().find(st["about_setting"], clickable=True)
    if info:
        ui.tap(info)
        ui.shot("info")
        rotate(ui, emu, c, "info_dialog", st["ok"])
        close_dialog(ui, st["ok"])
    if ui.tap_label(st["more"]):
        ui.tap_label(st["reset_all"])
        ui.shot("reset_confirm")
        ui.back()
        wait_closed(ui, st)
    picker(ui, st)


def stats_tab(ui, label):
    s = ui.dump()
    for reverse in (False, True):
        for _ in range(4):
            target = s.find(label)
            while target and not target.clickable and target.a.get("selected") != "true":
                target = target.parent
            if target and target.w >= DP_MIN * ui.dp - 2 and target.h >= DP_MIN * ui.dp - 2:
                return target
            strip = next((n for n in s.nodes if n.scrollable and n.w > n.h * 3 and n.h < 90 * ui.dp), None)
            if strip is None:
                return None
            inset = strip.w // 6
            x0, x1 = strip.x1 - inset, strip.x0 + inset
            if reverse:
                x0, x1 = x1, x0
            ui.emu.sh(f"input swipe {x0} {strip.cy} {x1} {strip.cy} 450")
            ui.wait(.6)
            prev = s.position()
            s = ui.dump()
            if s.position() == prev:
                break
    return None


def walk_stats(ui, c, full_controls, st):
    ui.wait(1.5)
    labels = ["stats_tab_overview", "stats_scores", "stats_tab_cards", "stats_tab_history"]
    if not c["imported"]:
        ui.shot("stats_empty")
        return
    for k in labels:
        tab = stats_tab(ui, st[k])
        if tab is None:
            ui.problem("unreachable", f"stats tab {k}")
            continue
        if tab.a.get("selected") != "true":
            ui.tap(tab)
        ui.wait(.8)
        if k == "stats_tab_cards":
            n = ui.scroll_to(st["stats_cards_all"])
            if n is None:
                ui.problem("unreachable", "show cards never attempted")
            else:
                ui.tap(n)
                ui.shot("stats_cards_all")
                ui.tap(ui.scroll_to(st["stats_cards_all"]) or n)
        ui.scroll_all(k, .5, max_swipes=40 if full_controls else 6, restore=False)


def walk(ui, emu, c, full_controls, sc):
    st, lang = strings(c["lang"]), c["lang"]
    rows = [e for e in sc["entries"] if "android" in e["platforms"]]
    ui.shot("home")
    check_play(ui, st, "home")
    if not c["imported"]:
        ui.tap_label(st["play"])
        s = ui.dump()
        if s.find(st["play_need_data"]) is None:
            ui.problem("no message for blocked Play", "missing data")
        ui.shot("play_blocked", s)
    elif full_controls:
        n = ui.dump().find(st["update_install"], clickable=True)
        if n:
            ui.tap(n)
            ui.wait(4)
            ui.shot("update_failed")
    go(ui, st, "nav_settings")
    check_no_play(ui, st, "settings")
    walk_settings(ui, emu, c, full_controls, sc, st, lang, rows)
    go(ui, st, "replays_title")
    check_no_play(ui, st, "replays")
    ui.scroll_all("replays", .5, want=["th8_damaged.rpy"], restore=full_controls)
    if full_controls:
        s = ui.dump()
        more = sorted(s.find_all(st["more"]), key=lambda n: n.y0)
        if len(more) > 1:
            ui.tap(more[1])
            ui.shot("replay_menu")
            if ui.tap_label(st["replays_delete"]):
                ui.shot("replay_delete")
                rotate(ui, emu, c, "replay_delete", st["cancel"])
                close_dialog(ui, st["cancel"])
        rotate(ui, emu, c, "replays", st["replays_sort_date"])
    go(ui, st, "stats_title")
    check_no_play(ui, st, "stats")
    walk_stats(ui, c, full_controls, st)


def walk_plain(ui, emu, c):
    """What a player sees: no error card, no update card; imported combos also with no runs recorded."""
    st = strings(c["lang"])
    def plain_home(name, has_runs):
        ui.shot(name)
        s = ui.dump()
        p = s.find(st["play"])
        if p is None or p.h < DP_MIN * ui.dp - 2:
            ui.problem("Play not in the first screen", name)
        if not s.find("Imperishable Night") or not s.find("東方永夜抄"):
            ui.problem("Home title missing", name)
        has_summary = any(st["home_best"] in n.text.splitlines() for n in s.nodes)
        if has_summary != has_runs:
            ui.problem("incorrect Home summary", f"{name}: expected summary={has_runs}")
        for k in ("last_failed", "update_install", "update_notes"):
            if s.find(st[k]) is not None:
                ui.problem("card in the no-fixture state", f"{name}: {k}")
    plain_home("home_plain", c["imported"])
    if c["imported"]:
        emu.sh(f"am force-stop {PKG}")
        emu.sh(f"run-as {PKG} rm -f files/stats.jsonl files/score.dat")
        launch(emu)
        ensure_rotation(ui, emu, c)
        plain_home("home_fresh", False)


def rotate(ui, emu, c, name, keep):
    before = ui.dump().rotation
    if before not in ((1, 3) if c["land"] else (0, 2)):
        raise RuntimeError(f"{name}: unexpected starting rotation {before}")
    rotated = c | {"land": not c["land"]}
    emu.sh(f"wm user-rotation lock {int(rotated['land'])}")
    ensure_rotation(ui, emu, rotated)
    xmin, ui.xmin = ui.xmin, 0
    try:
        s = ui.dump()
        if s.rotation not in ((1, 3) if rotated["land"] else (0, 2)):
            raise RuntimeError(f"{name}: hierarchy did not rotate from {before}, got {s.rotation}")
        ui.shot(f"{name}_rotated", s)
        if s.find(keep) is None:
            ui.problem("state lost on rotation", f"{name}: '{keep}' gone")
    finally:
        ui.xmin = xmin
        emu.sh(f"wm user-rotation lock {int(c['land'])}")
        ensure_rotation(ui, emu, c)


def sheet(shots, out, title):
    from PIL import Image, ImageDraw
    if not shots:
        return
    thumbs = []
    for p in shots:
        im = Image.open(p).convert("RGB")
        im.thumbnail((360, 360))
        thumbs.append((p.stem, im))
    cols = min(6, len(thumbs))
    cw, ch = 372, 392
    rows = (len(thumbs) + cols - 1) // cols
    W = Image.new("RGB", (cols * cw + 12, rows * ch + 40), (32, 32, 36))
    d = ImageDraw.Draw(W)
    d.text((12, 12), title, fill=(240, 240, 240))
    for i, (name, im) in enumerate(thumbs):
        x, y = 12 + (i % cols) * cw, 40 + (i // cols) * ch
        W.paste(im, (x, y))
        d.text((x, y + im.height + 4), name, fill=(200, 200, 200))
    W.save(out)


def matrix(mode):
    if mode == "smoke":
        return [dict(land=True, lang="ru", dark=False, font="1.5", cutout=True, imported=True, full=True)]
    if mode == "audit":
        return [dict(land=l, lang=g, font=f, cutout=k, dark=d, imported=m, full=u) for l, g, f, k, d, m, u in [
            (True, "en", "1.0", False, False, True, True), (False, "en", "1.0", False, True, False, False),
            (True, "ru", "1.5", True, False, True, True), (False, "ru", "1.5", True, True, True, False),
            (True, "ja", "1.5", True, True, False, False), (False, "ja", "1.0", False, False, True, False)]]
    out = []
    for i, (land, lang, font, cutout) in enumerate(itertools.product([False, True], LANGS, ["1.0", "1.5"], [False, True])):
        out.append(dict(land=land, lang=lang, font=font, cutout=cutout, dark=bool(i % 2), imported=i % 3 != 2,
                        full=(land, lang, font, cutout) in FULL))
    return out


def run_combo(emu, tmp, d, c, sc):
    configure(emu, c)
    install_fx(emu, tmp, c, plain=True)
    launch(emu)
    ui = Ui(emu, d, c)
    try:
        ensure_rotation(ui, emu, c)
        walk_plain(ui, emu, c)
        emu.sh(f"am force-stop {PKG}")
        install_fx(emu, tmp, c)
        launch(emu)
        ensure_rotation(ui, emu, c)
        walk(ui, emu, c, c["full"], sc)
    except LeftApp as e:
        ui.problem("left the app", str(e))
        log = emu.adb("logcat", "-d", "-t", "60", "-s", "ActivityTaskManager:I", "WindowManager:W", check=False)
        print(log.decode(errors="replace")[-3000:], flush=True)
    except EmulatorGone:
        raise
    except Exception as e:
        ui.problem("driver error", f"{e!r}; last actions: {ui.actions[-8:]}")
    return ui


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--apk", default=str(REPO / "target/android/th08-debug.apk"))
    p.add_argument("--out", required=True)
    p.add_argument("--port", type=int, default=os.environ.get("QEMU_PORT"), required="QEMU_PORT" not in os.environ, help="emulator console port (default: $QEMU_PORT of the emu job)")
    p.add_argument("--matrix", choices=["smoke", "audit", "full"], default="full")
    p.add_argument("--only", help="substring filter on the combo name")
    p.add_argument("--no-boot", action="store_true", help="use a running emulator")
    a = p.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    tmp = Path(tempfile.mkdtemp(prefix="ui_matrix", dir=out))
    emu = Emulator(a.port)
    results, code, selected = [], 0, 0
    try:
        if not a.no_boot:
            emu.boot(out / "emulator.log")
        emu.adb("install", "-r", "-d", a.apk, timeout=300)
        print(f"{emu.serial}, Android API {emu.sh('getprop ro.build.version.sdk')}", flush=True)
        sc = schema(tmp)
        for c in matrix(a.matrix):
            name = f"{'land' if c['land'] else 'port'}_{c['lang']}_f{c['font']}_{'cut' if c['cutout'] else 'nocut'}_{'dark' if c['dark'] else 'light'}_{'imported' if c['imported'] else 'missing'}"
            if a.only and a.only not in name:
                continue
            selected += 1
            d = out / name
            d.mkdir(exist_ok=True)
            print(f"running {name}", flush=True)
            t = time.time()
            ui = None
            for attempt in range(2):
                try:
                    ui = run_combo(emu, tmp, d, c, sc)
                    break
                except EmulatorGone as e:
                    print(f"{name}: emulator disconnected on attempt {attempt + 1}: {e}", flush=True)
                    if a.no_boot or attempt == 1:
                        results.append({"combo": c, "kind": "emulator gone", "detail": str(e)})
                        break
                    emu.kill()
                    emu.boot(out / f"emulator_retry_{name}.log")
                    emu.adb("install", "-r", "-d", a.apk, timeout=300)
            if ui is None:
                break
            sheet(ui.shots, out / f"{name}.jpg", name)
            print(f"{name}: {len(ui.problems)} problems, {len(ui.shots)} shots, {time.time() - t:.0f}s", flush=True)
            results += ui.problems
            try:
                logcat = emu.adb("logcat", "-d", "-b", "crash", check=False).decode(errors="replace")
            except subprocess.TimeoutExpired:
                logcat = ""
                results.append({"combo": c, "kind": "driver error", "detail": "adb logcat timed out"})
            if PKG in logcat:
                print("  CRASH\n" + logcat[-1500:], flush=True)
                results.append({"combo": c, "kind": "crash", "detail": name})
                emu.adb("logcat", "-c", "-b", "crash", check=False)
        if selected == 0:
            results.append({"kind": "driver error", "detail": f"no combinations matched {a.only!r}"})
        (out / "problems.json").write_text(json.dumps(results, indent=1, ensure_ascii=False))
        code = 1 if results else 0
        print(f"total problems: {len(results)}")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
        if not a.no_boot:
            emu.kill()
    sys.exit(code)


if __name__ == "__main__":
    main()
