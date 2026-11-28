//! Platform side of `host::Host`: save storage, clocks, keyboard / joystick input and the tools' scripted host.

// A desktop window this many times 640×480 (in OS points) shows the UI at the OS scale; bigger windows grow it.
const DESKTOP_FIT: f32 = 1.75;
const DESKTOP_MAX_GROW: f32 = 1.5;

// Window px per point for a `sw`×`sh` px area. Touch screens: the display density (dp) or the 640×480 fit when
// bigger. Desktop: the OS scale, growing with the window up to 1.5×, shrinking only for windows under 640×480 pt.
pub(crate) fn ui_scale(sw: f32, sh: f32, density: f32, touch: bool) -> f32 {
    let fit = (sw / 640.0).min(sh / 480.0);
    if touch {
        return fit.max(0.5).max(density);
    }
    let grow = (fit / (DESKTOP_FIT * density)).clamp(1.0, DESKTOP_MAX_GROW);
    (density * grow).min(fit).max(0.5)
}

pub mod back;
pub mod framerate;
pub mod gamepad;
pub mod gestures;
pub mod hitbox;
pub mod keymap;
pub mod overlay;
pub mod padmap;
pub mod portmenu;
pub mod quittitle;
pub mod safearea;
pub mod screenshot;
pub mod touch;
pub mod touchedit;
pub mod transition;

use th08_core::host::{Host, LocalTime, MAX_PLAYERS, RawInput, Words};
#[cfg(test)]
use th08_core::input::*;
use winit::keyboard::KeyCode;

// Word bits of key `k` under the original table.
#[cfg(test)]
pub fn map_key(k: KeyCode) -> u16 {
    keymap::KeyMap::default()
        .table()
        .iter()
        .find(|e| e.0 == k)
        .map_or(0, |e| e.1)
}

// The keyboard device over a key table (`keymap.rs`; default = the original DIK table): held keys (bit i = table[i]
// down); each held key ORs its bits into the word.
#[derive(Clone, Debug)]
pub struct Keyboard {
    table: std::sync::Arc<[(KeyCode, u16)]>,
    keys: u64,
    // The keyboard read fails. Port: winit has no device read, so focus loss stands in for a failing
    // GetDeviceState (keys released).
    failed: bool,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new(&keymap::KeyMap::default())
    }
}

impl Keyboard {
    pub fn new(map: &keymap::KeyMap) -> Self {
        let mut t = map.table();
        t.truncate(64);
        Self {
            table: t.into(),
            keys: 0,
            failed: false,
        }
    }

    pub fn key(&mut self, k: KeyCode, down: bool) {
        let Some(i) = self.table.iter().position(|e| e.0 == k) else {
            return;
        };
        if down {
            self.keys |= 1 << i;
        } else {
            self.keys &= !(1 << i);
        }
    }

    pub fn set_focus(&mut self, focused: bool) {
        self.failed = !focused;
        if !focused {
            self.keys = 0;
        }
    }

    // A failed GetDeviceState zeroes the word, so the poll returns the joystick bits only (0x43DD3C).
    pub fn word(&self) -> u16 {
        if self.failed {
            return 0;
        }
        self.table
            .iter()
            .enumerate()
            .filter(|(i, _)| self.keys >> i & 1 != 0)
            .fold(0, |w, (_, e)| w | e.1)
    }
}

pub use touch::TouchSource;

// App-side input mux: per poll, `keys[p]` = the OR of the device words, as Input_Poll ORs keyboard and joystick
// bits. Gamepads that report buttons as keys (Android) plug in here as further sources; the gilrs pad state goes to
// core via `RawInput::pads`, which maps it with cfg / ShotSlow.
#[derive(Clone, Debug, Default)]
pub struct InputMux {
    pub keyboard: Keyboard,
    pub touch: TouchSource,
}

impl InputMux {
    // Focus loss stands in for a failing device read on every source (see `Keyboard::failed`).
    pub fn set_focus(&mut self, focused: bool) {
        self.keyboard.set_focus(focused);
        self.touch.set_focus(focused);
    }

    // One Input_Poll (touch pulses advance per poll). Vanilla th08 is single-player: player 1's word
    // stays 0.
    pub fn poll(&mut self) -> Words {
        let mut w = [0; MAX_PLAYERS];
        w[0] = self.keyboard.word() | self.touch.poll();
        w
    }
}

