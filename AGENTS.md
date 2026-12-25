# th08 project rules (for people and AI agents working on this repo)

## Comments in `src/` and `crates/*/src/`

A reader must be able to check spec-bound code against the specs, without the comments drowning the code.
- Each module: exactly one `//!` line naming what it ports and its spec section (`//! ECL enemy VM (07 §5–§10)`).
- On an item or statement, cite a spec section only when it adds something: a different section than the module's,
  a kept quirk, units / fixed-point / angle format, or the original's name or address. Plain fields, constants and
  obvious statements get no citation.
- Quirks of the original kept for bit-exactness (call order, off-by-one, odd clamps, original bugs): what and why,
  1–3 lines.
- Port-only code (launcher, settings, platform, render backend, tools, xtask): no spec citations; one `//!` line
  saying what the module does.
- No process history in code: no IMPL / RE-Q numbers, rewrite steps, run ids, `answers_*`, ARCH_* / plan-doc
  pointers, "was / moved from / until X lands". Git history holds that.
- Do not restate what the code obviously does, no long blocks; CLI usage text belongs in `--help`, not in a comment
  banner. `// SPEC-GAP:` stays a one-line marker.

## Source of truth

- Numbered specs `specs/00–16_*.md` plus `specs/structs.md` are the only source of truth for behaviour.
- `specs/changelog/answers_*.md` are a changelog with evidence; every fact in them must also be in a numbered spec.
- An implementer brief cites a spec section for every deliverable; a deliverable without one goes to RE first.
- Session traces (golden, fullrun_noclip, demos) are used to locate divergences, never to derive behaviour.
  If the spec does not explain a divergence: `// SPEC-GAP:` plus a question for the spec, never a fix fitted to the
  trace.

## Headless runs

Automated runs of the windowed binaries (`th08`, launcher, `launchershot`) go through `tools/offscreen <cmd>`
(`env -u WAYLAND_DISPLAY xvfb-run -a`): winit prefers Wayland, so plain `xvfb-run` still opens a real window there.
Android checks run on an emulator (`adb -s emulator-NNNN`).
Wine (Windows builds, the original exe) runs only through `tools/wine_headless <cmd>` with a throwaway
`WINEPREFIX`: plain `wine` opens windows (prefix setup, Mono / Gecko prompts, the program) on the user's desktop.

## Worktrees and checks

Run the project checks from [CONTRIBUTING.md](CONTRIBUTING.md#checks). The tool list is in
[tools/README.md](tools/README.md).

- Each worktree uses its own `target/`. Keep local state, including reference paths and developer notes, in
  the gitignored `devdata/` directory.
- During development use `tools/check_level` and the smallest applicable test or `tools/check --quick`.
  Run the complete plan on the finished change. For an unchanged checkout use `tools/check --retry DIR`
  with the failed run directory. After edits rerun the affected tests first, then check the new commit.
- `tools/check_level` selects `docs`, `targeted`, `version`, `light`, `full` or `batch`. Follow its extra
  requirements, including `ui:`, `android:`, every `emu:` and `pixels:`. Use `tools/android/jvm_check`
  for JVM tests. It shares a Gradle lock with the APK packager.
- `tools/check NAME` checks the committed tree and writes a passing stamp in the main checkout's
  gitignored `devdata/checks/`. Select an emulator with `QEMU_PORT`. `tools/land BRANCH` fast-forwards
  with a compatible stamp or rechecks after rebase. Keep release signing and artifact verification.
- Land the complete candidate before forcing a replay train. For `batch-due:`, `tools/land` records
  `tools/batch_job due COMMIT`. Record it yourself after a manual merge. `tools/batch_job train` groups
  three queued commits and bisects failures. Before publishing, run `tools/release_gate`. If it needs
  replays, run `tools/batch_job train --now` once on the integrated master and recheck the gate.
  Reuse verified results. Never clear a pending check or stamp a run by hand.
