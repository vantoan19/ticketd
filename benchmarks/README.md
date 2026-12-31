# Speed scenes benchmark suite

One local command compares two builds of `ticketd` in alternating rounds (`A/B`, `B/A`, ...) against a deterministic, generated, zero-real-data Workspace and prints every measured metric beside its specification goal.

## Quick start

### 1. Build two `perf-lab` binary pairs

Measurement hooks (the scripted agent and strict temp-directory isolation) live behind the opt-in `perf-lab` Cargo feature and are blocked in release builds unless explicitly opted in with `--cfg ticketd_perf_lab`. Use the helper script to build a baseline checkout (`main`) and your branch checkout:

```sh
node benchmarks/scenes/build.mjs /path/to/main-checkout /tmp/td-bench/main
node benchmarks/scenes/build.mjs /path/to/branch-checkout /tmp/td-bench/branch
```

### 2. Run the speed scenes with one command

```sh
node benchmarks/scenes/run.mjs \
  --a-name main \
  --a-exe /tmp/td-bench/main/ticketd-desktop.exe \
  --a-cli /tmp/td-bench/main/ticketd.exe \
  --b-name branch \
  --b-exe /tmp/td-bench/branch/ticketd-desktop.exe \
  --b-cli /tmp/td-bench/branch/ticketd.exe \
  --rounds 3
```

On macOS/Linux, omit the `.exe` suffix.

### Common options

- `--scenes <list|all>` — run a subset of scenes (`openchat,working,typing,interact,saving-herd,rpwaits,launch,syncspin,idle,cli,design`). By default all core scenes including `rpwaits` run, excluding `syncspin`; pass `--scenes syncspin` or `--scenes all` to include the sync icon scene.
- `--rounds <N>` — number of alternating rounds (default: `3`).
- `--scale <1|3>` — synthetic Workspace size multiplier (default: `1`; pass `--scale 3` for a three-times-larger Workspace).
- `--workspace <dir>` — reuse an existing generated Workspace directory instead of regenerating it.
- `--b-workspace <dir>` — reuse a separate generated Workspace for build B (useful when comparing across a Workspace migration; when generating fresh with distinct `--a-cli` and `--b-cli`, `run.mjs` automatically initializes a matching side-B Workspace sharing attachments).
- `--out <dir>` — write `results.json` and `summary.txt` to a directory.
- `--busy-threshold <cores>` — host CPU core threshold above which the run is flagged as noisy (default: `1.0`).
- `--generate-only` — generate the synthetic Workspace and print its manifest without launching the desktop app.

## Synthetic Workspace shape

`benchmarks/scenes/generate-workspace.mjs` creates a deterministic SQLite Workspace initialized by the real `ticketd` CLI and verified with `PRAGMA foreign_key_check`. It contains zero real data.

| Record                                         | `--scale 1`             | `--scale 3`              |
| ---------------------------------------------- | ----------------------- | ------------------------ |
| Tickets                                        | 1,500                   | 4,500                    |
| Documents                                      | 900                     | 2,700                    |
| Files (attachments on disk, incl. quarantined) | 7,800 (120 quarantined) | 23,400 (360 quarantined) |
| Chats                                          | 56                      | 168                      |
| Largest Chat steps (>50% from sub-agents)      | 17,150 (~56% sub-agent) | 51,450 (~56% sub-agent)  |
| Plans                                          | 25                      | 75                       |

## Specification goals checked

| What you feel                                      | Goal                   | Scene         |
| -------------------------------------------------- | ---------------------- | ------------- |
| A letter shows while an agent works (95 of 100)    | 50 ms                  | `typing`      |
| Coming back to a page                              | 150 ms                 | `interact`    |
| Opening a page, ticket or Chat for the first time  | 400 ms                 | `interact`    |
| Start to first usable Today control or ticket row  | 2,000 ms               | `launch`      |
| A command answers (95 of 100)                      | 100 ms                 | `cli`         |
| One agent works, its Chat is open                  | 1.0 core, 20 MB/s disk | `openchat`    |
| One agent works, another page is open              | 0.5 core               | `working`     |
| Nothing is running                                 | 0.05 core              | `idle`        |
| A Design of 111 screens: frames, then pictures     | 300 ms, then 500 ms    | `design`      |
| Moving and zooming it, 95% of frames               | 20 ms                  | `design`      |
| Memory the open Design adds                        | 300 MB                 | `design`      |
| A save, after 55 other Chats were opened           | 100 ms                 | `saving-herd` |
| Longest ticket save during the daily restore point | 2.0 s                  | `rpwaits`     |
| The page's memory after navigation (private WS)    | 400 MB                 | `interact`    |

## Isolation and release safety

- **Never touches your real Workspace or installed `ticketd`:** every run uses a fresh temporary directory, strips inherited `TICKETD_*` environment variables, sets `TICKETD_TEST_WORKSPACE` and `TICKETD_PERF_HOME` inside the temp directory, uses a separate WebView profile, and overrides the Tauri identifier to `com.vantoan19.ticketd.perflab` via `benchmarks/scenes/tauri.perflab.conf.json`.
- **Measuring code cannot ship in a release build:** all harness hooks (`perf_agent`, global shortcut suppression, and `TICKETD_PERF_HOME` / `TICKETD_TEST_WORKSPACE` isolation overrides) are gated behind the opt-in `perf-lab` Cargo feature (off by default). Enabling `perf-lab` in a release build fails at compile time unless `--cfg ticketd_perf_lab` is explicitly passed.
- **Busy-computer check:** host CPU load is sampled before and after each round. If background CPU exceeds `--busy-threshold`, the summary explicitly marks the run as invalid because the computer was too busy for timings to count.

## Tests

Run the benchmark suite unit tests directly with Node:

```sh
node --test benchmarks/scenes/scenes.test.mjs
```

## CLI micro-benchmark

`benchmarks/cli.py` remains available for standalone subprocess CLI timing:

```sh
python3 benchmarks/cli.py path/to/ticketd --tickets 1000
```
