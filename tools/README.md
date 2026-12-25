# Tools

For the check a change needs, use `tools/check_level`, explained in [CONTRIBUTING.md](../CONTRIBUTING.md#checks).

**Who:** *all* = any contributor; *data* = needs your own game files (`TH08_DIR`); *maintainer* = the maintainer's
worktree workflow or local replay sets in `packaging/local/local.env`.

## Scripts (`tools/`)

| Tool | Who | What |
|---|---|---|
| `check_level [BASE [TIP]]` | all | Plan docs, targeted, version, light, full or batch checks and extra UI, Android, emulator, pixel and dependency requirements |
| `check --quick [STEP…]` | all | Run focused checks on working changes without publishing a stamp |
| `doc_links BASE [TIP]` | all | Verify new relative Markdown links |
| `version_check BASE` | all | Check release metadata, version handling tests and Android versionCode against earlier tags |
| `spec_refs.py` | all (CI) | every `NN §x.y` citation in the code points at an existing spec heading |
| `core_deps` | all (CI) | th08-core / th08-out have no window, GPU, audio or CLI crates among their dependencies |
| `emit_rule` | all (CI) | th08-core logic outside `src/emit/` never names the emit side |
| `doc_pointers` | all (CI) | no pointers to plan documents (`ARCH_*`, `docs/arch/…`) in code and build files |
| `android_check` | all (CI) | `cargo check` of the workspace libs for aarch64-linux-android (skips without the target / NDK) |
| `fmath_xplat/run.sh` | all (CI) | `fmath` bit for bit on wasm32 (node) and aarch64 (qemu) against x86_64 |
| `lint_subset` | all | per-file counts of the `[workspace.lints.clippy]` subset |
| `offscreen CMD…` | all | runs a windowed binary under xvfb with Wayland hidden, with a throwaway config dir |
| `wine_headless CMD…` | all | wine with no window on your display; use a throwaway `WINEPREFIX` |
| `i18n_font_subset` | all | rebuilds the web launcher's CJK font subset after editing `i18n/ja.toml`; `--merge` is the git merge driver for it |
| `arch_check freeze\|run DIR` | data | port-vs-port regression check: builds, lints, tests, replays every session / demo / pilot replay and compares traces and draw hashes with a reference |
| `xplat_replays [OUT]` | data | plays `xplat_replays.list` with `th08-replay` on x86_64, aarch64, wasm32-wasip1 and windows-gnu and compares the per-row hashes |
| `batch_run SET OUT` | data + replay sets | one replay set (`$TH08_EXT_REPLAYS/SET`) against `batch/SET.identical` |
| `android/cargo_android.sh` | all | `libth08.so` per ABI with the NDK (used by the Gradle build) |
| `android/run_debug.sh` | all | debug APK on an emulator: build, install, run, screenshot |
| `android/jvm_check` | all | Run Android JVM tests under the worktree Gradle lock |
| `android/import_check [OUT]` | Android emulator | Exercise the file picker with a synthetic ZIP and wrong-version archive, without game files |
| `android/menu_check [OUT]` | data | Exercise in-game Scene transitions on a headless Android emulator |
| `android/ui_matrix.py` | all | Android launcher on an emulator with real gestures across orientation, language, theme, font scale and cut-out; reachability, value-guard and layout checks, contact sheets (`--port`, default `$QEMU_PORT`) |
| `android/build_apk.sh` | all | convenience wrapper; `cargo xtask dist --target android-apk` is the supported way |
| `private_sessions [NAME]` | maintainer | prints where the maintainer's two human sessions are (`TH08_PRIVATE_SESSIONS`, else `devdata/sessions` of the main checkout); exit 1 when absent |
| `arch_job NAME` | maintainer | run `arch_check` against the main checkout's reference |
| `batch_job NAME` | maintainer | Reuse a complete compatible replay result or run the fixed corpus. Use `run NAME` to force a fresh measurement, `due COMMIT` after manual landing and `train [--now]` on integrated master |
| `check NAME` | maintainer | Execute and time the committed plan. Use `--retry DIR` for failed steps of the same run |
| `land BRANCH` | maintainer | lands an agent branch on master: fast-forward with a pass stamp, else rebase, `check`, fast-forward; removes the worktree; `--setup` registers the merge drivers of `.gitattributes`, `--selftest` |
| `release_gate` | maintainer | Reconcile covered ancestors, refuse missing, stale or failed replay checks |
| `test_checks`, `test_batch`, `land --selftest` | all | Offline regression tests for planning, replay coverage and landing |
| `merge_wt WT NAME` | maintainer | applies an agent worktree's changes to this checkout and removes the worktree |

`batch/*.identical` lists the replays of each set that match the original; `xplat_replays.list` the replays the
cross-target check plays.

## Bins (`crates/th08-tools/src/bin/`, `cargo run --release -p th08-tools --bin NAME -- …`)

| Bin | Who | What |
|---|---|---|
| `session` | data | replays a recorded session of the original headless and compares the trace (and the draw log, if `sessions/<name>/` has one) |
| `demosync` | data | attract demo 0–3 against `specs/data/demo<N>_trace.txt` |
| `drawrun` | data | headless run that writes a draw log or draw hashes of a menu script or demo |
| `drawdiff` | all | per-frame diff of two draw logs, HTML with renders of both |
| `hirescmp` | data + GPU | renders a session or demo at scale 1 and k, or `--save` / `--ref` frames of two builds, and compares the pixels |
| `replayvideo` | data + GPU | a replay or demo to video (ffmpeg) or PNG + WAV |
| `launchershot` | all | the launcher screen to a PNG, off-screen |
| `portmenushot` | data + GPU | the in-game port menu over a game frame to a PNG |
| `uishots` | all (+ GPU for PNGs) | the 640×480 version warning, launcher views and Scene port-menu pages × size × OS scale × language over a fixture save / game folder; the layout check (text fit, focus, hit targets and launcher styling) exits 1 on any issue; with `OUT_DIR` also the PNGs, `index.html` and `sheet_*.png` contact sheets (`tools/offscreen`) |
| `anmview` | data | ANM textures to PNG with sprite rects; `--dis` prints the scripts |
| `eclview` | data | disassembles an `.ecl` file |
| `stdview` | data | prints an `.std` file |
| `datdump` | data | extracts every `th08.dat` entry |
| `repack` | data | builds `th08.pak` / `thbgm.pak`; `--table` writes core's vanilla sha256 table |
| `thcrap-import` | data | a Touhou Patch Center language → a local presentation pack |
| `pack-check` | all | missing glyphs, overflow and unknown keys of a presentation pack |
| `settings_schema` | all | the settings table as JSON for the Android launcher (run by Gradle) |
| `rsqrt_table` | maintainer | regenerates or verifies `rsqrt_amd.bin` (needs the reference CPU) |
