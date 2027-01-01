# Terminal Design

The homelab control plane keeps every terminal-facing surface on one
declarative token module: `hl_core::terminal_config`. The CLI (`hl-cli`), the
live dashboard (`hl-tui`), and the log tailer (`hl-log`) import glyphs, colors,
display policy, and interaction timing from this module.

This document is the authoritative companion to
`crates/hl-core/src/terminal_config.rs`. Every token listed here exists in that
module, and every token in that module is listed here. Change the module and
change this document in the same change.

## Source of truth

| Concern                               | Module                              |
| ------------------------------------- | ----------------------------------- |
| Glyphs, tags, badges, and rule helper | `hl_core::terminal_config::glyphs`  |
| Color roles and palettes              | `hl_core::terminal_config::palette` |
| Display policy                        | `hl_core::terminal_config::policy`  |
| Interaction timing                    | `hl_core::terminal_config::timing`  |

The root module `hl_core::terminal_config` re-exports every public token, so a
caller can write `hl_core::terminal_config::CHECK` and similar paths.

## Glyph set

Every glyph is a Basic Multilingual Plane character that renders in a standard
monospace font. The design bans emoji, wide glyphs, box border corner
characters, and multi-line sidebar characters in CLI scrollback prompts.

| Token          | Character                | Code point | Purpose                                         |
| -------------- | ------------------------ | ---------- | ----------------------------------------------- |
| `CHECK`        | check                    | U+2713     | Successful result or collapsed submitted prompt |
| `CROSS`        | cross                    | U+2717     | Failed result or rejection line                 |
| `BOX_FULL`     | filled box               | U+25A0     | Selected radio or multi-select option           |
| `BOX_EMPTY`    | empty box                | U+25A1     | Unselected radio or multi-select option         |
| `CONNECTOR`    | vertical bar             | U+2502     | Connector rail left of a continuation line      |
| `PROMPT`       | question mark            | U+003F     | Glyph before every interactive label            |
| `CURSOR`       | single right angle quote | U+203A     | Highlighted option pointer in `inquire` lists   |
| `MASK`         | bullet                   | U+2022     | Mask character for secret values                |
| `RULE`         | equals                   | U+003D     | Horizontal banner rule character                |
| `MARK_ADDED`   | plus                     | U+002B     | Plan entry that is added                        |
| `MARK_CHANGED` | tilde                    | U+007E     | Plan entry that is changed                      |
| `MARK_REMOVED` | hyphen                   | U+002D     | Plan entry that is removed                      |

`RULE_WIDTH` is 75 columns. `rule(width)` returns a banner string built from
`RULE` characters.

Secret values are always masked with `MASK`. Raw secrets are never echoed or
logged. The `inquire` password prompt uses `MASK` for its input mask.

## Status badges and tags

Status badges are bracketed uppercase ASCII tokens. Every surface uses the same
badge strings instead of local labels or prose prefixes.

| Token        | Value    | Purpose                                                    |
| ------------ | -------- | ---------------------------------------------------------- |
| `BADGE_PASS` | `[PASS]` | Passing doctor check or successful action                  |
| `BADGE_WARN` | `[WARN]` | Warning such as weak secret or degraded check              |
| `BADGE_FAIL` | `[FAIL]` | Failing check, missing prerequisite, or failed wipe action |
| `BADGE_SKIP` | `[SKIP]` | Skipped check or action                                    |

`[FAIL]` is the single failure prefix for failing checks, missing
prerequisites, and failed actions. Existing health verdict text such as
`exited (137) FAILED` and `exited (0) OK` remains verbatim and uses `Role::Fail`
or `Role::Ok` only for color.

Tags annotate options and ghost text without changing the underlying value.

| Token             | Value           | Purpose                                               |
| ----------------- | --------------- | ----------------------------------------------------- |
| `TAG_RECOMMENDED` | `(recommended)` | Appended to recommended selectable options            |
| `TAG_DEFAULT`     | `[default]`     | Follows visible ghost default text in the live editor |
| `TAG_HINT`        | `[hint]`        | Follows visible ghost hint text in the live editor    |

## Color roles

The `Role` enum defines eight semantic roles. Each role maps to one ANSI SGR
prefix for CLI and log output and to one theme-adaptive ANSI palette code for
ratatui surfaces.

