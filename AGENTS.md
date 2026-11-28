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
- `tools/check_level` determines which check a change needs. `light` runs build checks and unit tests.
  `full` adds the architecture check. `batch` also requires the replay batch for release. Follow any `pixels:`
  or `emu:` requirement. For a `batch-due:` change, record the commit with `tools/batch_job due COMMIT`.
  `tools/batch_job train` runs the batch once three commits are due and bisects on failure. Run
  `tools/release_gate` before a release.
- `tools/check NAME` checks the committed tree and records a passing stamp in `devdata/checks/` in the main
  checkout. For a change requiring the emulator, select its port with `QEMU_PORT`. `tools/land BRANCH`
  in the main checkout uses the stamp to fast-forward a branch or runs the required checks after rebase.
