# CLI reference

The CLI is `phoenix` (plus the `phoenix-verification` binary). Run
`phoenix <command> --help` for exact flags; this page is a map, not a
replacement for `--help`.

## Top-level commands (55)

```text
serve  exec (alias e)  apply  features  capabilities  crates  bots  doctor
config  completion  execpolicy (hidden)  sandbox  login  logout  models
plugins  mcp  board  kanban  watch  queue  app-server  trace  artifacts
effects  estop  repair  failures  threads  sessions  context  worktree
checkpoint  auth  evolution  harness  skills  memory  letta  backup  restore
db  automations (alias cron)  captures  audit  secrets  onboard  recipe
(alias recipes)  learn  jobs  insights  acp  tui  service (alias svc)  tray
```

Running `phoenix` with no subcommand starts `serve`.

## Important command families

| Command | Subcommands | Examples |
|---|---|---|
| `exec` | prompt, `resume`, `fork`, `review` | `phoenix exec "task" --json` |
| `service` | 10 | `install`, `uninstall`, `start`, `stop`, `restart`, `status`, `logs`, `health`, `ensure`, `run` |
| `memory` | 31 | `list`, `recall`, `export`, `import`, `backup`, `restore`, `consolidate`, `health`, `dream` |
| `letta` | 16 | Letta-style memory operations |
| `skills` | 11 | install / list / inspect skills |
| `evolution` | 10 | self-evolution operations |
| `harness` | 9 | harness runs |
| `plugins` | 9 | plugin inspection |
| `recipe` | 9 | run parameterized recipes |
| `auth` | 8 | login/session/tokens |
| `automations` | 8 | scheduled jobs and automations |
| `config models` | 8 | `list`, `show`, `explain`, `validate`, `status`, `reload`, `build`, `doctor` |
| `threads` / `jobs` / `bots` | 7 each | list/inspect/manage |
| `learn` | 7 | learning loop |
| `kanban` | 6 | boards and tasks |
| `mcp` | 5 | `list`, `serve`, … |

## `exec` options (highlights)

`--json`, `--color`, `-o`, `--ephemeral`, `-m/--model`,
`--reasoning-effort`, `--ide-context`, `-C/--cd`, `--add-dir`,
`-p/--profile`, `--oss`, `--local-provider`, `--ignore-user-config`,
`--strict-config`, `--ignore-rules`, `-s/--sandbox`,
`--dangerously-bypass-approvals-and-sandbox` (alias `--yolo`),
`--approve-for-me` (alias `--not-so-yolo`), `--permission-mode`,
`--session-name`, `-i/--image`, `-c/--config`, `--worktree`,
`--output-schema`.

## Configuration and diagnostics

```powershell
phoenix doctor
phoenix capabilities --deep
phoenix capabilities --deep --allow-mutating-probes  # disposable staging only
phoenix config validate
phoenix config dump
phoenix config models status
phoenix crates
phoenix features
```

## Servers and protocols

```powershell
phoenix serve
phoenix app-server [--daemon <pipe|socket>]
phoenix acp
phoenix mcp serve
phoenix tui
```

## Common workflows

```powershell
# start the always-on service
phoenix service install
phoenix service start

# one agent turn
phoenix exec "Summarize the open release gates"

# database maintenance
phoenix db status
phoenix db migrate
phoenix backup
phoenix restore

# inspect memory
phoenix memory overview
phoenix memory recall "plugin architecture"
```

## Exit codes

Standard Rust/CLI conventions apply (0 success, non-zero failure). The
supervisor treats exit code `78` as a terminal schema-incompatible failure and
will not restart the server after it.

## Notes

- `execpolicy` is hidden from help.
- Some subcommands are thin wrappers over the API or scripts.
- The full agent TUI (`phoenix-agent-terminal-ui`) has no production entry
  point; `phoenix tui` uses the shipped TUI.