| Role     | ANSI SGR         | Meaning                            | ANSI color code |
| -------- | ---------------- | ---------------------------------- | --------------- |
| `Ok`     | `\x1b[32m`       | Success, healthy state             | 32 (Green)      |
| `Warn`   | `\x1b[33m`       | Warning, degraded state            | 33 (Yellow)     |
| `Fail`   | `\x1b[31m`       | Failure, stopped state             | 31 (Red)        |
| `Info`   | `\x1b[36m`       | Informational output               | 36 (Cyan)       |
| `Muted`  | `\x1b[90m`       | Secondary, de-emphasized text      | 90 (DarkGray)   |
| `Accent` | `\x1b[35m`       | Highlighted emphasis               | 35 (Magenta)    |
| `Ghost`  | `\x1b[2;3m`      | Ghost default text, dim and italic | 90 (DarkGray)   |
| `Rail`   | `\x1b[38;5;242m` | Connector rail, gray               | 90 (DarkGray)   |

`Rail` emits the 256-color gray `\x1b[38;5;242m` when `TERM` contains
`256color`, and falls back to the 16-color bright black `\x1b[90m` otherwise.
`Role::sgr_for(has_256)` selects the prefix, and `paint` calls
`supports_256_color()` to choose the form automatically.

`Role::ansi_color()` returns the 16-color palette code shown above. `hl-tui`
maps those codes onto ratatui named colors, so the dashboard follows the user's
terminal theme instead of forcing RGB truecolor values.

`RESET` is `\x1b[0m` and clears all styling.

The `Ghost` role uses a text modifier SGR (dim and italic) instead of a color
code, because ghost text is a styling cue, not a color. `plain_sgr` preserves
that modifier when color is disabled while every other role returns an empty
modifier set.

`sgr_code(code)` builds an SGR prefix from a 16 color code. `stack_palette(index)`
indexes the deterministic stack palette.

## Connector rail policy

`MIN_RAIL_COLUMNS` is 60. `rail_enabled(columns)` returns false when `columns`
is `Some(width)` with `width` below `MIN_RAIL_COLUMNS`, or when stdout is not a
terminal or color is disabled. The CLI rejection continuation line draws the
connector rail only when the rail policy allows it and omits it when the
terminal is too narrow.

## Stack palette

Stack names are colored deterministically by hashing the name and indexing a
12 entry 16 color palette. The same name always resolves to the same color.

`STACK_PALETTE` = [31, 32, 33, 34, 35, 36, 91, 92, 93, 94, 95, 96]

The palette mixes the six base colors and the six bright colors so adjacent
stacks remain visually distinct on both ANSI and 256 color terminals.

## Severity and timestamp colors

Log severity labels and timestamps use fixed 16 color codes.

| Token             | Code | Purpose     |
| ----------------- | ---- | ----------- |
| `SEVERITY_TRACE`  | 90   | TRACE label |
| `SEVERITY_DEBUG`  | 36   | DEBUG label |
| `SEVERITY_INFO`   | 32   | INFO label  |
| `SEVERITY_WARN`   | 33   | WARN label  |
| `SEVERITY_ERROR`  | 31   | ERROR label |
| `TIMESTAMP_COLOR` | 90   | Timestamp   |

## Display policy

Color policy is strict and color only. `color_enabled(extra_disable)` enables
colors only when all three conditions hold:

1. `NO_COLOR` is unset or empty. A non-empty `NO_COLOR` disables colors.
2. `TERM` is unset or is not `dumb`.
3. The caller passed no explicit disable flag, such as `--no-color`.

`stdout_color_enabled(extra_disable)` requires `color_enabled(extra_disable)`
and stdout attached to a terminal. Commands that write color to stdout, such
as `hl-cli doctor`, `hl-cli plan`, `hl-log`, and `hl-tui`, use this helper so
piped or redirected output stays plain text.

`stderr_color_enabled(extra_disable)` requires `color_enabled(extra_disable)`
and stderr attached to a terminal. Interactive `inquire` prompts write to
stderr, and the shared `RenderConfig` for select, multi-select, text, and
password prompts is gated on this helper. Error output written to stderr by
`hl-cli` uses the same helper.

