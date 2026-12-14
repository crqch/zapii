# Architecture

`zapii` is structured as a single Cargo crate with a shared core library (`src/lib.rs`) backing both the interactive Ratatui TUI (`src/tui/`) and the scriptable Clap CLI (`src/cli/`).

## Module Layout

| Module | Responsibility |
|---|---|
| `src/api/` | `ZapisyClient` (`reqwest` + `rustls`), DTOs, HTML/JSON parsers, and `.ics`/`.csv` exporters |
| `src/auth/` | USOS CAS (`cas.rs`), Django credentials (`django.rs`), cookie import, and `SecretStore` |
| `src/config/` | XDG path discovery, `config.toml` parser, color themes, icon sets, and `KeyTrie` |
| `src/i18n/` | Embedded `en`/`pl` TOML translation catalogs, interpolation, and local overrides |
| `src/storage/` | WAL-mode SQLite cache (courses, groups, filters, profile, opening times, history, manual credits) and action queue |
| `src/study/` | Study plan rules (UWr CS I/II st.), course classifier, ECTS evaluator, and semester history sync |
| `src/queue/` | Pre-flight validator (`validator.rs`) and server-clock-synced `QueueScheduler` |
| `src/cli/` | Clap command tree, JSON/localized formatters, and shell completion generator |
| `src/tui/` | Pure TEA-style `AppState`, Vim modal input handler, shared modals, and 6 tab views |

## Why `zapii` Uses Timetable Prototype Endpoints Instead of `/api/v1/`

In [`iiuni/projektzapisy`](https://github.com/iiuni/projektzapisy), every DRF `ModelViewSet` under `/api/v1/` enforces `permission_classes = (IsAdminUser,)`, returning `403 Forbidden` to regular student accounts.

Instead, `zapii` talks to the same authenticated endpoints used by Zapisy's official web frontend:

- `GET /timetable/prototype/` — HTML embedding `#timetable-data`, `#courses-list`, and `#filters-data` JSON blocks
- `GET /timetable/prototype/course/<id>/` — JSON list of non-hidden groups in a course
- `POST /timetable/prototype/update/` — Batch live status refresh (returns requested groups plus all enrolled/enqueued groups)
- `POST /timetable/prototype/action/<group_id>/` — `{"action": "enqueue" | "dequeue" | "pin" | "unpin"}` (`204` on success, `403` when closed/auto-enrolled)
- `POST /records/queue-set-priority/` — Form POST setting queue priority (`1..=10`)
- `GET /users/` — Student profile, `T0`, per-group `GroupOpeningTimes`, ECTS totals, and deadlines
- `GET /courses/<slug>` & `GET /courses/group/<id>` — Course ECTS (`points`), syllabus, queue counts, and group student/queue rosters
- `GET /timetable/` & `GET /timetable/calendar-export/` — Current/past semester timetables and CSV export
- `GET /notifications/get`, `POST /notifications/delete`, `POST /notifications/delete/all` — JSON notification inbox
- `GET /news/?page=N&q=...` — Institute announcements

## Long-Lived Session Persistence

Zapisy sets `SESSION_EXPIRE_AT_BROWSER_CLOSE = True` while retaining Django's default 14-day `SESSION_COOKIE_AGE` in PostgreSQL (`django_session`) and setting `SESSION_COOKIE_PATH = '/;HttpOnly'`.

1. `CookieState::ingest_set_cookie_headers` parses `Set-Cookie` headers by splitting on `;` and reading the leading `name=value` pair, so legacy `Path=/;HttpOnly` attributes and session cookies without `Expires`/`Max-Age` are never dropped.
2. `SecretStore` saves `sessionid`, `csrftoken`, and timestamps in your OS keyring (using pure-Rust `secret-service` / `zbus` on Linux, native keychain on macOS/Windows) with a `0600` file fallback under `$XDG_STATE_HOME/zapii/`.
3. Every `POST` attaches both `X-CSRFToken` and `Referer: <base_url>/timetable/prototype/` (auto-fetching `/users/` if `csrftoken` is missing).
4. With `auth.auto_relogin = true`, `ZapisyClient` guards re-authentication behind a single-flight `Mutex` whenever a redirect to `/accounts/login` or `login.usos` is observed.

## SQLite Storage (`zapii.db`)

SQLite runs in `WAL` mode with tables:

- `courses_cache`, `groups_cache`, `filters_cache`, `profile_cache`, `opening_times_cache`
- `queued_actions` & `action_logs` (durable local automation queue and audit trail)
- `kv_state` (persists `queue_armed` across restarts)

## TUI Architecture (TEA)

`AppState` (`src/tui/app.rs`) and `handle_key_event` (`src/tui/input.rs`) are pure state transitions returning `Vec<SideEffect>`. Async I/O runs via `tokio::spawn` in `src/tui/mod.rs` and sends `AsyncMsg` events back to the render loop. Terminal raw mode and the alternate screen are protected by a custom panic hook, and all tracing logs write solely to `$XDG_STATE_HOME/zapii/logs/`.