// Save storage (the original writes next to th08.exe): never the game directory.
// Native: `save_dir`, None = no saves. Web: localStorage (hex).
#[derive(Clone, Debug, Default)]
pub struct Storage {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    save_dir: Option<std::path::PathBuf>,
}

impl Storage {
    pub fn new(save_dir: Option<std::path::PathBuf>) -> Self {
        Self { save_dir }
    }

    // Tools/tests: a private save directory.
    pub fn set_save_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.save_dir = dir;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Storage {
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.save_dir.as_ref()?.join(name)).ok()
    }

    pub fn write(&self, name: &str, data: &[u8]) {
        let Some(dir) = &self.save_dir else { return };
        let path = dir.join(name);
        if let Err(e) = write_atomic(&path, data) {
            log::warn!("{}: {e}", path.display());
            crate::crashlog::save_failed(name, &e.to_string());
        }
    }

    // Result state 12 creates the directory `replay`; web storage has no directories.
    pub fn mkdir(&self, name: &str) {
        if let Some(dir) = &self.save_dir
            && let Err(e) = std::fs::create_dir_all(dir.join(name))
        {
            log::warn!("{}: {e}", dir.join(name).display());
        }
    }

    pub fn list(&self, prefix: &str) -> Vec<String> {
        let Some(dir) = &self.save_dir else {
            return Vec::new();
        };
        let (sub, file) = prefix.rsplit_once('/').unwrap_or(("", prefix));
        let Ok(rd) = std::fs::read_dir(dir.join(sub)) else {
            return Vec::new();
        };
        rd.filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with(file) && !n.ends_with(".tmp"))
            .map(|n| {
                if sub.is_empty() {
                    n
                } else {
                    format!("{sub}/{n}")
                }
            })
            .collect()
    }
}

// Writes `path` through `<name>.tmp` in the same dir and a rename, so a crash or a full disk leaves the old file.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    write_atomic_with(path, |f| std::io::Write::write_all(f, data))
}

#[cfg(not(target_arch = "wasm32"))]
fn write_atomic_with(
    path: &std::path::Path,
    fill: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
    if let Some(d) = dir {
        std::fs::create_dir_all(d)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let res = std::fs::File::create(&tmp).and_then(|mut f| {
        fill(&mut f)?;
        f.sync_all()
    });
    let res = res.and_then(|()| std::fs::rename(&tmp, path));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return res;
    }
    #[cfg(unix)]
    if let Some(d) = dir {
        let _ = std::fs::File::open(d).and_then(|f| f.sync_all());
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

#[cfg(target_arch = "wasm32")]
impl Storage {
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let s = local_storage()?.get_item(&format!("th08:{name}")).ok()??;
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok())
            .collect()
    }

    pub fn write(&self, name: &str, data: &[u8]) {
        if let Err(e) = self.try_write(name, data) {
            log::warn!("{e}");
            crate::crashlog::save_failed(name, &e);
        }
    }

    pub fn try_write(&self, name: &str, data: &[u8]) -> Result<(), String> {
        use std::fmt::Write;
        let mut s = String::with_capacity(data.len() * 2);
        for b in data {
            let _ = write!(s, "{b:02x}");
        }
        local_storage()
            .ok_or("no localStorage")?
            .set_item(&format!("th08:{name}"), &s)
            .map_err(|_| format!("localStorage: {name} not saved (storage full?)"))
    }

    pub fn mkdir(&self, _: &str) {}

    pub fn list(&self, prefix: &str) -> Vec<String> {
        let Some(ls) = local_storage() else {
            return Vec::new();
        };
        let n = ls.length().unwrap_or(0);
        (0..n)
            .filter_map(|i| ls.key(i).ok()?)
            .filter_map(|k| k.strip_prefix("th08:").map(str::to_string))
            .filter(|k| k.starts_with(prefix))
            .collect()
    }
}

// Wall clock and monotonic clock of the platform (web_time / js Date on the web). While the replay transport is off
// 1× (paused, slow, fast) `ticks_ms` is virtual: 1000/60 ms per logic frame, so the game's timings stay as at 1×.
#[derive(Clone, Debug)]
pub struct Clock {
    epoch: web_time::Instant,
    // Added to the real reading, so leaving virtual time carries on from the virtual value.
    shift_ms: i64,
    // Virtual time: (ms at its start, logic frames since).
    virt: Option<(u64, u64)>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            epoch: web_time::Instant::now(),
            shift_ms: 0,
            virt: None,
        }
    }
}

