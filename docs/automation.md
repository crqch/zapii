# Enrollment Automation & Action Queue

`zapii` distinguishes between Zapisy's **server-side group queues** (`RecordStatus.QUEUED`) and your **local automation queue** (stored in SQLite `queued_actions`), allowing you to plan and schedule actions ahead of enrollment opening.

## How Opening Times Work in Zapisy

For any course group, `projektzapisy` determines when a student may enqueue using this precedence:
1. **Course-specific `records_start`** (if configured on the course instance).
2. **`GroupOpeningTimes`** (earlier opening times earned by voting on course proposals, or split freshmen groups).
3. **`T0Times`** (your individual opening time based on ECTS and grading participation).

`zapii` parses `T0` and all `GroupOpeningTimes` from `/users/` (inferring years accurately across `Europe/Warsaw` winter/summer semesters) and caches them in SQLite.

## Trigger Modes

- `auto` (`TriggerKind::AutoOpeningTime`): Resolves the group's exact opening time from `GroupOpeningTimes` or `T0`. If a course uses an unpublished custom opening time absent from `/users/`, it automatically falls back to polite `when-open` polling.
- `at` (`TriggerKind::AtTime(<RFC3339>)`): Fires at an explicit timestamp.
- `when-open` (`TriggerKind::WhenOpen`): Batches all `WhenOpen` group IDs into a single `POST /timetable/prototype/update/` poll every `poll_when_open_secs` and fires as soon as `can_enqueue` turns `true`.

## Preference Chains

In Zapisy, every queue record carries a priority (`1..=10`, default `5`, higher wins). When you are pulled into a group, the backend automatically removes your queues for strictly lower-priority groups of the same course and class type.

Create a ranked preference chain with:
- **CLI:** `zapii queue add 101 102 103 --chain --at auto` (assigns priorities `10`, `9`, `8`)
- **TUI:** Press `v` in **Courses** to multi-select groups in preferred order, then press `e`

When each action fires, `zapii` enqueues (`204`) and immediately sends `POST /records/queue-set-priority/` if `priority != 5`.

## Safety & Pre-Flight Validation

Staged actions start as **Draft** and only execute once the queue is explicitly **Armed** (`zapii queue arm` or `a` in the TUI).

Running `zapii queue check` (or `c` in the **Queue** tab) inspects:
- **ECTS Caps:** Checks `current_ects + staged_added_ects` against `35 ECTS` (before `records_ects_limit_abolition`) or `45 ECTS` (afterwards), deduplicated per course just like the backend.
- **Time Conflicts:** Flags overlapping terms between staged groups and enrolled groups (or other staged groups outside the same preference chain).
- **Auto-enrollment Groups:** Warns if targeting an `auto_enrollment = true` group (which rejects direct enqueueing).
- **Session Expiry:** Warns if your saved session's 14-day window expires before a scheduled opening time.

## Execution Lifecycle & Politeness

1. **Warmup (`T_open - warmup_secs`, default `15s`):** Transitions `Armed -> Warming`, checks CSRF token, and syncs server clock offset from HTTP `Date` headers.
2. **Fire (`T_open + fire_offset_ms`, default `+50ms`):** Transitions to `Firing` and sends `POST /timetable/prototype/action/<id>/` respecting the global token-bucket rate limiter (`max_requests_per_sec = 4`).
3. **Bounded `403` Retry:** If minor clock skew causes `403 Forbidden`, retries with bounded backoff (`250ms`, `600ms`, `1200ms`, `2500ms`, `4000ms`) up to `max_retries`.
4. **Notification:** Records every step in `action_logs` and optionally rings the terminal bell or runs `automation.notify_command`.

## Headless Background Execution (`systemd --user`)

You can stage & arm actions in the TUI or CLI, then run the executor headlessly:

```bash
zapii queue run --once
```

Or install [`examples/zapii-queue.service`](../examples/zapii-queue.service) under `~/.config/systemd/user/zapii-queue.service`:

```bash
systemctl --user daemon-reload
systemctl --user enable --now zapii-queue.service
```
