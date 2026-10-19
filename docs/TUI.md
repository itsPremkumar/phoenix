# Phoenix TUI

`phoenix tui` is the terminal interface over the Phoenix agent runtime. It runs the same
`AgentRunner` the headless `phoenix exec` pipeline uses, so the tool policy, the approval
flow, the sandbox and the interruption semantics are identical — the TUI only changes how
they are presented.

## Layout

```
┌ Phoenix ────────────────────────────────────────────────┐
│ transcript: user messages, streaming assistant text,     │
│ tool rows, errors and notices                            │
├ Composer ────────────────────────────────────────────────┤
│ > your message                                           │
├──────────────────────────────────────────────────────────┤
│ model gpt-4o-mini  •  ready                               │
└──────────────────────────────────────────────────────────┘
```

## Keys

| Key | Action |
|---|---|
| printable characters | type into the composer |
| `Enter` | send the composer line as a turn |
| `Alt+Enter` | insert a line break in the composer |
| `Backspace` | delete the last character |
| `PageUp` / `PageDown` | scroll the transcript back and forth |
| `Home` / `End` | jump to the oldest entry / back to the tail |
| `Ctrl+D` | show or hide the diff pane |
| `Ctrl-C` | interrupt the active turn (a second `Ctrl-C` with no turn running quits) |
| `y` / `n` / `Esc` | answer a pending approval (allow / deny / deny) |

## Slash commands

| Command | Effect |
|---|---|
| `/help` | list the commands and keys |
| `/clear` | clear the transcript |
| `/model` | show the configured default model |
| `/approvals` | show the pending approval, if any |
| `/diff` | explain where the last turn's diff is recorded |
| `/quit`, `/exit` | leave the interface |

A slash command never reaches the model.

## Approvals

When a tool call needs an operator decision, the run parks and the status line shows
`approval required: <tool> (y/n)`. Pressing `y` records an allow decision for that exact
call, `n` (or `Esc`) records a deny. The decision goes through the same persisted
approval flow the HTTP API uses, so a decision taken here is visible in
`GET /api/approvals` and in the audit trail.

## Interruptions

`Ctrl-C` cancels the active turn through the agent's cancellation token, which aborts the
running tool call and ends the turn in the `cancelled` state. The run stays in the
database; `phoenix trace THREAD_ID` replays it.

## Limitations

- The composer is single-line by default; `Alt+Enter` inserts a line break, and the
  configured `send` binding submits the whole buffer.
- Tool output is shown as its first line only.
- The diff pane shows the last turn's diff; it is not a scrollable diff viewer.

These are the remaining Phase 6 items; the rendering, the streaming, the approval flow, the
interruption path, the scrolling, the diff pane and the themes are implemented and covered by
snapshot tests.

## Configuration

`[orchestrator.tui]` selects the theme and the key bindings:

```toml
[orchestrator.tui]
theme = "night"          # default | mono | night
keymap = { newline = "alt+enter", toggle_diff = "ctrl+d" }
```

An unknown theme name leaves the current theme in place; an unknown key binding name is
ignored.