impl Clock {
    #[cfg_attr(
        target_arch = "wasm32",
        expect(clippy::cast_sign_loss, reason = "Date.now() is ≥ 0")
    )]
    pub fn boot_ms(&self) -> u32 {
        #[cfg(not(target_arch = "wasm32"))]
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        #[cfg(target_arch = "wasm32")]
        let ms = js_sys::Date::now() as u64;
        ms as u32
    }

    fn real_ms(&self) -> u64 {
        (self.epoch.elapsed().as_millis() as i64 + self.shift_ms)
            .max(0)
            .cast_unsigned()
    }

    pub fn ticks_ms(&self) -> u64 {
        match self.virt {
            Some((start, frames)) => start + frames * 50 / 3,
            None => self.real_ms(),
        }
    }

    pub fn set_virtual(&mut self, on: bool) {
        match (on, self.virt) {
            (true, None) => self.virt = Some((self.real_ms(), 0)),
            (false, Some(_)) => {
                let v = self.ticks_ms();
                self.virt = None;
                self.shift_ms += v.cast_signed() - self.real_ms().cast_signed();
            }
            _ => {}
        }
    }

    // One logic frame ran (virtual time only).
    pub fn frame(&mut self) {
        if let Some((_, n)) = &mut self.virt {
            *n += 1;
        }
    }

    pub fn local_time(&self) -> LocalTime {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use chrono::{Datelike, Timelike};
            let t = chrono::Local::now();
            LocalTime {
                year: t.year(),
                month: t.month(),
                day: t.day(),
                hour: t.hour(),
                minute: t.minute(),
                second: t.second(),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            // The JS Date getters are local time.
            let d = js_sys::Date::new_0();
            LocalTime {
                year: d.get_full_year().cast_signed(),
                month: d.get_month() + 1,
                day: d.get_date(),
                hour: d.get_hours(),
                minute: d.get_minutes(),
                second: d.get_seconds(),
            }
        }
    }
}

// Debug path reads (`TH08_REPLAY`, `TH08_INPUT`): a file from disk natively, else the save storage.
fn read_path(storage: &Storage, path: &str) -> Option<Vec<u8>> {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(b) = std::fs::read(path) {
        return Some(b);
    }
    storage.read(path)
}

// The game window's host: the input mux (fed by the event loop), the first gilrs gamepad, platform storage.
#[derive(Default)]
pub struct AppHost {
    pub input: InputMux,
    pub joystick: crate::joystick::Joystick,
    pub storage: Storage,
    pub clock: Clock,
    // Practice slow motion was used: score.dat, score.txt and replays are dropped for the rest of the session (the
    // score data in memory keeps the slowed run's records).
    pub no_score_saves: bool,
}

// Files a slowed practice run must not reach.
fn is_score_file(name: &str) -> bool {
    name == "score.dat" || name == "score.txt" || name.starts_with("replay/")
}

impl AppHost {
    pub fn new(
        storage: Storage,
        touch: touch::TouchConfig,
        keys: &keymap::KeyMap,
        pads: &padmap::PadMap,
    ) -> Self {
        let mut joystick = crate::joystick::Joystick::new();
        joystick.map = pads.clone();
        Self {
            joystick,
            input: InputMux {
                keyboard: Keyboard::new(keys),
                touch: TouchSource::new(touch),
            },
            storage,
            ..Default::default()
        }
    }
}

impl Host for AppHost {
    fn poll_input(&mut self) -> RawInput {
        let mut r = RawInput {
            keys: self.input.poll(),
            ..Default::default()
        };
        // Port-mapped pad bits count while the window is unfocused, like the original's background joystick.
        let (pad, word) = self.joystick.poll();
        r.pads[0] = pad;
        r.keys[0] |= word;
        r
    }
    fn boot_clock_ms(&mut self) -> u32 {
        self.clock.boot_ms()
    }
    fn ticks_ms(&mut self) -> u64 {
        self.clock.ticks_ms()
    }
    fn local_time(&mut self) -> LocalTime {
        self.clock.local_time()
    }
    fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        self.storage.read(name)
    }
    fn write(&mut self, name: &str, data: &[u8]) {
        if self.no_score_saves && is_score_file(name) {
            log::info!("{name}: not written (slow motion was used)");
            return;
        }
        self.storage.write(name, data);
    }
    fn mkdir(&mut self, name: &str) {
        self.storage.mkdir(name);
    }
    fn list(&mut self, prefix: &str) -> Vec<String> {
        self.storage.list(prefix)
    }
    fn read_path(&mut self, path: &str) -> Option<Vec<u8>> {
        read_path(&self.storage, path)
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

// Tools and tests: no devices. Each poll answers `keys`, or with recorded polls (session polls.txt) the value of poll
// index `cursor`, then advances it (one poll per calc pass, so a restarted pass reads the next index).
#[derive(Clone, Debug, Default)]
pub struct ToolHost {
    pub storage: Storage,
    pub clock: Clock,
    pub keys: Words,
    pub polls: Option<std::sync::Arc<[u16]>>,
    // Poll index of the next poll; negative = boot frames before the first menu frame, which never poll (0).
    pub cursor: i64,
    // Port-only: a fixed `localtime` answer (session replays: the recording time), so dated saves draw the same any day.
    pub fixed_time: Option<LocalTime>,
}

impl ToolHost {
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            ..Default::default()
        }
    }

    // Recorded Input_Poll return of poll `poll` (polls.txt `S`/`I` rows); 0 outside the recording.
    pub fn recorded(&self, poll: i64) -> u16 {
        let Some(p) = &self.polls else { return 0 };
        usize::try_from(poll)
            .ok()
            .and_then(|i| p.get(i).copied())
            .unwrap_or(0)
    }
}

