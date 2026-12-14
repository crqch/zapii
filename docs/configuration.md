# Configuration & Customization

`zapii` reads configuration from `$XDG_CONFIG_HOME/zapii/config.toml` (typically `~/.config/zapii/config.toml`), or from `--config <path>` / `ZAPII_CONFIG`. Run `zapii config init` to generate a starter file and `zapii config path` to inspect active directories.

## `config.toml` Reference

### `[general]`
| Key | Default | Description |
|---|---|---|
| `base_url` | `"https://zapisy.ii.uni.wroc.pl"` | Zapisy base URL |
| `cas_url` | `"https://login.usos.uwr.edu.pl/cas/"` | USOS CAS login base URL |
| `default_tab` | `"timetable"` | Initial TUI tab: `timetable`, `courses`, `queue`, `profile`, `inbox` |
| `language` | `"auto"` | `auto`, `en`, or `pl` |
| `poll_interval_secs` | `60` | Background prototype polling interval in TUI (minimum `10`) |

### `[auth]`
| Key | Default | Description |
|---|---|---|
| `method` | `"usos"` | Default login flow: `usos`, `django`, `cookie` |
| `store` | `"keyring"` | Secret storage backend: `keyring` (with `0600` file fallback) or `file` |
| `auto_relogin` | `false` | Store credentials to re-authenticate automatically after 14-day expiry |

### `[automation]`
| Key | Default | Description |
|---|---|---|
| `clock_sync` | `true` | Estimate server clock offset from HTTP `Date` headers |
| `fire_offset_ms` | `50` | Milliseconds after server `T_open` before firing action |
| `warmup_secs` | `15` | Pre-opening warmup lead time (session/CSRF/clock check) |
| `max_retries` | `5` | Bounded retries on `403` opening boundary errors |
| `max_requests_per_sec` | `4` | Global client rate limit |
| `poll_when_open_secs` | `5` | Interval for batched `WhenOpen` prototype polling |
| `notify_command` | `""` | Optional shell command invoked with notification message |
| `bell_on_event` | `true` | Ring terminal bell (`\x07`) on queue completion |

### `[ui]` and `[ui.colors]`
- **Theme presets:** `catppuccin-mocha` (default), `gruvbox-dark`, `tokyo-night`, `nord`, `light`, `ansi`.
- **Icon modes:** `unicode` (default), `nerd`, `ascii`.
- **Timetable hours:** `timetable_start_hour` (`8`), `timetable_end_hour` (`20`), `compact` (`false`).
- **Color overrides (`[ui.colors]`):** Override any semantic token with `#rrggbb` or ANSI names (`reset`, `black`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `gray`, `white`, etc.):
  `bg`, `fg`, `panel_bg`, `muted`, `accent`, `border`, `border_focused`, `enrolled`, `enqueued`, `pinned`, `staged_draft`, `staged_armed`, `conflict`, `error`, `warning`, `success`, `selection_bg`, `selection_fg`.

## Custom Keybindings (`[keybindings.normal]` / `[keybindings.visual]`)

Keybindings compile into a prefix trie (`KeyTrie`), supporting single keys, modifier chords (`<C-d>`, `<A-1>`, `<S-Tab>`, `<Space>`), and multi-key sequences (`"g g"`, `"<Space> r"`, `"Z Z"`).

```toml
[keybindings.normal]
"<Space> r" = "refresh"
"Z Z" = "quit"
"g a" = "toggle_arm"
```

Supported action names include: `cursor_down`, `cursor_up`, `cursor_left`, `cursor_right`, `cursor_top`, `cursor_bottom`, `half_page_down`, `half_page_up`, `page_down`, `page_up`, `top_of_screen`, `middle_of_screen`, `bottom_of_screen`, `pane_left`, `pane_right`, `select`, `enqueue_or_stage`, `dequeue_or_remove`, `toggle_pin`, `set_priority`, `increase_priority`, `decrease_priority`, `toggle_arm_queue`, `run_check`, `refresh`, `search_forward`, `search_backward`, `search_next`, `search_prev`, `command_mode`, `visual_mode`, `filter_modal`, `help_toggle`, `quit`, `next_tab`, `prev_tab`, `tab_1`..`tab_5`, `toggle_semester`, `toggle_syllabus`, `delete_item`, `clear_all_items`, `switch_sub_pane`, `cancel`.

Reload edits live inside the TUI with `:reload`.

## Internationalization (i18n)

Language priority order:
1. CLI flag `--lang en|pl`
2. Environment variable `ZAPII_LANG`
3. `general.language` in `config.toml` (when not `"auto"`)
4. System locale (`LC_ALL`, `LC_MESSAGES`, `LANG`)
5. Default `en`

You can customize any translation string by placing `<config_dir>/locales/en.toml` or `<config_dir>/locales/pl.toml` (for example `~/.config/zapii/locales/pl.toml`) using the same `[section]` keys as `locales/*.toml`.
