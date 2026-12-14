# zapii

A fast, customizable Rust + Ratatui TUI and CLI client for [`zapisy.ii.uni.wroc.pl`](https://zapisy.ii.uni.wroc.pl) ([`iiuni/projektzapisy`](https://github.com/iiuni/projektzapisy)), built for students at the Institute of Computer Science, University of Wrocław.

## Features

- **Long-lived sessions (14 days+):** Persists Django `sessionid` + `csrftoken` across runs in your OS keyring (with `0600` file fallback), avoiding browser-close cookie expiry. Optional `auth.auto_relogin = true` automatically refreshes sessions beyond 14 days.
- **3 Authentication Methods:**
  - `usos`: USOS CAS (`login.usos.uwr.edu.pl`)
  - `django`: Zapisy built-in account (`/accounts/login/`)
  - `cookie`: Direct `sessionid` import (useful if USOS enforces 2FA/CAPTCHA)
- **Enrollment Automation Queue:**
  - Stage course groups *before* your `T0` or per-group vote-bonus opening times arrive.
  - Supports **Auto Opening Time** (parsed from `/users/`), **Explicit Timestamp** (`RFC3339`), **When Open** polite polling, and **Preference Chains** (`--chain` or TUI Visual mode `v`, assigning priorities `10, 9, 8...`).
  - Syncs server clock from HTTP `Date` headers, performs pre-opening warmup (`T - 15s`), fires just after opening (`+50ms`), retries bounded `403` clock skew, and applies `set_queue_priority` immediately.
  - Pre-flight validator warns on **35 / 45 ECTS** limits, time conflicts, `auto_enrollment` groups, and sessions expiring before opening.
  - Runs live inside the TUI or headlessly via `zapii queue run` (e.g., with [`examples/zapii-queue.service`](examples/zapii-queue.service)).
- **Study Plan & Total ECTS Tracker:**
  - Calculates live current-semester ECTS (`enrolled + planned / 35 or 45`) and cumulative degree ECTS across past semesters, current enrollments, planned prototype groups, and external/manual credits (internship, English B2/B2+, thesis, external HS).
  - Checks all degree & semester-passing requirements for UWr CS study plans (`inf-inz-2024` / Res. 163/2023, `inf-lic-2022` / Res. 91/2022, `inf-inz-2019`, `inf-lic-2019`, `inf-mgr-2024`).
- **Vim-first Ratatui TUI:**
  - Numeric counts (`5j`, `12G`, `2gt`), `gg`/`G`, `<C-d>`/`<C-u>`, `<C-f>`/`<C-b>`, `H`/`M`/`L`, `<C-w> h/l`, `/` fuzzy search (`nucleo-matcher`), `:` command bar with `<Tab>` completion, `v` Visual multi-select, and dynamic `?` help modal.
- **Full Customizability:** Configure themes (`catppuccin-mocha`, `gruvbox-dark`, `tokyo-night`, `nord`, `light`, `ansi`, or hex overrides), icon sets (`nerd`, `unicode`, `ascii`), polling intervals, and arbitrary multi-key chords in [`config.toml`](examples/config.toml).
- **i18n (`en` & `pl`):** Full English and Polish localization via `--lang en|pl`, `ZAPII_LANG`, `LANG`, `config.toml`, or `:lang en|pl` live in the TUI.

## Installation & Build

Requires Rust (`1.75+`) and standard C build tools (`gcc`, `pkg-config`). Linux keyring support uses pure-Rust `secret-service` / `zbus` (no `libdbus-1-dev` required) and falls back cleanly to a `0600` file store on headless setups.

```bash
git clone https://github.com/crqch/zapii.git
cd zapii
cargo install --path .
# Or build a release binary at target/release/zapii:
cargo build --release
```

## Quick Start

```bash
# Initialize default config.toml (optional)
zapii config init

# Authenticate (USOS CAS, Django credentials, or browser cookie)
zapii auth login --method usos --remember
# or if USOS has 2FA:
zapii auth import-cookie

# Check session validity & expiry
zapii auth status

# Launch interactive TUI
zapii
```

## CLI Usage

```bash
# Courses & groups
zapii courses list --search "algorytmy" --refresh
zapii courses show 42
zapii groups show 1234 --roster

# Timetable & exports
zapii timetable --prototype --export-ics schedule.ics
zapii timetable --export-csv schedule.csv

# Immediate enroll / unenroll / pin / priority
zapii enroll 1234 --priority 8 --stage-if-closed
zapii unenroll 1234
zapii pin 1234
zapii priority 1234 9

# Local automation queue
zapii queue add 101 102 103 --chain --at auto
zapii queue check
zapii queue arm
zapii queue list
zapii queue run --once   # headless executor (or systemd unit)

# Profile, study plan & total ECTS, notifications, news, shell completions
zapii --lang pl profile
zapii plan --sync
zapii plan credits add --category internship --ects 4 --title "Summer internship"
zapii notifications list
zapii news --page 1
zapii completions zsh > _zapii
```

Every subcommand supports `--json` for scripting and `--lang en|pl` for localization.

## TUI Tabs & Keybindings

| Key | Action |
|---|---|
| `gt` / `gT` / `1gt..6gt` / `<Tab>` / `<S-Tab>` / `<A-1>..<A-6>` | Switch between Timetable, Courses, Queue, Profile, Inbox, Study Plan |
| `j` / `k`, `5j`, `gg` / `G`, `<C-d>` / `<C-u>` | Vim navigation with numeric count prefixes |
| `h` / `l` or `<C-w> h` / `<C-w> l` | Switch panes |
| `/` | Fuzzy search courses |
| `f` | Open multi-facet filter modal (tags, effects, type, 1st year, open spots) |
| `e` | Enqueue immediately (if open) or stage in automation queue (if closed) |
| `x` | Dequeue / unenroll / remove from queue / exclude course in Study Plan |
| `p` | Pin / unpin group in prototype |
| `P` / `+` / `-` | Set or adjust queue priority (`1..10`) |
| `v` | Visual mode to select multiple groups and press `e` for a preference chain |
| `a` / `c` | Arm/disarm automation queue / run pre-flight check |
| `S` / `s` / `Enter` | Toggle syllabus / toggle prototype vs semester (or Study Plan scope) / open group roster |
| `m` / `o` / `R` | Cycle study plan / add external credit / sync semester history |
| `:` | Command bar (`:arm`, `:sync`, `:sync-history`, `:plan <id|auto>`, `:scope <completed|enrolled|planned>`, `:theme nord`, `:lang pl`, `:export ics out.ics`, `:reload`, `:q`) |
| `?` | Dynamic keybindings & commands reference |

## Documentation & Examples

- [Architecture & Zapisy Backend Integration](docs/architecture.md)
- [Configuration, Themes, Keybindings & i18n](docs/configuration.md)
- [Automation Queue, Preference Chains & Headless Runner](docs/automation.md)
- [Reference `config.toml`](examples/config.toml)
- [Systemd User Service (`zapii-queue.service`)](examples/zapii-queue.service)

## Development & Testing

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
cargo test
```

## License

MIT — see [`LICENSE`](LICENSE).