impl Host for ToolHost {
    fn poll_input(&mut self) -> RawInput {
        let mut keys = self.keys;
        if self.polls.is_some() {
            keys = [0; MAX_PLAYERS];
            keys[0] = self.recorded(self.cursor);
            self.cursor += 1;
        }
        RawInput {
            keys,
            ..Default::default()
        }
    }
    fn boot_clock_ms(&mut self) -> u32 {
        self.clock.boot_ms()
    }
    fn ticks_ms(&mut self) -> u64 {
        self.clock.ticks_ms()
    }
    fn local_time(&mut self) -> LocalTime {
        self.fixed_time.unwrap_or_else(|| self.clock.local_time())
    }
    fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        self.storage.read(name)
    }
    fn write(&mut self, name: &str, data: &[u8]) {
        self.storage.write(name, data);
    }
    fn mkdir(&mut self, name: &str) {
        self.storage.mkdir(name);
    }
    fn list(&mut self, prefix: &str) -> Vec<String> {
        self.storage.list(prefix)
    }
    fn read_path(&mut self, path: &str) -> Option<Vec<u8>> {
        read_path(&self.storage, path)
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

// Tools and tests: the `ToolHost` of a context loaded with `Settings::tool_host`.
pub fn tool_host(ctx: &mut th08_core::game::Ctx) -> &mut ToolHost {
    ctx.host_as().expect("not a ToolHost")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale() {
        assert_eq!(ui_scale(1120.0, 840.0, 1.0, false), 1.0);
        assert!((ui_scale(1280.0, 960.0, 1.0, false) - 2.0 / 1.75).abs() < 1e-4);
        assert!((ui_scale(2000.0, 1200.0, 1.0, false) - 2.5 / 1.75).abs() < 1e-4);
        assert_eq!(ui_scale(3840.0, 2160.0, 1.0, false), 1.5);
        assert!((ui_scale(3840.0, 2160.0, 2.0, false) - 2.0 * 4.5 / 3.5).abs() < 1e-4);
        assert_eq!(ui_scale(640.0, 480.0, 1.0, false), 1.0);
        assert_eq!(ui_scale(400.0, 300.0, 1.0, false), 0.625);
        assert_eq!(ui_scale(2400.0, 1080.0, 2.625, true), 2.625);
        assert_eq!(ui_scale(2560.0, 1600.0, 2.0, true), 1600.0 / 480.0);
    }

    // Virtual time: 1000/60 ms per logic frame from where real time stood; back to real time without a jump back.
    #[test]
    fn virtual_clock() {
        let mut c = Clock::default();
        c.frame();
        let t = c.ticks_ms();
        c.set_virtual(true);
        let start = c.ticks_ms();
        assert!(start >= t);
        for _ in 0..60 {
            c.frame();
        }
        assert_eq!(c.ticks_ms(), start + 1000);
        c.set_virtual(false);
        assert!(c.ticks_ms() >= start + 1000);
        assert!(c.ticks_ms() < start + 1100);
    }

    // DIK table: keypad directions and diagonals, both Shift/Ctrl, Home/P; keypad Enter unmapped.
    #[test]
    fn key_table() {
        assert_eq!(map_key(KeyCode::Numpad8), UP);
        assert_eq!(map_key(KeyCode::Numpad3), DOWN | RIGHT);
        assert_eq!(map_key(KeyCode::Numpad7), 0x50);
        assert_eq!(map_key(KeyCode::Numpad9), 0x90);
        assert_eq!(map_key(KeyCode::Numpad1), 0x60);
        assert_eq!(map_key(KeyCode::Numpad3), 0xA0);
        assert_eq!(map_key(KeyCode::NumpadEnter), 0);
        assert_eq!(map_key(KeyCode::Enter), ENTER);
        let mut k = Keyboard::default();
        k.key(KeyCode::Numpad7, true);
        k.key(KeyCode::ArrowUp, true);
        k.key(KeyCode::Numpad7, false);
        assert_eq!(k.word(), UP);
        k.key(KeyCode::KeyP, true);
        k.key(KeyCode::Home, true);
        k.key(KeyCode::Home, false);
        assert_eq!(k.word(), UP | KEY_HOME);
    }

    // A remapped keyboard: WASD moves, the old keys of a rebound input go quiet, an unbound input sends nothing.
    #[test]
    fn remapped_keyboard() {
        let mut map = keymap::KeyMap::default();
        map.set(0, "KeyW").unwrap();
        map.set(4, "KeyJ,KeyZ").unwrap();
        map.set(5, "none").unwrap();
        let mut k = Keyboard::new(&map);
        k.key(KeyCode::ArrowUp, true);
        k.key(KeyCode::KeyX, true);
        assert_eq!(k.word(), 0);
        k.key(KeyCode::KeyW, true);
        assert_eq!(k.word(), UP);
        k.key(KeyCode::KeyW, false);
        k.key(KeyCode::KeyJ, true);
        assert_eq!(k.word(), SHOT);
        k.key(KeyCode::Numpad7, true);
        assert_eq!(k.word(), SHOT | UP | LEFT);
    }

    // A failed keyboard read gives the joystick bits only; focus loss releases the keys.
    #[test]
    fn failed_read() {
        let mut k = Keyboard::default();
        k.key(KeyCode::KeyX, true);
        k.set_focus(false);
        assert_eq!(k.word(), 0);
        k.set_focus(true);
        assert_eq!(k.word(), 0);
        k.key(KeyCode::KeyX, true);
        assert_eq!(k.word(), BOMB);
    }

    // The mux ORs the sources into player 0's word; focus loss clears them all.
    #[test]
    fn mux_words() {
        let mut m = InputMux::default();
        m.keyboard.key(KeyCode::KeyZ, true);
        m.keyboard.key(KeyCode::ArrowLeft, true);
        assert_eq!(m.poll(), [SHOT | LEFT, 0]);
        m.set_focus(false);
        assert_eq!(m.poll(), [0, 0]);
    }

    #[test]
    fn atomic_write_failure_keeps_old_file() {
        let dir = std::env::temp_dir().join(format!("th08-atomic-{}", std::process::id()));
        let path = dir.join("score.dat");
        write_atomic(&path, b"old").unwrap();
        let err = write_atomic_with(&path, |f| {
            std::io::Write::write_all(f, b"ne")?;
            Err(std::io::Error::other("disk full"))
        });
        assert!(err.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert!(!dir.join("score.dat.tmp").exists());
        write_atomic(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let st = Storage::new(Some(dir.clone()));
        std::fs::write(dir.join("score.dat.tmp"), b"x").unwrap();
        assert_eq!(st.list("score"), ["score.dat"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn slowed_session_keeps_no_scores() {
        let dir = std::env::temp_dir().join(format!("th08-noscore-{}", std::process::id()));
        let mut h = AppHost {
            storage: Storage::new(Some(dir.clone())),
            no_score_saves: true,
            ..Default::default()
        };
        h.mkdir("replay");
        for f in ["score.dat", "score.txt", "replay/th8_01.rpy", "th08.cfg"] {
            h.write(f, b"x");
        }
        assert!(h.read("score.dat").is_none() && h.read("score.txt").is_none());
        assert!(h.read("replay/th8_01.rpy").is_none());
        assert_eq!(h.read("th08.cfg").as_deref(), Some(&b"x"[..]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A restarted pass polls again and reads the next recorded index.
    #[test]
    fn recorded_polls() {
        let mut h = ToolHost {
            polls: Some(vec![1, 2, 3].into()),
            cursor: -1,
            ..Default::default()
        };
        let p: Vec<u16> = (0..5).map(|_| h.poll_input().keys[0]).collect();
        assert_eq!(p, [0, 1, 2, 3, 0]);
    }
}