`supports_256_color()` returns true only when `TERM` contains `256color`.

When colors are disabled, `paint` drops SGR color codes but keeps text
modifiers, so dim and italic ghost text stays styled while color roles fall
back to plain text.

`ghost_terminal()` returns true only when colors are enabled and both stdin and
stdout are attached to a terminal. The interactive ghost editor requires this
condition. Otherwise the plain line reader runs and emits no ANSI sequences.
Piped or redirected stdout always stays plain text.

`paint(role, text, color_enabled)` renders `text` with the role styling and
honors the policy.

## Interaction timing

| Token                | Value | Purpose                                             |
| -------------------- | ----- | --------------------------------------------------- |
| `EVENT_POLL_MS`      | 250   | Reserved event poll interval for the live dashboard |
| `RESIZE_DEBOUNCE_MS` | 120   | Reserved prompt redraw resize debounce window       |

Both timing tokens are reserved. `hl-tui` currently passes a literal `250`
millisecond poll duration to its event loop, and the prompt editor does not yet
implement resize debouncing.

## Surface usage

### hl-cli

The CLI uses the module for prompt glyphs, tags, badges, and roles. Ghost-text
text prompts share one renderer:

- The live editor renders the prompt flush left with dim italic ghost text and
  a visible `TAG_DEFAULT` or `TAG_HINT` label. Enter accepts a ghost default
  into the editable buffer before submission, while a ghost hint is never
  accepted as a value.
- A valid submission collapses to `CHECK label · value` and an empty value
  collapses to `CHECK label · (empty)`.
- The plain line reader renders `? label [default: value]` or
  `? label [hint: value]` with no ANSI escapes.
- Validation failures route through `Prompt::reject`, which prints the shared
  `CROSS` marker line. The rejection line uses `Role::Fail` for color and an
  optional `CONNECTOR` rail under the rail policy.

The `inquire` prompts for select, multi-select, text, and password share one
`RenderConfig` built from `PROMPT`, `CURSOR`, `BOX_FULL`, `BOX_EMPTY`, `CHECK`,
`CROSS`, and `MASK`, gated on `stderr_color_enabled(false)`. Confirmation
prompts show `(Y/n)` or `(y/N)` from the default value, or `(y/n)` without a
default, without duplicating the suffix in prompt prose.

`hl-cli add` batches step review into major groups with one summary and one
confirmation per group. Answering no restarts that group. Secret summaries show
the origin (`generated`, `entered`, or visible setting) and never print raw
masked values. Weak manual secrets get `BADGE_WARN` in the summary.

The doctor command maps each check outcome onto a canonical badge and role and
gates color on stdout being a terminal. Host prerequisites use `BADGE_FAIL`.
The plan command sources the add, change, and remove markers and colors them by
role. The wipe report sources the banner rule and uses `BADGE_FAIL` for failed
actions. The interactive prompt path is gated by `ghost_terminal()`, and
machine readable output paths never take styling.

### hl-tui

The dashboard maps `Role::ansi_color()` onto theme-adaptive ratatui named
colors: `Color::Green`, `Color::Yellow`, `Color::Red`, `Color::Cyan`,
`Color::DarkGray`, and `Color::Magenta`. Exposure badges use the bright named
colors `Color::LightRed`, `Color::LightYellow`, and `Color::LightCyan`. It
honors `stdout_color_enabled(false)` and never emits raw ANSI escapes inside
widgets. Layout, panes, borders, keymaps, the event loop, and navigation are
unchanged.

### hl-log

The log tailer sources the stack palette, severity colors, timestamp color, and
reset sequence from the module. Colored output is gated by
`stdout_color_enabled(cli.no_color)`. The colored format is byte identical to
the pre-centralization output.

## Invariants

1. Single source of truth. Shared glyphs, tags, badges, colors, layout
   cutoffs, the `NO_COLOR` policy, and interaction timing live in
   `terminal_config`.
2. BMP only. No emoji, no wide glyphs, no special fonts.
3. Secret hygiene. Secrets are masked with `MASK` and never echoed or logged.
4. Strict piped no-color. When stdout is not a terminal or color is disabled,
   human output contains no ANSI color escapes.
5. Documentation sync. This document stays 1:1 with the config module.
